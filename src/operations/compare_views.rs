//! Optional views over the retained comparison. Never change selection semantics.
use super::compare::{Files, REPORT_SQL, check, invalid, report_path, sizes};
use super::{Key, Report, Result, message};
use std::{
    io::{BufWriter, Write},
    os::unix::ffi::OsStrExt,
    path::Path,
    sync::atomic::AtomicBool,
};

impl Files {
    pub(crate) fn html(&self, path: &Path, stop: &AtomicBool) -> Result<Report> {
        super::inspect::save_report(path, stop, |out| {
            let mut out = BufWriter::new(out);
            let err = |e: std::io::Error| e.to_string();
            let sql = |e: rusqlite::Error| e.to_string();
            out.write_all(
                b"<!doctype html><meta charset=utf-8><title>DwarFS Studio</title>
                <style>body{font:16px sans-serif}td,th{text-align:left;padding:.4em 1em}
                tr:nth-child(even){background:#eee}td:nth-child(2){white-space:pre-wrap}</style>
                <table><tr><th>Status<th>Path<th>Before (B)<th>After (B)",
            )
            .map_err(err)?;
            let mut stmt = self.db.prepare(REPORT_SQL).map_err(sql)?;
            let mut rows = stmt.query([]).map_err(sql)?;
            while let Some(row) = rows.next().map_err(sql)? {
                check(stop)?;
                let raw = row
                    .get_ref(0)
                    .map_err(sql)?
                    .as_blob()
                    .map_err(|_| invalid())?;
                let name = report_path(std::ffi::OsStr::from_bytes(raw))
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                let status = ["added", "removed", "changed", "matching"]
                    [row.get::<_, usize>(1).map_err(sql)?];
                let (a, b) = sizes(row)?;
                let number = |n: Option<u64>| n.map_or_else(String::new, |v| v.to_string());
                writeln!(
                    out,
                    "<tr><td>{status}<td>{name}<td>{}<td>{}",
                    number(a),
                    number(b)
                )
                .map_err(err)?;
            }
            writeln!(out, "</table>")
                .and_then(|_| out.flush())
                .map_err(err)
        })
    }

    pub(crate) fn renames(&self, stop: &AtomicBool) -> Result<(String, bool)> {
        // Incremental index avoids an unbounded in-memory GROUP BY on digest.
        let index = Files::new()?;
        let sql = |e: rusqlite::Error| e.to_string();
        index.db.execute_batch("CREATE TABLE moves(hash BLOB PRIMARY KEY, old BLOB, new BLOB, nold INTEGER, nnew INTEGER) WITHOUT ROWID").map_err(sql)?;
        let mut add=index.db.prepare("INSERT INTO moves VALUES(coalesce(?1,?2),iif(?1 IS NULL,NULL,?3),iif(?2 IS NULL,NULL,?3),?1 IS NOT NULL,?2 IS NOT NULL)
            ON CONFLICT(hash) DO UPDATE SET old=coalesce(old,excluded.old),new=coalesce(new,excluded.new),nold=nold+excluded.nold,nnew=nnew+excluded.nnew").map_err(sql)?;
        let mut stmt = self
            .db
            .prepare("SELECT a,b,path FROM files WHERE a IS NULL OR b IS NULL")
            .map_err(sql)?;
        let mut rows = stmt.query([]).map_err(sql)?;
        while let Some(row) = rows.next().map_err(sql)? {
            check(stop)?;
            add.execute([
                row.get_ref(0).map_err(sql)?,
                row.get_ref(1).map_err(sql)?,
                row.get_ref(2).map_err(sql)?,
            ])
            .map_err(sql)?;
        }
        let mut pairs = index
            .db
            .prepare("SELECT old,new,nold,nnew FROM moves")
            .map_err(sql)?;
        let mut rows = pairs.query([]).map_err(sql)?;
        let mut out = String::new();
        let mut count = 0u64;
        let mut truncated = false;
        while let Some(row) = rows.next().map_err(sql)? {
            check(stop)?;
            if row.get::<_, usize>(2).map_err(sql)? != 1
                || row.get::<_, usize>(3).map_err(sql)? != 1
            {
                continue;
            }
            count += 1;
            if truncated {
                continue;
            }
            let name = |i: usize| -> Result<String> {
                Ok(report_path(std::ffi::OsStr::from_bytes(
                    row.get_ref(i)
                        .map_err(sql)?
                        .as_blob()
                        .map_err(|_| invalid())?,
                )))
            };
            let line = format!("\nSHA-256\t{} → {}", name(0)?, name(1)?);
            if out.len() + line.len() <= 20000 {
                out.push_str(&line);
            } else {
                out.push_str(&format!(
                    "\n{}\t{}",
                    message(Key::ScanCaution),
                    message(Key::ListPartial)
                ));
                truncated = true;
            }
        }
        Ok((
            format!("{}\t{count}{out}", message(Key::DiffRenames)),
            truncated,
        ))
    }
}

#[test]
fn inserted_line_does_not_cascade_or_hide_a_newline_change() {
    let stop = AtomicBool::new(false);
    assert_eq!(
        text_changes("a\nb\n", "a\nx\nb\n", &stop).unwrap(),
        "+ 2\t\"x\\n\"\n"
    );
    assert!(text_changes("a", "a\n", &stop).unwrap().contains("- 1"));
    assert!(text_changes("a", "a\n", &AtomicBool::new(true)).is_err());
}

// A small, bounded LCS matrix keeps insertions aligned without quadratic growth
// for arbitrary input. Preserve line endings in the escaped display.
pub(crate) fn text_changes(before: &str, after: &str, stop: &AtomicBool) -> Result<String> {
    let lines = |s: &str| s.split_inclusive('\n').take(1025).count();
    if lines(before) > 1024 || lines(after) > 1024 {
        return Err(message(Key::FileUnsupported).into());
    }
    let a: Vec<_> = before.split_inclusive('\n').collect();
    let b: Vec<_> = after.split_inclusive('\n').collect();
    let width = b.len() + 1;
    let mut scores = vec![0u16; (a.len() + 1) * width];
    check(stop)?;
    for i in (0..a.len()).rev() {
        check(stop)?;
        for j in (0..b.len()).rev() {
            let k = i * width + j;
            scores[k] = if a[i] == b[j] {
                1 + scores[k + width + 1]
            } else {
                scores[k + 1].max(scores[k + width])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = String::new();
    while i < a.len() || j < b.len() {
        let k = i * width + j;
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        let line = if j == b.len() || (i < a.len() && scores[k + width] >= scores[k + 1]) {
            i += 1;
            format!("- {i}\t{:?}\n", a[i - 1])
        } else {
            j += 1;
            format!("+ {j}\t{:?}\n", b[j - 1])
        };
        if out.len() + line.len() > 20000 {
            return Err(message(Key::FileUnsupported).into());
        }
        out.push_str(&line);
    }
    Ok(out)
}
