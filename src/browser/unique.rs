//! Space estimates count hard links once, independently of the visible rows.
use super::{
    Browser, Key, Rows,
    budget::{Budget, SQLITE_CACHE},
    message, selected_entries,
    storage::{PAGE_ROWS, next_row},
};
use crate::operations::temporary_index;
use std::{
    collections::{BTreeSet, HashSet},
    sync::atomic::{AtomicBool, Ordering},
};

// Allow for hash table control bytes, load factor and rounding to a power of two.
const BYTES_PER_INODE: usize = 32;
const INODE_BUDGET: usize = 32 * 1024 * 1024;

impl Browser {
    pub(crate) fn unique_size_job(
        &self,
    ) -> impl FnOnce(&AtomicBool) -> Result<Option<u64>, String> + use<> {
        let entries = self.entries.clone();
        let selected = self.selected.clone();
        move |stop| {
            entries.budget().refresh();
            unique_size(
                &entries,
                &selected.roots,
                selected.totals.paths,
                entries.budget(),
                INODE_BUDGET,
                stop,
            )
        }
    }
}

fn unique_size(
    entries: &Rows,
    selected: &BTreeSet<usize>,
    paths: usize,
    budget: &Budget,
    inode_budget: usize,
    stop: &AtomicBool,
) -> Result<Option<u64>, String> {
    let cancelled = || stop.load(Ordering::Relaxed);
    if cancelled() {
        return Err(message(Key::Cancelled).into());
    }
    if paths == 0 {
        return Ok(Some(0));
    }
    let sum = |is_new: &mut dyn FnMut(u64) -> Result<bool, String>| {
        let mut bytes = Some(0u64);
        let files = selected_entries(&entries.outline, selected, cancelled)
            .filter(|&i| entries.outline[i].regular());
        visit_inodes(entries, files, |i, inode| {
            if let Some(key) = inode
                && !is_new(key)?
            {
                return Ok(());
            }
            bytes = bytes.and_then(|total| total.checked_add(entries.outline[i].size()?));
            Ok(())
        })?;
        if cancelled() {
            return Err(message(Key::Cancelled).into());
        }
        Ok(bytes)
    };

    // The path count bounds the number of distinct IDs in this snapshot.
    // Choose the backing store once, before reading any selected rows.
    let charge = paths.max(4).saturating_mul(BYTES_PER_INODE);
    if charge <= inode_budget
        && let Ok(_reservation) = budget.reserve(charge)
    {
        let mut seen = HashSet::new();
        if seen.try_reserve(paths).is_ok() {
            return sum(&mut |id| Ok(seen.insert(id)));
        }
    }
    let _cache = budget.reserve(SQLITE_CACHE)?;
    let db = temporary_index()?;
    db.execute_batch("BEGIN; CREATE TABLE seen(inode INTEGER PRIMARY KEY);")
        .map_err(|e| e.to_string())?;
    let mut insert = db
        .prepare("INSERT INTO seen VALUES (?1) ON CONFLICT DO NOTHING")
        .map_err(|e| e.to_string())?;
    sum(&mut |id| {
        insert
            .execute([id.cast_signed()])
            .map(|n| n == 1)
            .map_err(|e| e.to_string())
    })
}

// Batch nearby marks, but seek directly to each sparse range. Only the inode
// column is needed from SQLite. The caller can write its own index after unlock.
fn visit_inodes(
    entries: &Rows,
    files: impl Iterator<Item = usize>,
    mut visit: impl FnMut(usize, Option<u64>) -> Result<(), String>,
) -> Result<(), String> {
    let Some(db) = &entries.disk else {
        for i in files {
            visit(i, entries.memory[i].inode)?;
        }
        return Ok(());
    };
    let mut files = files.peekable();
    let mut indices = [0; PAGE_ROWS];
    let mut inodes = [None; PAGE_ROWS];
    while let Some(first) = files.next() {
        indices[0] = first;
        let mut count = 1;
        while let Some(i) = files.next_if(|&i| i - first < PAGE_ROWS) {
            indices[count] = i;
            count += 1;
        }
        let last = indices[count - 1];
        {
            let guard = db.lock().map_err(|e| e.to_string())?;
            let mut query = guard
                .prepare_cached("SELECT id,inode FROM tree WHERE id BETWEEN ?1 AND ?2 ORDER BY id")
                .map_err(|e| e.to_string())?;
            let mut rows = query.query([first, last]).map_err(|e| e.to_string())?;
            for i in first..=last {
                let row = next_row(&mut rows, i)?;
                inodes[i - first] = row
                    .get::<_, Option<i64>>(1)
                    .map_err(|e| e.to_string())?
                    .map(i64::cast_unsigned);
            }
        }
        for &i in &indices[..count] {
            visit(i, inodes[i - first])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::Action;
    use serde_json::json;

    fn tree(threshold: usize) -> Browser {
        let mut files: Vec<_> = (0..PAGE_ROWS)
            .map(|i| json!({"type":"file","name":i.to_string(),"size":1,"inode":i}))
            .collect();
        files.extend([
            json!({"type":"file","name":"zero-alias","size":1,"inode":0}),
            json!({"type":"link","name":"link","target":"0","size":99}),
            json!({"type":"file","name":"a","size":3}),
            json!({"type":"file","name":"b","size":3}),
            json!({"type":"file","name":"max","size":4,"inode":u64::MAX}),
            json!({"type":"file","name":"max-alias","size":4,"inode":u64::MAX}),
        ]);
        let data = json!({"root":{"type":"directory","inodes":[
            {"type":"directory","name":"folder","inodes":files}
        ]}});
        Browser::parse_with_budget(data.to_string().as_bytes(), threshold).unwrap()
    }

    #[test]
    fn hard_links_cross_pages_but_missing_inodes_are_always_separate() {
        for threshold in [0, usize::MAX] {
            let mut browser = tree(threshold);
            browser.update(Action::Select(0));
            let expected = Some(PAGE_ROWS as u64 + 10);
            let stop = AtomicBool::new(false);
            for bytes in [0, INODE_BUDGET] {
                let budget = Budget::new(SQLITE_CACHE);
                let result = unique_size(
                    &browser.entries,
                    &browser.selected.roots,
                    browser.selection_totals().paths,
                    &budget,
                    bytes,
                    &stop,
                );
                assert_eq!(result, Ok(expected));
                assert_eq!(budget.remaining(), SQLITE_CACHE);
            }
            let job = browser.unique_size_job();
            browser.update(Action::Clear);
            assert_eq!(job(&stop), Ok(expected));
        }
    }

    #[test]
    fn sparse_selections_seek_over_gaps_but_never_substitute_a_missing_inode_row() {
        let browser = tree(0);
        let rows = &browser.entries;
        let disk = rows.disk.as_ref().unwrap();
        disk.lock()
            .unwrap()
            .execute_batch("PRAGMA query_only=OFF; DELETE FROM tree WHERE id=2;")
            .unwrap();
        let mut seen = Vec::new();
        visit_inodes(rows, [1, PAGE_ROWS + 1].into_iter(), |i, inode| {
            assert!(disk.try_lock().is_ok());
            seen.push((i, inode));
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, [(1, Some(0)), (PAGE_ROWS + 1, Some(0))]);
        assert!(visit_inodes(rows, [2, 3].into_iter(), |_, _| Ok(())).is_err());
    }

    #[test]
    fn disk_distinct_never_turns_unknown_sizes_or_overflow_into_free_space() {
        for size in [None, Some(u64::MAX)] {
            let data = json!({"root":{"type":"directory","inodes":[
                {"type":"file","name":"a","inode":0,"size":size},
                {"type":"file","name":"b","inode":1,"size":1}
            ]}});
            let mut browser = Browser::parse_with_budget(data.to_string().as_bytes(), 0).unwrap();
            browser.update(Action::All);
            assert_eq!(
                unique_size(
                    &browser.entries,
                    &browser.selected.roots,
                    2,
                    &Budget::new(SQLITE_CACHE),
                    0,
                    &false.into()
                ),
                Ok(None)
            );
        }
    }
}
