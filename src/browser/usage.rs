use super::*;
use crate::operations::{Report, ReportView};
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn usage_counts_paths_once_and_ignores_search_and_links() {
    let mut b=Browser::parse(br#"{"root":{"type":"directory","inodes":[{"name":"a","type":"directory","inodes":[{"name":"x.JPG","type":"file","size":10},{"name":"y.jpg","type":"file","size":5}]},{"name":"shortcut","type":"link","size":200},{"name":"other","type":"file","size":5}]}}"#).unwrap();
    b.update(Action::Search("empty".into()));
    let report = b.usage()(&AtomicBool::new(false)).unwrap();
    assert!(report.output.contains("75%\t\"a\""));
    assert!(report.output.contains("75%\t\"jpg\""));
    assert!(report.output.contains("50%\t\"a/x.JPG\""));
    assert!(b.usage()(&AtomicBool::new(true)).is_err());
}

// Keep category cardinality off the heap even for images with millions of extensions.
impl Browser {
    pub(crate) fn usage(
        &self,
    ) -> impl FnOnce(&AtomicBool) -> Result<Report, String> + Send + use<> {
        let entries = self.entries.clone();
        move |stop| {
            let cache = entries.budget().index_cache()?;
            let db = crate::operations::temporary_index()?;
            let err = |e: rusqlite::Error| e.to_string();
            db.pragma_update(None, "cache_size", -((cache.bytes() / 1024) as i64))
                .map_err(err)?;
            db.execute_batch(
                "BEGIN; CREATE TABLE usage(kind INTEGER, name TEXT, bytes INTEGER,
                  PRIMARY KEY(kind,name)) WITHOUT ROWID;",
            )
            .map_err(err)?;
            let mut add = db
                .prepare(
                    "INSERT INTO usage VALUES(?1,?2,?3)
                 ON CONFLICT(kind,name) DO UPDATE SET bytes=bytes+excluded.bytes",
                )
                .map_err(err)?;
            // Keep just the largest paths. The original tree may already fill its disk budget.
            let mut largest = BTreeSet::<(std::cmp::Reverse<u64>, String)>::new();
            let mut total = 0u128;
            let mut missing = false;
            let check = || {
                if stop.load(Ordering::Relaxed) {
                    Err(message(Key::Cancelled).to_owned())
                } else {
                    Ok(())
                }
            };
            check()?;
            // Preorder keeps each top-level folder together and often repeats extensions.
            // Batch adjacent equal keys while keeping memory independent of cardinality.
            let mut pending: [Option<(String, u64)>; 2] = [None, None];
            entries.visit_paths_while(|i, path| {
                check()?;
                let e = &entries.outline[i];
                if !e.regular() {
                    return Ok(true);
                }
                let Some(size) = e.size() else {
                    missing = true;
                    return Ok(true);
                };
                total += u128::from(size);
                let ext = std::path::Path::new(path)
                    .extension()
                    .and_then(|v| v.to_str())
                    .unwrap_or_default()
                    .to_lowercase();
                let folder = path.split_once('/').map_or("/", |(first, _)| first);
                if path.len() > 4096 {
                    missing = true;
                } else if largest.len() < 12
                    || largest.last().is_some_and(|(std::cmp::Reverse(n), name)| {
                        size > *n || (size == *n && path < name.as_str())
                    })
                {
                    largest.insert((std::cmp::Reverse(size), path.to_owned()));
                    if largest.len() > 12 {
                        largest.pop_last();
                    }
                }
                for (kind, name) in [folder, ext.as_str()].into_iter().enumerate() {
                    let (key, bytes) = pending[kind].get_or_insert_with(|| (name.to_owned(), 0));
                    if key != name {
                        add.execute(rusqlite::params![kind, key.as_str(), *bytes])
                            .map_err(err)?;
                        key.clear();
                        key.push_str(name);
                        *bytes = 0;
                    }
                    *bytes = bytes
                        .checked_add(size)
                        .ok_or_else(|| message(Key::TreeLimit).to_owned())?;
                }
                Ok(true)
            })?;
            for (kind, group) in pending.into_iter().enumerate() {
                if let Some((name, size)) = group {
                    add.execute(rusqlite::params![kind, name, size])
                        .map_err(err)?;
                }
            }
            for (std::cmp::Reverse(size), path) in largest {
                add.execute(rusqlite::params![2, path, size]).map_err(err)?;
            }
            let mut output = format!("{}\t{total} B", message(Key::SpaceLogical));
            let mut top = db
                .prepare(
                    "SELECT name,bytes FROM usage WHERE kind=? ORDER BY bytes DESC,name LIMIT 12",
                )
                .map_err(err)?;
            for (kind, key) in [
                Key::TreeLargestFolders,
                Key::UsageType,
                Key::TreeLargestFiles,
            ]
            .into_iter()
            .enumerate()
            {
                check()?;
                output.push_str(&format!("\n{}\t", message(key)));
                let mut rows = top.query([kind]).map_err(err)?;
                while let Some(row) = rows.next().map_err(err)? {
                    let name: String = row.get(0).map_err(err)?;
                    let bytes: u64 = row.get(1).map_err(err)?;
                    let percent = u128::from(bytes) * 100 / total.max(1);
                    let quoted = if name.is_empty() {
                        "—".to_owned()
                    } else {
                        serde_json::to_string(&name).map_err(|e| e.to_string())?
                    };
                    if quoted.len() > 4096 || output.len() + quoted.len() > 22000 {
                        missing = true;
                        continue;
                    }
                    let share = if bytes > 0 && percent == 0 {
                        "<1%".into()
                    } else {
                        format!("{percent}%")
                    };
                    output.push_str(&format!("\n{bytes} B  {share}\t{quoted}"));
                }
            }
            if missing {
                output.push_str(&format!(
                    "\n{}\t{}",
                    message(Key::ScanCaution),
                    message(Key::ListPartial)
                ));
            }
            check()?;
            Ok(Report {
                output,
                details: Some(ReportView::Usage),
                publication: None,
                partial: missing,
            })
        }
    }
}

#[test]
fn disk_usage_merges_nonadjacent_folders_and_extensions_and_flushes_the_last_run() {
    let data = br#"{"root":{"type":"directory","inodes":[
        {"type":"file","name":"before.jpg","size":10},
        {"type":"directory","name":"nested","inodes":[
            {"type":"file","name":"x.png","size":20},
            {"type":"file","name":"y.PNG","size":30}]},
        {"type":"file","name":"after.JPG","size":40}
    ]}}"#;
    let tree = Browser::parse_with_budget(&data[..], 0).unwrap();
    assert!(tree.disk_backed());
    let report = tree.usage()(&AtomicBool::new(false)).unwrap();
    assert!(!report.partial);
    for key in ["/", "nested", "jpg", "png"] {
        assert!(report.output.contains(&format!("50 B  50%\t\"{key}\"")));
    }
}

#[test]
fn usage_limits_ranked_paths_without_losing_total_or_late_large_files() {
    let files = (1..=30)
        .map(|i| serde_json::json!({"type":"file","name":format!("item{i}.dat"),"size":i}))
        .collect::<Vec<_>>();
    let data = serde_json::json!({"root":{"type":"directory","inodes":files}});
    let browser = Browser::parse(data.to_string().as_bytes()).unwrap();
    let report = browser.usage()(&AtomicBool::new(false)).unwrap();
    assert!(report.output.contains("465 B"));
    assert_eq!(report.output.matches(".dat\"").count(), 12);
    assert!(report.output.contains("item30.dat"));
    assert!(!report.output.contains("item18.dat"));
    assert!(report.output.contains("100%\t\"/\""));
}
