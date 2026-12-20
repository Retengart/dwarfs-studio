//! Keep small listings in RAM. Large listings share an unnamed SQLite file
//! between the viewport and worker threads until the last snapshot is dropped.
use super::Entry;
use crate::operations::temporary_index;
use rusqlite::{Connection, params};
use std::sync::Mutex;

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
}

fn store(db: &Connection, i: usize, entry: &Entry) -> rusqlite::Result<()> {
    db.prepare_cached("INSERT OR REPLACE INTO tree VALUES (?1,?2,?3,?4,?5)")?
        .execute(params![
            i as i64,
            entry.path.as_ref(),
            entry.inode.map(|n| n as i64),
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
        stmt.query_row([i as i64], |r| {
            Ok(Entry {
                path: r.get::<_, String>(0)?.into_boxed_str(),
                inode: r.get::<_, Option<i64>>(1)?.map(|n| n as u64),
                modestring: r.get::<_, Option<String>>(2)?.map(String::into_boxed_str),
                extra: r.get::<_, Option<[u8; 32]>>(3)?.map(Box::new),
                depth: row.depth,
                directory: row.directory,
                regular: row.regular,
                selectable: row.selectable,
                size: if row.directory { None } else { row.size() },
            })
        })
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
                .prepare_cached("SELECT path FROM tree WHERE id>=?1 ORDER BY id LIMIT 256")
                .map_err(|e| e.to_string())?;
            let mut rows = query.query([i as i64]).map_err(|e| e.to_string())?;
            for _ in 0..256.min(self.outline.len() - i) {
                let row = rows
                    .next()
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| super::message(super::Key::BrowserInvalid).to_owned())?;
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
        if self.disk.is_none() {
            for (i, row) in self.memory.iter().enumerate() {
                f(i, row)?;
            }
        } else {
            for i in 0..self.outline.len() {
                f(i, &self.get(i)?)?;
            }
        }
        Ok(())
    }
}
