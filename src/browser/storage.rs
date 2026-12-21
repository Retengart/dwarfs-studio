//! Keep small listings in RAM. Large listings share an unnamed SQLite file
//! between the viewport and worker threads until the last snapshot is dropped.
use super::{Entry, Key, message};
use crate::operations::temporary_index;
use rusqlite::{Connection, params};
use std::sync::Mutex;

const PAGE_ROWS: usize = 256;
const PAGE_PATH_BYTES: usize = 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct Rows {
    pub memory: Vec<Entry>,
    disk: Option<Mutex<Connection>>,
    pub outline: Vec<Outline>,
}

// Expansion and selection must not fetch every path on the UI thread.
#[derive(Debug, Default)]
pub(super) struct Outline {
    pub depth: u8,
    pub directory: bool,
    pub regular: bool,
    pub selectable: bool,
    has_size: bool,
    bytes: u64,
    pub files: u32,
    pub cost: u32,
}

impl Outline {
    pub fn size(&self) -> Option<u64> {
        self.has_size.then_some(self.bytes)
    }

    fn decode(&self, r: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
        Ok(Entry {
            path: r.get::<_, String>(0)?.into_boxed_str(),
            inode: r.get::<_, Option<i64>>(1)?.map(i64::cast_unsigned),
            modestring: r.get::<_, Option<String>>(2)?.map(String::into_boxed_str),
            extra: r.get::<_, Option<[u8; 32]>>(3)?.map(Box::new),
            depth: self.depth,
            directory: self.directory,
            regular: self.regular,
            selectable: self.selectable,
            size: if self.directory { None } else { self.size() },
        })
    }
}

// A hole in the temporary index must never shift paths onto later outline rows.
fn next_row<'a>(
    rows: &'a mut rusqlite::Rows<'_>,
    i: usize,
) -> Result<&'a rusqlite::Row<'a>, String> {
    let row = rows
        .next()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| message(Key::TreeReadFailed).to_owned())?;
    if row.get::<_, usize>("id").map_err(|e| e.to_string())? != i {
        return Err(message(Key::TreeReadFailed).to_owned());
    }
    Ok(row)
}

fn store(db: &Connection, i: usize, entry: &Entry) -> rusqlite::Result<()> {
    db.prepare_cached("INSERT OR REPLACE INTO tree VALUES (?1,?2,?3,?4,?5)")?
        .execute(params![
            i,
            entry.path.as_ref(),
            // Inodes are opaque identifiers. Preserve all 64 bits in a signed INTEGER.
            entry.inode.map(u64::cast_signed),
            entry.modestring.as_deref(),
            entry.extra.as_deref()
        ])?;
    Ok(())
}

impl Rows {
    pub fn subtree_end(&self, i: usize) -> usize {
        let row = &self.outline[i];
        let mut end = i + 1;
        if row.directory {
            while end < self.outline.len() && self.outline[end].depth > row.depth {
                end += 1;
            }
        }
        end
    }

    pub fn spill(&mut self, stop: &std::sync::atomic::AtomicBool) -> Result<(), String> {
        if self.disk.is_some() {
            return Ok(());
        }
        let db = temporary_index()?;
        db.execute_batch("BEGIN; CREATE TABLE tree(id INTEGER PRIMARY KEY, path TEXT, inode INTEGER, mode TEXT, extra BLOB);")
            .map_err(|e| e.to_string())?;
        for (i, entry) in self.memory.drain(..).enumerate() {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(super::message(super::Key::Cancelled).to_owned());
            }
            store(&db, i, &entry).map_err(|e| e.to_string())?;
        }
        self.memory = Vec::new();
        self.disk = Some(Mutex::new(db));
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), String> {
        // Collapse subtrees in reverse preorder, once, before publication.
        let mut totals = [(0u32, Some(0u64)); 257];
        for row in self.outline.iter_mut().rev() {
            let d = usize::from(row.depth);
            if row.directory {
                let (files, bytes) = std::mem::replace(&mut totals[d + 1], (0, Some(0)));
                row.files = files;
                row.has_size = bytes.is_some();
                row.bytes = bytes.unwrap_or_default();
            }
            if row.directory || row.regular {
                totals[d].0 = totals[d].0.saturating_add(row.files);
                totals[d].1 = totals[d].1.and_then(|n| n.checked_add(row.size()?));
            }
        }
        if let Some(db) = &mut self.disk {
            db.get_mut()
                .map_err(|e| e.to_string())?
                .execute_batch("COMMIT; PRAGMA query_only=ON;")
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn put(&mut self, i: usize, entry: Entry) -> Result<(), String> {
        let info = Outline {
            depth: entry.depth,
            regular: entry.regular,
            selectable: entry.selectable,
            directory: entry.directory,
            has_size: entry.size.is_some(),
            bytes: entry.size.unwrap_or_default(),
            files: u32::from(entry.regular),
            cost: (entry.path.len().saturating_mul(2) + 32)
                .try_into()
                .unwrap_or(u32::MAX),
        };
        if i == self.outline.len() {
            self.outline
                .try_reserve(1)
                .map_err(|_| message(Key::TreeLimit).to_owned())?;
            self.outline.push(info);
        } else {
            self.outline[i] = info;
        }
        if let Some(db) = &mut self.disk {
            store(db.get_mut().map_err(|e| e.to_string())?, i, &entry)
                .map_err(|e| e.to_string())?;
        } else if i == self.memory.len() {
            self.memory.push(entry);
        } else {
            self.memory[i] = entry;
        }
        Ok(())
    }

    pub fn get(&self, i: usize) -> Result<Entry, String> {
        let Some(db) = &self.disk else {
            return Ok(self.memory[i].clone());
        };
        let row = &self.outline[i];
        let guard = db.lock().map_err(|e| e.to_string())?;
        let mut stmt = guard
            .prepare_cached("SELECT path,inode,mode,extra FROM tree WHERE id=?1")
            .map_err(|e| e.to_string())?;
        stmt.query_row([i], |r| row.decode(r))
            .map_err(|e| e.to_string())
    }

    pub fn on_disk(&self) -> bool {
        self.disk.is_some()
    }

    // Range scans avoid a separate lookup and three allocations per search hit.
    // Yield the connection between pages so the viewport remains responsive.
    pub fn visit_paths(&self, mut f: impl FnMut(usize, &str)) -> Result<(), String> {
        let Some(db) = &self.disk else {
            for (i, entry) in self.memory.iter().enumerate() {
                f(i, &entry.path);
            }
            return Ok(());
        };
        let mut i = 0;
        while i < self.outline.len() {
            let guard = db.lock().map_err(|e| e.to_string())?;
            let mut query = guard
                .prepare_cached("SELECT path,id FROM tree WHERE id>=?1 ORDER BY id LIMIT ?2")
                .map_err(|e| e.to_string())?;
            let mut rows = query.query([i, PAGE_ROWS]).map_err(|e| e.to_string())?;
            for _ in 0..PAGE_ROWS.min(self.outline.len() - i) {
                let row = next_row(&mut rows, i)?;
                let path = row
                    .get_ref(0)
                    .map_err(|e| e.to_string())?
                    .as_str()
                    .map_err(|e| e.to_string())?;
                f(i, path);
                i += 1;
            }
        }
        Ok(())
    }

    pub fn visit(
        &self,
        mut f: impl FnMut(usize, &Entry) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(db) = &self.disk else {
            for (i, row) in self.memory.iter().enumerate() {
                f(i, row)?;
            }
            return Ok(());
        };
        let mut page = Vec::with_capacity(PAGE_ROWS);
        let mut start = 0;
        while start < self.outline.len() {
            // Release the connection before callbacks touch another index or the viewport.
            {
                let guard = db.lock().map_err(|e| e.to_string())?;
                let mut stmt = guard.prepare_cached(
                    "SELECT path,inode,mode,extra,id FROM tree WHERE id>=?1 ORDER BY id LIMIT ?2",
                ).map_err(|e| e.to_string())?;
                let mut rows = stmt.query([start, PAGE_ROWS]).map_err(|e| e.to_string())?;
                let mut bytes = 0;
                for (offset, outline) in self.outline[start..].iter().take(PAGE_ROWS).enumerate() {
                    let row = next_row(&mut rows, start + offset)?;
                    let entry = outline.decode(row).map_err(|e| e.to_string())?;
                    bytes += entry.path.len();
                    page.push(entry);
                    if bytes >= PAGE_PATH_BYTES {
                        break;
                    }
                }
            }
            for entry in page.drain(..) {
                f(start, &entry)?;
                start += 1;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk_rows() -> Rows {
        let mut rows = Rows::default();
        for i in 0..513 {
            rows.put(
                i,
                Entry {
                    path: format!("путь-{i}").into(),
                    inode: Some(u64::MAX - i as u64),
                    regular: true,
                    size: Some(i as u64),
                    ..Entry::default()
                },
            )
            .unwrap();
        }
        rows.spill(&false.into()).unwrap();
        rows.finish().unwrap();
        rows
    }

    #[test]
    fn visiting_releases_the_index_for_viewport_reads_and_stops_on_cancellation() {
        let rows = disk_rows();
        let mut seen = 0;
        let result = rows.visit(|i, row| {
            assert!(rows.disk.as_ref().unwrap().try_lock().is_ok());
            assert_eq!(i, seen);
            assert_eq!(row.path, rows.get(i).unwrap().path);
            assert_eq!(row.size, Some(i as u64));
            assert_eq!(row.inode, Some(u64::MAX - i as u64));
            seen += 1;
            if i == 256 {
                return Err("cancel".into());
            }
            Ok(())
        });
        assert_eq!(result, Err("cancel".into()));
        assert_eq!(seen, 257);
    }

    #[test]
    fn an_index_gap_never_pairs_a_later_path_with_the_wrong_metadata() {
        let rows = disk_rows();
        rows.disk
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .execute_batch("PRAGMA query_only=OFF; DELETE FROM tree WHERE id=256;")
            .unwrap();
        let mut visited = 0;
        assert!(rows.visit_paths(|_, _| visited += 1).is_err());
        assert_eq!(visited, 256);
        assert!(
            rows.visit(|i, _| {
                assert!(i < 256);
                Ok(())
            })
            .is_err()
        );
        let mut tree = super::super::Browser {
            entries: rows.into(),
            ..Default::default()
        };
        tree.refresh();
        assert!(tree.row(256).is_err());
        assert!(tree.properties(256).is_err());
        assert!(tree.row(513).unwrap().is_none());
        assert!(tree.properties(513).unwrap().is_none());
        assert!(tree.comparison(&tree, "A".into(), "B".into(), false)(&false.into()).is_err());
    }

    #[test]
    fn long_paths_bound_read_ahead_so_cancellation_can_stop_before_the_next_row() {
        let rows = disk_rows();
        let guard = rows.disk.as_ref().unwrap().lock().unwrap();
        guard
            .execute_batch("PRAGMA query_only=OFF; DELETE FROM tree WHERE id=1;")
            .unwrap();
        guard
            .execute(
                "UPDATE tree SET path=?1 WHERE id=0",
                ["x".repeat(PAGE_PATH_BYTES)],
            )
            .unwrap();
        drop(guard);
        assert_eq!(
            rows.visit(|_, _| Err("cancel".into())),
            Err("cancel".into())
        );
    }
}
