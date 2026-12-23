//! Use the engine's own filter semantics. Its line-based report is only matched
//! against an independently walked index, never used as a path to open.
use super::{
    Key, MKDWARFS, Report, ReportView, Result, Tools, exact, inspect, local_compare, message,
    paths, process, row,
};
use rustix::fs::FileType;
use std::{
    io::{self, Write},
    ops::ControlFlow,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn invalid() -> String {
    message(Key::FilterInvalid).to_owned()
}

pub(crate) fn preview(
    tools: &Tools,
    source: &Path,
    export: Option<&Path>,
    stop: &AtomicBool,
) -> Result<Report> {
    if tools.options.recompress
        || !tools.options.input_list.is_empty()
        || tools.options.filters.trim().is_empty()
    {
        return Err(message(Key::AdvListFilter).into());
    }
    let source = std::path::absolute(source).map_err(|e| e.to_string())?;
    paths::trusted_directory(&source, false)?;
    let source = paths::existing(&source, true)?;
    let export = export.map(paths::destination).transpose()?;
    if export
        .as_ref()
        .is_some_and(|target| target.starts_with(&source))
    {
        return Err(message(Key::OutsideSource).into());
    }
    let db = index(tools, &source, stop)?;
    if let Some(target) = export {
        return inspect::save_report(&target, stop, |file| {
            let mut writer = io::BufWriter::new(file);
            list(&db, stop, Some(&mut writer))?;
            writer.flush().map_err(|e| e.to_string())
        });
    }
    list(&db, stop, None)
}

pub(super) fn index(
    tools: &Tools,
    source: &Path,
    stop: &AtomicBool,
) -> Result<rusqlite::Connection> {
    let prefix = source
        .to_str()
        .filter(|s| !s.contains(['\n', '\r']))
        .ok_or_else(invalid)?;
    let mut cmd = tools.command(MKDWARFS)?;
    cmd.arg("--input")
        .arg(source)
        .arg("--debug-filter=all")
        .arg("--no-progress");
    tools.options.pack(&mut cmd)?;
    let db = paths::temporary_index()?;
    db.execute_batch("BEGIN; CREATE TABLE input(path TEXT PRIMARY KEY, size INTEGER, included INTEGER) WITHOUT ROWID").map_err(|e|e.to_string())?;
    let mut insert = db
        .prepare("INSERT INTO input(path,size) VALUES(?1,?2)")
        .map_err(|e| e.to_string())?;
    local_compare::walk_entries(source, stop, |path, stat, _| {
        let mut name = path
            .to_str()
            .filter(|s| !s.contains(['\n', '\r']))
            .ok_or_else(invalid)?
            .to_owned();
        let kind = FileType::from_raw_mode(stat.st_mode);
        if kind == FileType::Directory {
            name.push('/');
        }
        let size = (kind == FileType::RegularFile).then_some(stat.st_size);
        insert
            .execute(rusqlite::params![name, size])
            .map_err(|e| e.to_string())?;
        Ok(())
    })?;
    let prefix = format!("{}/", prefix.trim_end_matches('/'));
    let mut mark = db
        .prepare("UPDATE input SET included=?1 WHERE path=?2 AND included IS NULL")
        .map_err(|e| e.to_string())?;
    let mut line = Vec::new();
    let result = process::stream_report(cmd, stop, |chunk| {
        for part in chunk.split_inclusive(|&b| b == b'\n') {
            line.extend_from_slice(part);
            if line.len() > 1024 * 1024 {
                return Err(io::Error::other(invalid()));
            }
            if !line.ends_with(b"\n") {
                continue;
            }
            let text = std::str::from_utf8(&line[..line.len() - 1])
                .map_err(|_| io::Error::other(invalid()))?;
            let (sign, path) = text
                .split_once(' ')
                .ok_or_else(|| io::Error::other(invalid()))?;
            let path = path
                .strip_prefix(&prefix)
                .ok_or_else(|| io::Error::other(invalid()))?;
            if !matches!(sign, "+" | "-")
                || mark
                    .execute(rusqlite::params![sign == "+", path])
                    .map_err(io::Error::other)?
                    != 1
            {
                return Err(io::Error::other(invalid()));
            }
            line.clear();
        }
        Ok(ControlFlow::Continue(()))
    })?;
    if result.is_break() || !line.is_empty() {
        return Err(invalid());
    }
    drop(mark);
    drop(insert);
    Ok(db)
}

pub(super) fn list(
    db: &rusqlite::Connection,
    stop: &AtomicBool,
    mut file: Option<&mut dyn Write>,
) -> Result<Report> {
    let mut select = db
        .prepare("SELECT path,size,included FROM input ORDER BY path")
        .map_err(|e| e.to_string())?;
    let mut entries = select.query([]).map_err(|e| e.to_string())?;
    let mut excluded = String::new();
    let mut counts = [0u64; 2];
    let mut bytes = [0u128; 2];
    // Keep siblings together even when sorted paths interleave files and subtrees.
    // The full export retains canonical path order and streams directly to disk.
    let mut folders = std::collections::BTreeMap::<String, String>::new();
    let mut shown = 0;
    let mut partial = false;
    let labels = [Key::FilterOut, Key::FilterIn];
    while let Some(entry) = entries.next().map_err(|e| e.to_string())? {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        let path: String = entry.get(0).map_err(|e| e.to_string())?;
        let size = entry
            .get::<_, Option<i64>>(1)
            .map_err(|e| e.to_string())?
            .map(|n| n as u64);
        let flag: Option<bool> = entry.get(2).map_err(|e| e.to_string())?;
        // Directory pruning omits all entries below the excluded prefix.
        let included = if !excluded.is_empty() && path.starts_with(&excluded) {
            false
        } else {
            excluded.clear();
            if path.ends_with('/') && flag == Some(false) {
                excluded.clone_from(&path);
            }
            if size.is_some() && flag.is_none() {
                return Err(invalid());
            }
            flag.unwrap_or(false)
        };
        let Some(size) = size else {
            continue;
        };
        let index = usize::from(included);
        counts[index] += 1;
        bytes[index] += u128::from(size);
        if let Some(out) = file.as_deref_mut() {
            writeln!(
                out,
                "{}",
                serde_json::json!({"path":path,"included":included,"bytes":size})
            )
            .map_err(|e| e.to_string())?;
        } else if !partial {
            let item = format!(
                "\n{}\t./{} ({})",
                message(labels[index]),
                path.escape_debug(),
                super::size(size)
            );
            if shown + item.len() > 20 * 1024 {
                partial = true;
            } else {
                shown += item.len();
                let parent = path.rsplit_once('/').map_or("", |(dir, _)| dir);
                folders
                    .entry(parent.to_owned())
                    .or_default()
                    .push_str(&item);
            }
        }
    }
    let mut output = String::new();
    row(
        &mut output,
        message(Key::PackFiles),
        &counts.iter().sum::<u64>().to_string(),
    );
    let total = bytes[0] + bytes[1];
    row(
        &mut output,
        message(Key::FilterTotal),
        &u64::try_from(total).map_or_else(|_| format!("{total} B"), exact),
    );
    for i in [1, 0] {
        let size = u64::try_from(bytes[i]).map_or_else(|_| format!("{} B", bytes[i]), exact);
        row(
            &mut output,
            message(labels[i]),
            &format!("{}, {size}", counts[i]),
        );
    }
    row(
        &mut output,
        message(Key::ScanCoverage),
        message(Key::FilterHint),
    );
    if partial {
        row(
            &mut output,
            message(Key::ScanCaution),
            message(Key::ListPartial),
        );
    }
    for group in folders.values() {
        output.push_str(group);
    }
    Ok(Report {
        publication: None,
        details: Some(ReportView::Filters),
        partial,
        output,
    })
}

#[test]
fn exclusion_applies_to_descendants_without_matching_a_sibling_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("input");
    std::fs::create_dir_all(src.join("foo/sub")).unwrap();
    for path in ["foo/sub/данные", "foo/file", "foobar", "other"] {
        std::fs::write(src.join(path), b"abc").unwrap();
    }
    let mut tools = Tools::default();
    tools.options.filters = "- foo/; - other".into();
    let stop = AtomicBool::new(false);
    let output = preview(&tools, &src, None, &stop).unwrap().output;
    assert!(
        output.contains("Included\t1, 3 B") && output.contains("Excluded\t3, 9 B"),
        "{output}"
    );
    let target = dir.path().join("result.jsonl");
    preview(&tools, &src, Some(&target), &stop).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap().lines().count(), 4);
    assert!(preview(&tools, &src, Some(&target), &stop).is_err());
    std::fs::write(src.join("a\n+ forged"), b"x").unwrap();
    assert!(preview(&tools, &src, None, &stop).is_err());
    // An ambiguous filename would fail the walk; invalid destinations take precedence.
    assert_eq!(
        preview(&tools, &src, Some(&src.join("results.jsonl")), &stop).unwrap_err(),
        message(Key::OutsideSource)
    );
}
