//! Hash regular file paths without extracting files to disk. Keep the two
//! digests per path in one private index, independent of the visible trees.
use super::{DWARFSEXTRACT, Key, Report, Result, Tools, local_compare, message, process, sandbox};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    ops::ControlFlow,
    os::unix::ffi::OsStrExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn check(stop: &AtomicBool) -> Result<()> {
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

pub(crate) struct Files {
    db: rusqlite::Connection,
    pub(crate) right: bool,
}

// Keep control bytes and non-UTF-8 names distinguishable without quoting ordinary paths.
fn report_path(path: &std::ffi::OsStr) -> String {
    match path.to_str() {
        Some(text) if !text.contains(char::is_control) && !text.starts_with('"') => text.to_owned(),
        _ => format!("{path:?}"),
    }
}

fn invalid() -> String {
    message(Key::ContentInvalid).to_owned()
}

impl Files {
    pub(crate) fn new() -> Result<Self> {
        let db = super::temporary_index()?;
        db.execute_batch(
            "BEGIN; CREATE TABLE files(path BLOB PRIMARY KEY, a BLOB, b BLOB) WITHOUT ROWID;",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self { db, right: false })
    }

    pub(crate) fn insert(&self, path: &Path, hash: [u8; 32]) -> Result<()> {
        let path = path.as_os_str().as_bytes();
        if path
            .split(|&b| b == b'/')
            .any(|p| matches!(p, b"" | b"." | b".."))
        {
            return Err(invalid());
        }
        let sql = if self.right {
            "INSERT INTO files(path,b) VALUES (?1,?2)
             ON CONFLICT(path) DO UPDATE SET b=excluded.b WHERE b IS NULL"
        } else {
            "INSERT INTO files(path,a) VALUES (?1,?2) ON CONFLICT(path) DO NOTHING"
        };
        let inserted = self
            .db
            .prepare_cached(sql)
            .and_then(|mut s| s.execute([path, &hash[..]]))
            .map_err(|e| e.to_string())?;
        if inserted != 1 {
            return Err(invalid());
        }
        Ok(())
    }

    fn hardlink(&self, target: &Path) -> Result<[u8; 32]> {
        let sql = if self.right {
            "SELECT b FROM files WHERE path=?1"
        } else {
            "SELECT a FROM files WHERE path=?1"
        };
        self.db
            .prepare_cached(sql)
            .and_then(|mut s| s.query_row([target.as_os_str().as_bytes()], |row| row.get(0)))
            .map_err(|_| invalid())
    }

    pub(crate) fn report(
        &self,
        from: &Path,
        to: &Path,
        stop: &AtomicBool,
        scope: Key,
    ) -> Result<Report> {
        let mut stmt = self
            .db
            .prepare(
                "SELECT path, CASE WHEN a IS NULL THEN 0
                               WHEN b IS NULL THEN 1
                               WHEN a!=b THEN 2 ELSE 3 END
             FROM files ORDER BY path",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        let labels = [
            Key::DiffRight,
            Key::DiffLeft,
            Key::DiffModified,
            Key::DiffSame,
        ];
        let mut counts = [0u64; 4];
        let mut lines = String::new();
        let mut partial = false;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            check(stop)?;
            let status = usize::from(row.get::<_, u8>(1).map_err(|e| e.to_string())?);
            counts[status] += 1;
            if status < 3 && !partial {
                let bytes = row
                    .get_ref(0)
                    .map_err(|e| e.to_string())?
                    .as_blob()
                    .map_err(|_| invalid())?;
                let path = std::ffi::OsStr::from_bytes(bytes);
                let line = format!("\n{}\t{}", message(labels[status]), report_path(path));
                if lines.len() + line.len() > 20 * 1024 {
                    partial = true;
                } else {
                    lines.push_str(&line);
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
        if partial {
            add(Key::ScanCaution, message(Key::DiffTruncated));
        }
        if !lines.is_empty() {
            add(Key::DiffStatus, message(Key::DiffPath));
            output.push_str(&lines);
        }
        Ok(Report {
            output,
            details: Some(super::ReportView::Comparison),
            image: None,
            partial,
        })
    }

    fn archive(&self, reader: impl Read, stop: &AtomicBool) -> Result<()> {
        let mut archive = tar::Archive::new(reader);
        for entry in archive.entries().map_err(|e| e.to_string())? {
            check(stop)?;
            let mut entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.header().entry_type();
            let path = entry.path().map_err(|e| e.to_string())?.into_owned();
            let digest = if kind.is_file() {
                let expected = entry.size();
                let mut limited = (&mut entry).take(expected);
                let digest = hash(&mut limited, stop)?;
                if limited.limit() != 0 {
                    return Err(invalid());
                }
                digest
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
            self.insert(&path, digest)?;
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

    fn image(&self, tools: &Tools, image: &Path, stop: &AtomicBool) -> Result<()> {
        let mut cmd = sandbox(tools, DWARFSEXTRACT, image, None)?;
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
            Ok(())
        })
    }
}

pub(crate) fn compare_content(
    mut tools: Tools,
    from: &Path,
    to: &Path,
    other_offset: Option<String>,
    stop: &AtomicBool,
) -> Result<Report> {
    check(stop)?;
    let stamp = |path: &Path| {
        use std::os::unix::fs::MetadataExt;
        path.metadata()
            .map(|m| (m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec()))
            .map_err(|e| e.to_string())
    };
    let source = stamp(from)?;
    let target = other_offset.as_ref().map(|_| stamp(to)).transpose()?;
    let mut files = Files::new()?;
    files.image(&tools, from, stop)?;
    files.right = true;
    if let Some(offset) = other_offset {
        tools.options.offset = offset;
        files.image(&tools, to, stop)?;
    } else {
        local_compare::scan(to, stop, &files)?;
    }
    let report = files.report(from, to, stop, Key::ContentScope)?;
    if stamp(from)? != source || (target.is_some() && Some(stamp(to)?) != target) {
        return Err(message(Key::ComparisonChanged).into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operations::Operation;
    use std::{fs, os::unix::fs::symlink};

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
        let same = compare_content(tools.clone(), &first, &source, None, &stop)?;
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
            let report = compare_content(tools.clone(), &first, target, offset, &stop)?;
            assert!(
                report
                    .output
                    .ends_with("Matching\t2\nChanged\t1\nOnly in first\t1\nOnly in second\t1\nStatus\tRelative path\nChanged\t\"a\\nb\"\nOnly in second\tnew\nOnly in first\told"),
                "{}",
                report.output
            );
        }
        fs::write(&second, b"broken")?;
        assert!(compare_content(tools, &first, &second, Some(String::new()), &stop).is_err());
        Ok(())
    }

    #[test]
    fn empty_inputs_are_not_reported_as_verified_matches() {
        let files = Files::new().unwrap();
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
            Some(crate::operations::ReportView::Comparison)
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
        assert!(files.insert(Path::new("../a"), [0; 32]).is_err());
        files.insert(Path::new("a"), [0; 32]).unwrap();
        assert!(files.insert(Path::new("a"), [0; 32]).is_err());
        assert!(hash(&b"data"[..], &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn content_compare_caps_lines_but_counts_every_path() {
        let files = Files::new().unwrap();
        for index in (0..4096).rev() {
            files
                .insert(Path::new(&format!("dir/{index:04}")), [1; 32])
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
                && report.output.contains("Only in first\tdir/0000\n")
                && report.output.contains(message(Key::DiffTruncated))
        );
    }
}
