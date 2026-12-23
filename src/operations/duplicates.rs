//! Reuse the sandboxed hash pass. Equal paths sharing a file inode are not
//! independent copies, even when several independent copies also exist.
use super::{Key, Report, ReportView, Result, Tools, compare::Files, exact, message, row};
use std::{
    os::unix::ffi::OsStrExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) fn find(tools: &Tools, image: &Path, stop: &AtomicBool) -> Result<Report> {
    let files = Files::new()?;
    // Build the index incrementally to avoid a whole-image sort in temporary memory.
    files
        .db
        .execute_batch("CREATE INDEX digest ON files(a)")
        .map_err(|e| e.to_string())?;
    files.image(tools, image, stop)?;
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    report(&files, stop)
}

fn report(files: &Files, stop: &AtomicBool) -> Result<Report> {
    let db = &files.db;
    let mut groups = db
        .prepare("SELECT a,MAX(sa),COUNT(*)-SUM(hard),SUM(hard) FROM files GROUP BY a")
        .map_err(|e| e.to_string())?;
    let mut rows = groups.query([]).map_err(|e| e.to_string())?;
    let mut paths = db
        .prepare("SELECT path,hard FROM files WHERE a=?1 ORDER BY path")
        .map_err(|e| e.to_string())?;
    let mut count = 0u64;
    let mut copies = 0u64;
    let mut links = 0u64;
    let mut bytes = 0u128;
    let mut lines = String::new();
    let mut partial = false;
    while let Some(group) = rows.next().map_err(|e| e.to_string())? {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        let hash: [u8; 32] = group.get(0).map_err(|e| e.to_string())?;
        let size: u64 = group.get::<_, i64>(1).map_err(|e| e.to_string())? as u64;
        let independent: u64 = group.get::<_, i64>(2).map_err(|e| e.to_string())? as u64;
        let aliases: u64 = group.get::<_, i64>(3).map_err(|e| e.to_string())? as u64;
        links += aliases;
        if independent < 2 {
            continue;
        }
        count += 1;
        copies += independent - 1;
        bytes += u128::from(size) * u128::from(independent - 1);
        if partial {
            continue;
        }
        let mut members = paths.query([hash]).map_err(|e| e.to_string())?;
        while let Some(member) = members.next().map_err(|e| e.to_string())? {
            let path: Vec<u8> = member.get(0).map_err(|e| e.to_string())?;
            let alias: bool = member.get(1).map_err(|e| e.to_string())?;
            let name = std::ffi::OsStr::from_bytes(&path);
            let line = format!(
                "\n{} {count} ({})\t{name:?}",
                message(if alias { Key::DupeLink } else { Key::DupeGroup }),
                exact(size)
            );
            if lines.len() + line.len() > 20 * 1024 {
                partial = true;
                break;
            }
            lines.push_str(&line);
        }
    }
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    let mut output = String::new();
    for (key, n) in [
        (Key::DupeGroups, count),
        (Key::DupeCopies, copies),
        (Key::ScanHardlinks, links),
    ] {
        row(&mut output, message(key), &n.to_string());
    }
    row(
        &mut output,
        message(Key::DupeBytes),
        &u64::try_from(bytes).map_or_else(|_| format!("{bytes} B"), exact),
    );
    row(
        &mut output,
        message(Key::ScanCoverage),
        message(Key::DupeNote),
    );
    if partial {
        row(
            &mut output,
            message(Key::ScanCaution),
            message(Key::ListPartial),
        );
    }
    // The full archive stream includes timestamps that the JSON tree may omit.
    let mut years = std::collections::BTreeMap::<String, u128>::new();
    let mut dates=db.prepare("SELECT strftime('%Y',mtime,'unixepoch'),sa FROM files WHERE mtime IS NOT NULL AND sa IS NOT NULL").map_err(|e|e.to_string())?;
    let mut data = dates.query([]).map_err(|e| e.to_string())?;
    while let Some(item) = data.next().map_err(|e| e.to_string())? {
        super::compare::check(stop)?;
        if let Some(year) = item
            .get::<_, Option<String>>(0)
            .map_err(|e| e.to_string())?
        {
            *years.entry(year).or_default() +=
                u128::from(item.get::<_, i64>(1).map_err(|e| e.to_string())? as u64);
        }
    }
    if !years.is_empty() {
        row(
            &mut output,
            message(Key::UsageYear),
            message(Key::SpaceLogical),
        );
        if years.len() > 32 {
            partial = true;
            row(
                &mut output,
                message(Key::ScanCaution),
                message(Key::ListPartial),
            );
        }
        for (year, size) in years.iter().rev().take(32) {
            row(&mut output, year, &format!("{size} B"));
        }
    }
    output.push_str(&lines);
    Ok(Report {
        publication: None,
        details: Some(ReportView::Duplicates),
        partial,
        output,
    })
}

#[test]
fn cancellation_without_digest_groups_is_not_a_successful_empty_report() {
    let files = Files::new().unwrap();
    assert_eq!(
        report(&files, &AtomicBool::new(true)).unwrap_err(),
        message(Key::Cancelled)
    );
}

#[test]
fn shared_inodes_are_not_independent_duplicates() {
    let files = Files::new().unwrap();
    files
        .db
        .execute_batch(
            "INSERT INTO files(path,a,sa,hard) VALUES
        (x'61',zeroblob(32),5,0),(x'62',zeroblob(32),5,1)",
        )
        .unwrap();
    let stop = AtomicBool::new(false);
    let first = report(&files, &stop).unwrap();
    assert!(first.output.contains("Additional independent files\t0"));
    assert!(first.output.contains("Additional hard links\t1"));
    let files = Files::new().unwrap();
    files
        .db
        .execute_batch(
            "INSERT INTO files(path,a,sa,hard) VALUES
        (x'61',zeroblob(32),5,0),(x'62',zeroblob(32),5,1),(x'63',zeroblob(32),5,0)",
        )
        .unwrap();
    let second = report(&files, &stop).unwrap();
    assert!(second.output.contains("Additional independent files\t1"));
    assert!(second.output.contains("Repeated logical data\t5 B"));
}

#[test]
fn year_limit_marks_only_truncated_reports_as_partial() {
    let files = Files::new().unwrap();
    let stop = AtomicBool::new(false);
    for year in 1990..=2022 {
        files
            .db
            .execute(
                "INSERT INTO files(path,a,sa,mtime) VALUES(?1,?2,1,unixepoch(?1 || '-01-01'))",
                rusqlite::params![year.to_string(), [year as u8; 32]],
            )
            .unwrap();
        if year >= 2021 {
            let r = report(&files, &stop).unwrap();
            assert_eq!(r.partial, year == 2022);
            assert_eq!(r.output.contains("1990\t1 B"), year == 2021);
            assert!(r.output.contains(&format!("{year}\t1 B")));
        }
    }
}

#[test]
fn utc_year_totals_include_link_paths_and_skip_unknown_dates() {
    let files = Files::new().unwrap();
    files
        .db
        .execute_batch(
            "INSERT INTO files(path,a,sa,hard,mtime) VALUES
        (x'61',zeroblob(32),5,0,0),(x'62',zeroblob(32),5,1,1),(x'63',zeroblob(32),7,0,NULL)",
        )
        .unwrap();
    let r = report(&files, &AtomicBool::new(false)).unwrap();
    assert!(r.output.contains("1970\t10 B"));
}
