//! Hash regular file paths without extracting files to disk. Keep the two
//! digests per path in one private index, independent of the visible trees.
use super::{
    DWARFSEXTRACT, ImageStamp, Key, Report, Result, Tools, local_compare, message, process,
    sandbox_with_identity,
};
use crate::browser::budget::{Budget, Reservation};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    ops::ControlFlow,
    os::unix::ffi::OsStrExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    Ok(())
}

pub(super) fn hash(mut reader: impl Read, stop: &AtomicBool) -> Result<[u8; 32]> {
    let mut sha = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        check(stop)?;
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(sha.finalize().into());
        }
        sha.update(&buf[..n]);
    }
}

pub(super) const REPORT_SQL: &str = "SELECT path, CASE WHEN a IS NULL THEN 0
                               WHEN b IS NULL THEN 1
                               WHEN a!=b THEN 2 ELSE 3 END,sa,sb,a,b
             FROM files ORDER BY path";
pub(super) fn sizes(row: &rusqlite::Row<'_>) -> Result<(Option<u64>, Option<u64>)> {
    let get = |i: usize| {
        row.get::<_, Option<i64>>(i)
            .map(|v| v.map(|n| n as u64))
            .map_err(|e| e.to_string())
    };
    Ok((get(2)?, get(3)?))
}
fn format_size(n: Option<u64>) -> String {
    n.map_or_else(|| "—".into(), |n| format!("{n} B"))
}
pub(crate) struct Files {
    pub(crate) stamps: [Option<ImageStamp>; 2],
    // Visible changes are always a prefix of the 20 KiB changed-only report.
    // Keep eligible rows across filters so a cancelled refresh preserves actions.
    pub(crate) text_sizes: std::collections::BTreeMap<String, [u64; 2]>,
    pub(super) db: rusqlite::Connection,
    _cache: Reservation,
    pub(crate) right: bool,
}

// Keep control bytes and non-UTF-8 names distinguishable without quoting ordinary paths.
pub(super) fn report_path(path: &std::ffi::OsStr) -> String {
    match path.to_str() {
        Some(text) if !text.contains(char::is_control) && !text.starts_with('"') => text.to_owned(),
        _ => format!("{path:?}"),
    }
}

// Metadata keys reserve their first three bytes for entry type flags.
// Content comparisons contain only regular files.
fn selectable(key: &[u8], content: bool) -> bool {
    content || matches!(key, [_, 1, _, ..] | [_, _, 1, ..])
}

fn browser_path(path: &[u8]) -> bool {
    std::str::from_utf8(path).is_ok_and(|s| !s.contains('\u{fffd}'))
}

pub(super) fn invalid() -> String {
    message(Key::ContentInvalid).to_owned()
}

impl Files {
    pub(crate) fn new() -> Result<Self> {
        Self::with_budget(&Budget::shared())
    }

    fn with_budget(budget: &Budget) -> Result<Self> {
        let cache = budget.index_cache()?;
        let db = super::temporary_index()?;
        let kib = i64::try_from(cache.bytes() / 1024).map_err(|e| e.to_string())?;
        db.pragma_update(None, "cache_size", -kib)
            .map_err(|e| e.to_string())?;
        db.execute_batch(
            "BEGIN; CREATE TABLE files(path BLOB PRIMARY KEY, a BLOB, b BLOB, sa INTEGER, sb INTEGER, hard INTEGER DEFAULT 0, mode INTEGER, uid INTEGER, gid INTEGER, mtime INTEGER) WITHOUT ROWID;",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            db,
            text_sizes: Default::default(),
            _cache: cache,
            right: false,
            stamps: [None, None],
        })
    }

    pub(crate) fn insert_sized(
        &self,
        path: &Path,
        hash: [u8; 32],
        size: Option<u64>,
    ) -> Result<()> {
        self.insert_entry(path, hash, size, false, None)
    }

    fn insert_entry(
        &self,
        path: &Path,
        hash: [u8; 32],
        size: Option<u64>,
        hard: bool,
        header: Option<&tar::Header>,
    ) -> Result<()> {
        let path = path.as_os_str().as_bytes();
        if path
            .split(|&b| b == b'/')
            .any(|p| matches!(p, b"" | b"." | b".."))
        {
            return Err(invalid());
        }
        let sql = if self.right {
            "INSERT INTO files(path,b,sb) VALUES (?1,?2,?3)
             ON CONFLICT(path) DO UPDATE SET b=excluded.b,sb=excluded.sb WHERE b IS NULL"
        } else {
            "INSERT INTO files(path,a,sa,hard,mode,uid,gid,mtime)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(path) DO NOTHING"
        };
        let inserted = self
            .db
            .prepare_cached(sql)
            .and_then(|mut s| {
                let bytes = size.map(|n| n as i64);
                if self.right {
                    s.execute(rusqlite::params![path, hash, bytes])
                } else {
                    s.execute(rusqlite::params![
                        path,
                        hash,
                        bytes,
                        hard,
                        header.and_then(|h| h.mode().ok()).map(|m| m & 0o7777),
                        header.and_then(|h| h.uid().ok()).map(|n| n as i64),
                        header.and_then(|h| h.gid().ok()).map(|n| n as i64),
                        header.and_then(|h| h.mtime().ok()).map(|n| n as i64),
                    ])
                }
            })
            .map_err(|e| e.to_string())?;
        if inserted != 1 {
            return Err(invalid());
        }
        Ok(())
    }

    fn hardlink(&self, target: &Path) -> Result<([u8; 32], u64)> {
        let sql = if self.right {
            "SELECT b,sb FROM files WHERE path=?1"
        } else {
            "SELECT a,sa FROM files WHERE path=?1"
        };
        self.db
            .prepare_cached(sql)
            .and_then(|mut s| {
                s.query_row([target.as_os_str().as_bytes()], |row| {
                    Ok((row.get(0)?, row.get::<_, i64>(1)? as u64))
                })
            })
            .map_err(|_| invalid())
    }

    #[cfg(test)]
    pub(crate) fn report(
        &mut self,
        from: &Path,
        to: &Path,
        stop: &AtomicBool,
        scope: Key,
    ) -> Result<Report> {
        self.filtered(from, to, stop, scope, None)
    }

    pub(crate) fn filtered(
        &mut self,
        from: &Path,
        to: &Path,
        stop: &AtomicBool,
        scope: Key,
        filter: Option<u8>,
    ) -> Result<Report> {
        let mut stmt = self.db.prepare(REPORT_SQL).map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        let labels = [
            Key::DiffRight,
            Key::DiffLeft,
            Key::DiffModified,
            Key::DiffSame,
        ];
        let mut counts = [0u64; 4];
        let mut sides = [false; 2];
        let mut unsupported = [false; 2];
        let mut lines = String::new();
        let mut partial = false;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            check(stop)?;
            let status = usize::from(row.get::<_, u8>(1).map_err(|e| e.to_string())?);
            counts[status] += 1;
            let bytes = row
                .get_ref(0)
                .map_err(|e| e.to_string())?
                .as_blob()
                .map_err(|_| invalid())?;
            let mut regular_pair = status == 2;
            if status != 3 {
                let supported = browser_path(bytes);
                regular_pair &= supported;
                for (i, found) in sides.iter_mut().enumerate() {
                    let Ok(key) = row.get_ref(4 + i).map_err(|e| e.to_string())?.as_blob() else {
                        continue;
                    };
                    regular_pair &= scope == Key::ContentScope || matches!(key, [_, 1, ..]);
                    if selectable(key, scope == Key::ContentScope) {
                        unsupported[i] |= !supported;
                        *found = !unsupported[i];
                    }
                }
            }
            if filter.map_or(status < 3, |n| usize::from(n) == status) && !partial {
                let path = std::ffi::OsStr::from_bytes(bytes);
                let sizes = sizes(row)?;
                let line = format!(
                    "\n{}\t{}  [{} → {}]",
                    message(labels[status]),
                    report_path(path),
                    format_size(sizes.0),
                    format_size(sizes.1)
                );
                if lines.len() + line.len() > 20 * 1024 {
                    partial = true;
                } else {
                    lines.push_str(&line);
                    if regular_pair
                        && let (Some(a), Some(b)) = sizes
                        && a.max(b) <= super::preview::MAX_TEXT as u64
                        && let Some(name) = path.to_str()
                        && !name.starts_with('"')
                        && !name.contains(char::is_control)
                    {
                        self.text_sizes.insert(name.to_owned(), [a, b]);
                    }
                }
            }
        }
        check(stop)?;
        let result = if counts == [0; 4] {
            Key::DiffEmpty
        } else if counts[..3] == [0; 3] {
            Key::DiffEqual
        } else {
            Key::DiffFound
        };
        let mut output = String::new();
        let mut add = |key, value: &str| super::row(&mut output, message(key), value);
        add(Key::DiffResult, message(result));
        add(Key::ScanCoverage, message(scope));
        add(Key::DiffFirst, &report_path(from.as_os_str()));
        add(Key::DiffSecond, &report_path(to.as_os_str()));
        for index in [3, 2, 1, 0] {
            add(labels[index], &counts[index].to_string());
        }
        if unsupported.contains(&true) {
            add(Key::ScanCaution, message(Key::UnsupportedSelection));
        }
        if partial {
            add(Key::ScanCaution, message(Key::DiffTruncated));
        }
        if !lines.is_empty() {
            add(Key::DiffStatus, message(Key::DiffPath));
            output.push_str(&lines);
        }
        Ok(Report {
            output,
            details: Some(super::ReportView::Comparison {
                filter,
                selectable: sides,
                counts,
            }),
            publication: None,
            partial,
        })
    }

    pub(crate) fn export(&self, path: &Path, json: bool, stop: &AtomicBool) -> Result<Report> {
        super::inspect::save_report(path, stop, |out| {
            let mut writer = io::BufWriter::new(out);
            let mut stmt = self.db.prepare(REPORT_SQL).map_err(|e| e.to_string())?;
            let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
            let io_err = |e: io::Error| e.to_string();
            writer
                .write_all(if json {
                    b"["
                } else {
                    b"status,path,before_bytes,after_bytes,path_hex\r\n"
                })
                .map_err(io_err)?;
            let mut first = true;
            while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                check(stop)?;
                let raw = row
                    .get_ref(0)
                    .map_err(|e| e.to_string())?
                    .as_blob()
                    .map_err(|_| invalid())?;
                let status = ["added", "removed", "changed", "matching"]
                    [usize::from(row.get::<_, u8>(1).map_err(|e| e.to_string())?)];
                let (before, after) = sizes(row)?;
                let mut hex = String::with_capacity(raw.len() * 2);
                for b in raw {
                    use std::fmt::Write as _;
                    let _ = write!(hex, "{b:02x}");
                }
                if json {
                    if !first {
                        writer.write_all(b",").map_err(io_err)?;
                    }
                    first = false;
                    serde_json::to_writer(
                        &mut writer,
                        &serde_json::json!({
                            "status":status,
                            "path":std::str::from_utf8(raw).ok(),
                            "path_hex":hex,
                            "before_bytes":before,
                            "after_bytes":after
                        }),
                    )
                    .map_err(|e| e.to_string())?;
                } else {
                    let path = report_path(std::ffi::OsStr::from_bytes(raw));
                    let guard = if path.trim_start().starts_with(['=', '+', '-', '@']) {
                        "'"
                    } else {
                        ""
                    };
                    let num = |n: Option<u64>| n.map(|v| v.to_string()).unwrap_or_default();
                    write!(
                        writer,
                        "{status},\"{guard}{}\",{},{},{hex}\r\n",
                        path.replace('"', "\"\""),
                        num(before),
                        num(after)
                    )
                    .map_err(io_err)?;
                }
            }
            if json {
                writer.write_all(b"]\n").map_err(io_err)?;
            }
            writer.flush().map_err(io_err)
        })
    }

    pub(crate) fn changed(
        &self,
        right: bool,
        content: bool,
        stop: &AtomicBool,
    ) -> Result<std::collections::HashSet<Vec<u8>>> {
        let fields = if right { "b,a" } else { "a,b" };
        let mut stmt = self
            .db
            .prepare(&format!("SELECT path,{fields} FROM files WHERE a IS NOT b"))
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        let mut paths = std::collections::HashSet::new();
        let mut budget = 1024 * 1024usize;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            check(stop)?;
            let Some(key) = row
                .get::<_, Option<[u8; 32]>>(1)
                .map_err(|e| e.to_string())?
            else {
                continue;
            };
            if !selectable(&key, content) {
                continue;
            }
            let path = row.get::<_, Vec<u8>>(0).map_err(|e| e.to_string())?;
            if !browser_path(&path) {
                return Err(message(Key::UnsupportedSelection).into());
            }
            budget = budget
                .checked_sub(path.len() * 2 + 32)
                .ok_or_else(|| message(Key::DiffSelectionLimit).to_owned())?;
            paths.insert(path);
        }
        if paths.is_empty() {
            return Err(message(Key::NoChanges).into());
        }
        Ok(paths)
    }

    fn archive(&self, reader: impl Read, stop: &AtomicBool) -> Result<()> {
        let mut archive = tar::Archive::new(reader);
        for entry in archive.entries().map_err(|e| e.to_string())? {
            check(stop)?;
            let mut entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.header().entry_type();
            let path = entry.path().map_err(|e| e.to_string())?.into_owned();
            let (digest, size) = if kind.is_file() {
                let expected = entry.size();
                let mut limited = (&mut entry).take(expected);
                let digest = hash(&mut limited, stop)?;
                if limited.limit() != 0 {
                    return Err(invalid());
                }
                (digest, expected)
            } else if kind.is_hard_link() {
                self.hardlink(
                    &entry
                        .link_name()
                        .map_err(|e| e.to_string())?
                        .ok_or_else(invalid)?,
                )?
            } else if kind.is_dir() || kind.is_symlink() {
                continue;
            } else {
                return Err(invalid());
            };
            self.insert_entry(
                &path,
                digest,
                Some(size),
                kind.is_hard_link(),
                Some(entry.header()),
            )?;
        }
        // tar accepts EOF in place of its first zero block. Require the
        // second block and drain all padding to reject truncated streams.
        let mut tail = archive.into_inner();
        let mut buf = [0; 512];
        tail.read_exact(&mut buf).map_err(|_| invalid())?;
        if buf != [0; 512] {
            return Err(invalid());
        }
        loop {
            check(stop)?;
            let n = tail.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok(());
            }
            if buf[..n].iter().any(|&b| b != 0) {
                return Err(invalid());
            }
        }
    }

    pub(super) fn image(
        &self,
        tools: &Tools,
        image: &Path,
        stop: &AtomicBool,
    ) -> Result<ImageStamp> {
        self.image_matching(tools, image, &[], stop)
    }
    pub(super) fn image_matching(
        &self,
        tools: &Tools,
        image: &Path,
        patterns: &[String],
        stop: &AtomicBool,
    ) -> Result<ImageStamp> {
        let (mut cmd, stamp) = sandbox_with_identity(tools, DWARFSEXTRACT, image, None, false)?;
        for pattern in patterns {
            cmd.arg(format!("--pattern={pattern}"));
        }
        cmd.args([
            "--input",
            "/input.dwarfs",
            "--format=gnutar",
            "--skip-devices",
            "--skip-specials",
        ]);
        tools.options.read(&mut cmd)?;
        let (reader, mut writer) = io::pipe().map_err(|e| e.to_string())?;
        std::thread::scope(|scope| {
            let producer = scope.spawn(move || {
                process::stream_report(cmd, stop, |chunk| match writer.write_all(chunk) {
                    Ok(()) => Ok(ControlFlow::Continue(())),
                    Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(ControlFlow::Break(())),
                    Err(e) => Err(e),
                })
            });
            let parsed = self.archive(io::BufReader::new(reader), stop);
            let status = producer.join().map_err(|_| invalid())?;
            check(stop)?;
            let ended_early = status?.is_break();
            parsed?;
            if ended_early {
                return Err(invalid());
            }
            stamp.verify(image)?;
            Ok(stamp)
        })
    }
}

pub(crate) fn compare_content(
    mut tools: Tools,
    from: &Path,
    to: &Path,
    other_offset: Option<String>,
    stop: &AtomicBool,
) -> Result<(Report, Files)> {
    check(stop)?;
    let target = other_offset
        .as_ref()
        .map(|_| {
            to.metadata()
                .map(|m| ImageStamp::from_metadata(&m))
                .map_err(|e| e.to_string())
        })
        .transpose()?;
    let mut files = Files::new()?;
    files.stamps[0] = Some(files.image(&tools, from, stop)?);
    files.right = true;
    if let Some(offset) = other_offset {
        tools.options.offset = offset;
        files.stamps[1] = Some(files.image(&tools, to, stop)?);
    } else {
        local_compare::scan(to, stop, &files)?;
    }
    let report = files.filtered(from, to, stop, Key::ContentScope, None)?;
    if files.stamps[1] != target {
        return Err(message(Key::ComparisonChanged).into());
    }
    for (stamp, path) in files.stamps.iter().zip([from, to]) {
        if let Some(stamp) = stamp {
            stamp.verify(path)?;
        }
    }
    Ok((report, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operations::Operation;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn comparison_cache_fits_remaining_memory_and_returns_it_on_close() {
        let budget = Budget::new(2 * 1024 * 1024);
        let files = Files::with_budget(&budget).unwrap();
        let cache_kib: i64 = files
            .db
            .query_row("PRAGMA cache_size", [], |row| row.get(0))
            .unwrap();
        assert_eq!(cache_kib, -1024);
        assert_eq!(budget.remaining(), 1024 * 1024);
        files
            .insert_sized(Path::new("one"), [0; 32], Some(1))
            .unwrap();
        drop(files);
        assert_eq!(budget.remaining(), 2 * 1024 * 1024);
        assert!(Files::with_budget(&Budget::new(0)).is_err());
    }

    #[test]
    fn content_compare_detects_same_size_edits_and_handles_hardlinks_and_newlines()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        fs::create_dir(&source)?;
        let first = root.path().join("first.dwarfs");
        let second = root.path().join("second.dwarfs");
        fs::write(source.join("a\nb"), b"ABC")?;
        fs::write(source.join("original"), b"linked")?;
        fs::hard_link(source.join("original"), source.join("alias"))?;
        symlink("original", source.join("ignored-link"))?;
        fs::write(source.join("old"), b"old")?;
        let tools = Tools::default();
        let stop = AtomicBool::new(false);
        let pack = |path: &Path| {
            Operation::Pack {
                source: source.clone(),
                output: path.to_owned(),
                level: 0,
            }
            .run(&tools, &stop, &mut |_| {})
        };
        pack(&first)?;
        let (same, _) = compare_content(tools.clone(), &first, &source, None, &stop)?;
        assert!(
            same.output.starts_with("Result\tNo differences found\n")
                && same.output.contains("Matching\t4\n"),
            "{}",
            same.output
        );
        fs::write(source.join("a\nb"), b"XYZ")?;
        fs::remove_file(source.join("old"))?;
        fs::write(source.join("new"), b"new")?;
        pack(&second)?;
        for (target, offset) in [(&source, None), (&second, Some(String::new()))] {
            let (report, _) = compare_content(tools.clone(), &first, target, offset, &stop)?;
            assert!(
                report
                    .output
                    .ends_with("Matching\t2\nChanged\t1\nOnly in first\t1\nOnly in second\t1\nStatus\tRelative path\nChanged\t\"a\\nb\"  [3 B → 3 B]\nOnly in second\tnew  [— → 3 B]\nOnly in first\told  [3 B → —]"),
                "{}",
                report.output
            );
        }
        fs::write(&second, b"broken")?;
        assert!(compare_content(tools, &first, &second, Some(String::new()), &stop).is_err());
        Ok(())
    }

    #[test]
    fn text_comparison_requires_two_small_regular_files_and_follows_status_filters() {
        let mut files = Files::new().unwrap();
        let stop = AtomicBool::new(false);
        let limit = 256 * 1024;
        for side in [false, true] {
            files.right = side;
            for (name, regular, size) in [
                ("ok", true, Some(limit)),
                ("dir", false, Some(1)),
                ("link", false, Some(1)),
                ("replaced", side, Some(1)),
                ("missing", true, None),
                ("large_first", true, Some(if side { 1 } else { limit + 1 })),
                ("large_last", true, Some(if side { limit + 1 } else { 1 })),
                ("control\t", true, Some(1)),
            ] {
                let mut key = [0; 32];
                key[0] = u8::from(name == "dir");
                key[1] = u8::from(regular);
                key[2] = u8::from(name == "link");
                key[3] = u8::from(side);
                files.insert_sized(Path::new(name), key, size).unwrap();
            }
        }
        let (a, b) = (Path::new("one"), Path::new("two"));
        let report = files
            .filtered(a, b, &stop, Key::ComparisonScope, Some(2))
            .unwrap();
        assert!(report.output.contains("Changed\tlink  [1 B → 1 B]"));
        assert_eq!(files.text_sizes.len(), 1);
        assert_eq!(files.text_sizes["ok"], [limit, limit]);
    }

    #[test]
    fn empty_inputs_are_not_reported_as_verified_matches() {
        let mut files = Files::new().unwrap();
        let report = files
            .report(
                Path::new("one"),
                Path::new("two"),
                &AtomicBool::new(false),
                Key::ContentScope,
            )
            .unwrap();
        assert_eq!(
            report.details,
            Some(crate::operations::ReportView::Comparison {
                filter: None,
                counts: [0; 4],
                selectable: [false; 2]
            })
        );
        assert!(report.output.starts_with("Result\tNo entries to compare\n"));
        assert!(
            report
                .output
                .lines()
                .all(|line| line.matches('\t').count() == 1)
        );
    }

    #[test]
    fn content_compare_rejects_truncation_duplicate_paths_and_cancellation() {
        let files = Files::new().unwrap();
        let stop = AtomicBool::new(false);
        assert!(files.archive(&[0; 512][..], &stop).is_err());
        assert!(
            files
                .insert_sized(Path::new("../a"), [0; 32], None)
                .is_err()
        );
        files.insert_sized(Path::new("a"), [0; 32], None).unwrap();
        assert!(files.insert_sized(Path::new("a"), [0; 32], None).is_err());
        assert!(hash(&b"data"[..], &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn content_compare_caps_lines_but_counts_every_path() {
        let mut files = Files::new().unwrap();
        for index in (0..4096).rev() {
            files
                .insert_sized(Path::new(&format!("dir/{index:04}")), [1; 32], None)
                .unwrap();
        }
        let report = files
            .report(
                Path::new("a"),
                Path::new("b"),
                &AtomicBool::new(false),
                Key::ContentScope,
            )
            .unwrap();
        assert!(report.partial && report.output.len() < 24 * 1024);
        assert!(
            report.output.contains("Only in first\t4096\n")
                && report.output.contains("Only in first\tdir/0000  [— → —]\n")
                && report.output.contains(message(Key::DiffTruncated))
        );
    }
    #[test]
    fn full_exports_cover_matching_rows_and_escape_untrusted_names()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let mut files = Files::new()?;
        let names = [
            "=2+2",
            "   +7",
            "-1",
            "@SUM(3)",
            "tab\tand\nline",
            "quoted\"a,b",
            "same",
        ];
        for name in names {
            files.insert_sized(Path::new(name), [0; 32], Some(12))?;
        }
        files.right = true;
        files.insert_sized(Path::new("same"), [0; 32], Some(12))?;
        files.insert_sized(Path::new("=2+2"), [2; 32], Some(25))?;
        let stop = AtomicBool::new(false);
        let csv = root.path().join("summary.csv");
        let json = root.path().join("summary.json");
        files.export(&csv, false, &stop)?;
        files.export(&json, true, &stop)?;
        let text = fs::read_to_string(csv)?;
        assert_eq!(text.lines().count(), 8);
        for prefix in ["'=2+2", "'   +7", "'-1", "'@SUM(3)"] {
            assert!(text.contains(prefix), "{text}");
        }
        assert!(text.contains(r#""quoted""a,b""#));
        assert!(text.contains("matching,\"same\",12,12,"));
        assert!(!text.contains('\t'));
        let data: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(json)?)?;
        assert_eq!(data.len(), 7);
        for name in names {
            assert!(data.iter().any(|row| row["path"] == name));
        }
        let changed = data.iter().find(|row| row["status"] == "changed").unwrap();
        assert_eq!(changed["before_bytes"], 12);
        assert_eq!(changed["after_bytes"], 25);
        let filtered = files.filtered(
            Path::new("a"),
            Path::new("b"),
            &stop,
            Key::ContentScope,
            Some(3),
        )?;
        assert!(filtered.output.contains("Matching\tsame  [12 B → 12 B]"));
        assert!(!filtered.output.contains("=2+2"));
        assert!(files.text_sizes.is_empty());
        files.filtered(
            Path::new("a"),
            Path::new("b"),
            &stop,
            Key::ContentScope,
            Some(2),
        )?;
        assert_eq!(files.text_sizes["=2+2"], [12, 25]);
        let cancelled = root.path().join("cancel.csv");
        assert!(
            files
                .export(&cancelled, false, &AtomicBool::new(true))
                .is_err()
        );
        assert!(!cancelled.exists());
        Ok(())
    }

    #[test]
    fn extracting_changes_preserves_literal_paths_including_new_hardlinks()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        fs::create_dir(&source)?;
        let first = root.path().join("first.dwarfs");
        let second = root.path().join("second.dwarfs");
        let tools = Tools::default();
        let stop = AtomicBool::new(false);
        let pack = |path: &Path| {
            Operation::Pack {
                source: source.clone(),
                output: path.to_owned(),
                level: 0,
            }
            .run(&tools, &stop, &mut |_| {})
        };
        fs::write(source.join("a"), b"unchanged")?;
        fs::write(source.join("file*"), b"old")?;
        fs::write(source.join("filez"), b"unselected")?;
        pack(&first)?;
        fs::write(source.join("file*"), b"new")?;
        fs::hard_link(source.join("a"), source.join("new-alias"))?;
        pack(&second)?;
        let (_, index) =
            compare_content(tools.clone(), &first, &second, Some(String::new()), &stop)?;
        let tree = super::super::browse(&tools, &second, &stop)?;
        let selected = tree.change_selection()(index.changed(true, true, &stop)?, &stop)?;
        assert_eq!(selected.selected_count(), 2);
        let mut extraction = tools.clone();
        extraction.patterns = selected.patterns()?;
        let output = root.path().join("out");
        Operation::Extract {
            image: second,
            output: output.clone(),
            pattern: String::new(),
        }
        .run(&extraction, &stop, &mut |_| {})?;
        assert_eq!(fs::read(output.join("new-alias"))?, b"unchanged");
        assert_eq!(fs::read(output.join("file*"))?, b"new");
        assert!(!output.join("filez").exists());
        assert!(!output.join("a").exists());
        Ok(())
    }
}

#[test]
fn oversized_comparison_does_not_suggest_filtering_the_report() {
    let files = Files::new().unwrap();
    let name = "x".repeat(220);
    for i in 0..2300 {
        files
            .insert_sized(Path::new(&format!("{i:05}-{name}")), [1; 32], Some(1))
            .unwrap();
    }
    let error = files
        .changed(false, true, &AtomicBool::new(false))
        .unwrap_err();
    assert_eq!(error, message(Key::DiffSelectionLimit));
}
#[test]
fn non_utf8_changes_export_losslessly_and_never_partially_select_a_side() {
    let mut files = Files::new().unwrap();
    let invalid = Path::new(std::ffi::OsStr::from_bytes(b"bad\xff"));
    files.insert_sized(invalid, [1; 32], Some(42)).unwrap();
    files
        .insert_sized(Path::new("other"), [1; 32], Some(4))
        .unwrap();
    files.right = true;
    files
        .insert_sized(Path::new("valid"), [2; 32], Some(5))
        .unwrap();
    let stop = AtomicBool::new(false);
    let report = files
        .report(Path::new("a"), Path::new("b"), &stop, Key::ContentScope)
        .unwrap();
    assert!(matches!(
        report.details,
        Some(super::ReportView::Comparison {
            selectable: [false, true],
            ..
        })
    ));
    assert!(files.changed(false, true, &stop).is_err());
    assert_eq!(files.changed(true, true, &stop).unwrap().len(), 1);
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("diff.json");
    files.export(&out, true, &stop).unwrap();
    let data: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(out).unwrap()).unwrap();
    assert!(data[0]["path"].is_null());
    assert_eq!(data[0]["path_hex"], "626164ff");
}

#[test]
fn unique_rename_suggestions_never_pair_ambiguous_duplicates() {
    let mut files = Files::new().unwrap();
    for (name, id) in [("gone", 1), ("copy", 2), ("copy2", 2)] {
        files
            .insert_sized(Path::new(name), [id; 32], Some(1))
            .unwrap();
    }
    files.right = true;
    for (name, id) in [("new<&>", 1), ("moved", 2)] {
        files
            .insert_sized(Path::new(name), [id; 32], Some(1))
            .unwrap();
    }
    let stop = AtomicBool::new(false);
    let (suggestions, truncated) = files.renames(&stop).unwrap();
    assert!(!truncated);
    assert!(suggestions.contains("gone → new<&>"));
    assert!(!suggestions.contains("moved"));
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("changes.html");
    files.html(&path, &stop).unwrap();
    let html = std::fs::read_to_string(path).unwrap();
    assert!(html.contains("new&lt;&amp;&gt;") && !html.contains("new<&>"));
}
