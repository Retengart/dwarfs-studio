//! Keep small listings in RAM. Large listings share an unnamed SQLite file
//! between the viewport and worker threads until the last snapshot is dropped.
use super::budget::{Budget, Reservation};
use super::{Entry, Key, message};
use crate::operations::temporary_index;
use rusqlite::{Connection, params};
use std::sync::{Mutex, atomic::AtomicBool};

pub(super) const PAGE_ROWS: usize = 256;
const PAGE_PATH_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub(super) struct Rows {
    pub memory: Vec<Entry>,
    pub(super) disk: Option<Mutex<Connection>>,
    pub outline: Vec<Outline>,
    pub(super) search_lock: Mutex<()>,
    pub(super) spill_at: usize,
    structure: Reservation,
    resident: Reservation,
    payload: usize,
}

impl Default for Rows {
    fn default() -> Self {
        Self::with_budget(Budget::default())
    }
}

// Expansion and selection must not fetch every path on the UI thread.
#[derive(Debug, Default)]
pub(super) struct Outline {
    bytes: u64,
    pub files: u32,
    pattern_len: u16,
    pub depth: u8,
    flags: u8,
}

impl Outline {
    const DIRECTORY: u8 = 1;
    const REGULAR: u8 = 2;
    const SELECTABLE: u8 = 4;
    const HAS_SIZE: u8 = 8;

    pub fn directory(&self) -> bool {
        self.flags & Self::DIRECTORY != 0
    }
    pub fn regular(&self) -> bool {
        self.flags & Self::REGULAR != 0
    }
    pub fn selectable(&self) -> bool {
        self.flags & Self::SELECTABLE != 0
    }

    // Lengths above u16::MAX already exceed the 128 KiB per-pattern
    // limit after escaping. The actual path is always stored in full.
    pub fn cost(&self) -> usize {
        usize::from(self.pattern_len) * 2 + 32
    }

    pub fn size(&self) -> Option<u64> {
        (self.flags & Self::HAS_SIZE != 0).then_some(self.bytes)
    }

    fn decode(&self, r: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
        Ok(Entry {
            path: r.get::<_, String>(0)?.into_boxed_str(),
            inode: r.get::<_, Option<i64>>(1)?.map(i64::cast_unsigned),
            modestring: r.get::<_, Option<String>>(2)?.map(String::into_boxed_str),
            extra: r.get::<_, Option<[u8; 32]>>(3)?.map(Box::new),
            depth: self.depth,
            directory: self.directory(),
            regular: self.regular(),
            selectable: self.selectable(),
            size: if self.directory() { None } else { self.size() },
        })
    }
}

// A hole in the temporary index must never shift paths onto later outline rows.
pub(super) fn next_row<'a>(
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
    pub(super) fn with_budget(budget: Budget) -> Self {
        Self {
            memory: Vec::new(),
            disk: None,
            outline: Vec::new(),
            search_lock: Mutex::new(()),
            spill_at: usize::MAX,
            structure: Reservation::new(&budget),
            resident: Reservation::new(&budget),
            payload: 0,
        }
    }

    pub(super) fn budget(&self) -> &Budget {
        self.structure.budget()
    }

    pub fn subtree_end(&self, i: usize) -> usize {
        let row = &self.outline[i];
        let mut end = i + 1;
        if row.directory() {
            while end < self.outline.len() && self.outline[end].depth > row.depth {
                end += 1;
            }
        }
        end
    }

    pub fn spill(&mut self, stop: &AtomicBool) -> Result<(), String> {
        if self.disk.is_some() {
            return Ok(());
        }
        let cache = self.budget().reserve(super::budget::SQLITE_CACHE)?;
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
        self.resident = cache;
        self.payload = 0;
        self.disk = Some(Mutex::new(db));
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), String> {
        // Collapse subtrees in reverse preorder, once, before publication.
        let mut totals = [(0u32, Some(0u64)); 257];
        for row in self.outline.iter_mut().rev() {
            let d = usize::from(row.depth);
            if row.directory() {
                let (files, bytes) = std::mem::replace(&mut totals[d + 1], (0, Some(0)));
                row.files = files;
                if bytes.is_some() {
                    row.flags |= Outline::HAS_SIZE;
                } else {
                    row.flags &= !Outline::HAS_SIZE;
                }
                row.bytes = bytes.unwrap_or_default();
            }
            if row.directory() || row.regular() {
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

    // Prefix expansion and directory placeholders overwrite existing rows.
    // Only charge the additional variable-length data, in small batches.
    fn keep_in_memory(&mut self, i: usize, entry: &Entry) -> bool {
        let payload = |e: &Entry| {
            e.path.len()
                + e.modestring.as_ref().map_or(0, |s| s.len())
                + usize::from(e.extra.is_some()) * 32
        };
        let bytes = self.payload - self.memory.get(i).map_or(0, payload) + payload(entry);
        let capacity = if i == self.memory.capacity() {
            i.saturating_mul(2).max(1)
        } else {
            self.memory.capacity()
        };
        let needed = capacity
            .saturating_mul(size_of::<Entry>())
            .saturating_add(bytes);
        if needed.saturating_add(self.structure.bytes()) > self.spill_at
            || self.resident.ensure(&mut self.memory, capacity).is_err()
        {
            return false;
        }
        let extra = needed.saturating_sub(self.resident.bytes());
        if extra != 0 && self.resident.grow(extra.max(4096)).is_err() {
            return false;
        }
        self.payload = bytes;
        true
    }

    #[cfg(test)]
    pub fn put(&mut self, i: usize, entry: Entry) -> Result<(), String> {
        self.put_with_stop(i, entry, &AtomicBool::new(false))
    }

    pub fn put_with_stop(
        &mut self,
        i: usize,
        entry: Entry,
        stop: &AtomicBool,
    ) -> Result<(), String> {
        u32::try_from(i).map_err(|_| message(Key::TreeLimit).to_owned())?;
        let info = Outline {
            depth: entry.depth,
            flags: (u8::from(entry.directory) * Outline::DIRECTORY)
                | (u8::from(entry.regular) * Outline::REGULAR)
                | (u8::from(entry.selectable) * Outline::SELECTABLE)
                | (u8::from(entry.size.is_some()) * Outline::HAS_SIZE),
            bytes: entry.size.unwrap_or_default(),
            files: u32::from(entry.regular),
            pattern_len: u16::try_from(entry.path.len()).unwrap_or(u16::MAX),
        };
        if i == self.outline.len() {
            if i == self.outline.capacity() {
                let target = i.saturating_mul(2).max(1);
                if self.structure.ensure(&mut self.outline, target).is_err() {
                    self.spill(stop)?;
                    self.structure.ensure(&mut self.outline, target)?;
                }
            }
            self.outline.push(info);
        } else {
            self.outline[i] = info;
        }
        if self.disk.is_none() && !self.keep_in_memory(i, &entry) {
            self.spill(stop)?;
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

    // An INTEGER PRIMARY KEY can cover this interval only if every ID is
    // present. Check bounded ranges so the viewport can use the connection.
    pub(super) fn check_outline_range(&self, start: usize, len: usize) -> Result<(), String> {
        let Some(db) = &self.disk else { return Ok(()) };
        let guard = db.lock().map_err(|e| e.to_string())?;
        let mut stmt = guard
            .prepare_cached("SELECT count(*) FROM tree WHERE id >= ?1 AND id < ?2")
            .map_err(|e| e.to_string())?;
        let count = stmt
            .query_row([start, start + len], |row| row.get::<_, usize>(0))
            .map_err(|e| e.to_string())?;
        if count != len {
            return Err(message(Key::TreeReadFailed).to_owned());
        }
        Ok(())
    }

    // Keep path matching and writes to the sort index outside the viewport lock.
    // A false callback stops the scan without turning a short circuit into a read error.
    pub fn visit_paths_while(
        &self,
        mut f: impl FnMut(usize, &str) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let Some(db) = &self.disk else {
            for (i, entry) in self.memory.iter().enumerate() {
                if !f(i, &entry.path)? {
                    return Ok(false);
                }
            }
            return Ok(true);
        };
        let mut reserved = self.budget().reserve(0)?;
        let mut page = Vec::new();
        let mut ends = [0; PAGE_ROWS];
        let mut i = 0;
        while i < self.outline.len() {
            page.clear();
            let mut count = 0;
            {
                let guard = db.lock().map_err(|e| e.to_string())?;
                let mut query = guard
                    .prepare_cached("SELECT path,id FROM tree WHERE id>=?1 ORDER BY id LIMIT ?2")
                    .map_err(|e| e.to_string())?;
                let mut rows = query.query([i, PAGE_ROWS]).map_err(|e| e.to_string())?;
                let limit = PAGE_ROWS.min(self.outline.len() - i);
                for end in &mut ends[..limit] {
                    let row = rows
                        .next()
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| message(Key::TreeReadFailed).to_owned())?;
                    let rusqlite::types::ValueRef::Text(path) =
                        row.get_ref(0).map_err(|e| e.to_string())?
                    else {
                        return Err(message(Key::TreeReadFailed).to_owned());
                    };
                    let needed = page.len() + path.len();
                    // The ordered INTEGER PRIMARY KEY starts at or above i.
                    // Any gap moves the final ID forward, so checking the end
                    // validates the whole page before any callback sees it.
                    let last = count + 1 == limit || needed >= PAGE_PATH_BYTES;
                    if last && row.get::<_, usize>(1).map_err(|e| e.to_string())? != i + count {
                        return Err(message(Key::TreeReadFailed).to_owned());
                    }
                    // A single path longer than a page must still make progress.
                    if count > 0 && needed > PAGE_PATH_BYTES {
                        break;
                    }
                    if needed > page.capacity() {
                        let target = needed.max((page.capacity() * 2).clamp(4096, PAGE_PATH_BYTES));
                        reserved.ensure(&mut page, target)?;
                    }
                    page.extend_from_slice(path);
                    *end = page.len();
                    count += 1;
                    if last {
                        break;
                    }
                }
            }
            let mut start = 0;
            for &end in &ends[..count] {
                let path = std::str::from_utf8(&page[start..end])
                    .map_err(|_| message(Key::TreeReadFailed).to_owned())?;
                if !f(i, path)? {
                    return Ok(false);
                }
                start = end;
                i += 1;
            }
        }
        Ok(true)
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
        let mut charge = self
            .budget()
            .reserve(PAGE_ROWS * (size_of::<Entry>() + 16 + 32))?;
        let mut page = Vec::with_capacity(PAGE_ROWS);
        let mut path_allowance = 0;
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
                    let len = row
                        .get_ref(0)
                        .map_err(|e| e.to_string())?
                        .as_str()
                        .map_err(|e| e.to_string())?
                        .len();
                    if bytes != 0 && bytes + len > PAGE_PATH_BYTES {
                        break;
                    }
                    if bytes + len > path_allowance {
                        let target = (path_allowance * 2)
                            .clamp(4096, PAGE_PATH_BYTES)
                            .max(bytes + len);
                        charge.grow(target - path_allowance)?;
                        path_allowance = target;
                    }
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
    fn path_search_releases_the_viewport_lock_and_stops_before_publishing_a_partial_scan() {
        let rows = disk_rows();
        let mut seen = 0;
        let result = rows.visit_paths_while(|i, path| {
            assert!(rows.disk.as_ref().unwrap().try_lock().is_ok());
            assert_eq!(i, seen);
            assert_eq!(path, format!("путь-{i}"));
            seen += 1;
            if i == 256 {
                return Err("cancel".into());
            }
            Ok(true)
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
        assert!(
            rows.visit_paths_while(|_, _| {
                visited += 1;
                Ok(true)
            })
            .is_err()
        );
        assert_eq!(visited, 256);
        assert!(rows.search("type:file sort:size", &false.into()).is_err());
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
        tree.refresh().unwrap();
        assert!(tree.row(256).is_err());
        assert!(tree.properties(256).is_err());
        assert!(tree.row(513).unwrap().is_none());
        assert!(tree.properties(513).unwrap().is_none());
        assert!(tree.comparison(&tree, "A".into(), "B".into(), false)(&false.into()).is_err());
    }

    #[test]
    fn a_gap_inside_a_byte_limited_search_page_never_publishes_shifted_rows() {
        let rows = disk_rows();
        let db = rows.disk.as_ref().unwrap().lock().unwrap();
        db.execute_batch("PRAGMA query_only=OFF; DELETE FROM tree WHERE id=2;")
            .unwrap();
        db.execute(
            "UPDATE tree SET path=?1 WHERE id=5",
            ["x".repeat(PAGE_PATH_BYTES)],
        )
        .unwrap();
        drop(db);
        let mut visited = 0;
        let result = rows.visit_paths_while(|_, _| {
            visited += 1;
            Ok(true)
        });
        assert!(result.is_err());
        assert_eq!(visited, 0);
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
        assert_eq!(
            rows.visit_paths_while(|_, _| Err("cancel".into())),
            Err("cancel".into())
        );
    }
}
