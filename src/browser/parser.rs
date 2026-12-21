//! Decode directly into preorder rows. JSON keys may appear in any order,
//! so a directory's name is not necessarily known when its children arrive.
use super::{Browser, Entry, Key, Rows, budget::Budget, message};
use serde::de::{DeserializeSeed, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{fmt, io::Read, sync::Arc};

const INDEX_BUDGET: usize = 128 * 1024 * 1024;

struct Index<'a> {
    stop: &'a AtomicBool,
    rows: Rows,
    failure: Option<String>,
}

impl Index<'_> {
    fn put<E: Error>(&mut self, at: usize, entry: Entry) -> Result<(), E> {
        self.rows.put_with_stop(at, entry, self.stop).map_err(|e| {
            self.failure = Some(e);
            E::custom("index storage")
        })
    }
}

impl Browser {
    #[cfg(test)]
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with_budget(bytes, INDEX_BUDGET)
    }

    pub(crate) fn read_tree(input: impl Read, stop: &AtomicBool) -> Result<Self, String> {
        let pool = Budget::shared();
        Self::build(input, INDEX_BUDGET, pool, stop)
    }

    #[cfg(test)]
    pub(super) fn parse_with_budget(input: impl Read, budget: usize) -> Result<Self, String> {
        Self::build(input, budget, Budget::default(), &AtomicBool::new(false))
    }

    fn build(
        input: impl Read,
        threshold: usize,
        pool: Budget,
        stop: &AtomicBool,
    ) -> Result<Self, String> {
        // Retain room for a second tree, searches and temporary overlap during growth.
        let threshold = threshold.min(pool.remaining() / 2);
        let mut rows = Rows::with_budget(pool);
        rows.spill_at = threshold;
        let mut index = Index {
            stop,
            rows,
            failure: None,
        };
        let mut json = serde_json::Deserializer::from_reader(input);
        use serde::Deserializer;
        let result = json
            .deserialize_map(Listing(&mut index))
            .and_then(|_| json.end());
        if let Some(e) = index.failure {
            return Err(e);
        }
        result.map_err(|_| message(Key::BrowserInvalid).to_owned())?;
        // Component limits do not bound an expanded path. Reserve scratch space
        // for the longest prefix and the path assembled from it, even on disk.
        let mut scratch = super::Reservation::new(index.rows.budget());
        let mut prefix = String::new();
        let mut offsets = vec![0];
        for i in 0..index.rows.outline.len() {
            if stop.load(Ordering::Relaxed) {
                return Err(message(Key::Cancelled).to_owned());
            }
            let info = &index.rows.outline[i];
            let depth = usize::from(info.depth);
            offsets.truncate(depth + 1);
            prefix.truncate(offsets[depth]);
            if depth == 0 && !info.directory() {
                continue;
            }
            let mut row = index.rows.get(i)?;
            let len = prefix
                .len()
                .checked_add(row.path.len())
                .ok_or_else(|| message(Key::TreeLimit).to_owned())?;
            let needed = len.saturating_add(1).saturating_mul(2);
            if needed > scratch.bytes() {
                scratch.grow(needed - scratch.bytes())?;
            }
            if !prefix.is_empty() {
                let mut path = String::new();
                path.try_reserve_exact(len)
                    .map_err(|_| message(Key::TreeLimit).to_owned())?;
                path.push_str(&prefix);
                path.push_str(&row.path);
                row.path = path.into_boxed_str();
            }
            if row.directory {
                prefix.clear();
                prefix
                    .try_reserve_exact(len.saturating_add(1))
                    .map_err(|_| message(Key::TreeLimit).to_owned())?;
                prefix.push_str(&row.path);
                prefix.push('/');
                offsets.push(prefix.len());
            }
            if depth > 0 {
                index.rows.put_with_stop(i, row, stop)?;
            }
        }
        drop(prefix);
        drop(scratch);
        index.rows.finish()?;
        let mut tree = Self {
            loaded: true,
            expansion_charge: super::Reservation::new(index.rows.budget()),
            entries: Arc::new(index.rows),
            ..Self::default()
        };
        tree.refresh()?;
        Ok(tree)
    }
}

struct Listing<'a, 's>(&'a mut Index<'s>);

impl<'de> Visitor<'de> for Listing<'_, '_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("DwarFS listing")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut found = false;
        while let Some(key) = map.next_key::<String>()? {
            if key == "root" {
                if found {
                    return Err(Error::duplicate_field("root"));
                }
                found = true;
                map.next_value_seed(Node {
                    index: self.0,
                    depth: 0,
                })?;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        found
            .then_some(())
            .ok_or_else(|| Error::missing_field("root"))
    }
}

struct Node<'a, 's> {
    index: &'a mut Index<'s>,
    depth: usize,
}

impl<'de> DeserializeSeed<'de> for Node<'_, '_> {
    type Value = bool;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<bool, D::Error> {
        d.deserialize_map(self)
    }
}

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(field_identifier, rename_all = "lowercase")]
enum Field {
    Name,
    Type,
    Size,
    Inode,
    Modestring,
    Inodes,
    Uid,
    Gid,
    Mtime,
    Target,
    #[serde(other)]
    Other,
}

impl<'de> Visitor<'de> for Node<'_, '_> {
    type Value = bool;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("DwarFS inode")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<bool, M::Error> {
        let index = self.index;
        let start = index.rows.outline.len();
        let mut seen = 0u16;
        let mut name = String::new();
        let mut kind = None;
        let mut size = None;
        let mut inode = None;
        let mut mode = None;
        let mut uid: Option<u64> = None;
        let mut gid: Option<u64> = None;
        let mut mtime: Option<serde_json::Number> = None;
        let mut target: Option<String> = None;
        let mut children = None;
        while let Some(field) = map.next_key::<Field>()? {
            if matches!(field, Field::Other) {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            let bit = 1 << field as u8;
            if seen & bit != 0 {
                return Err(Error::custom("duplicate inode field"));
            }
            seen |= bit;
            match field {
                Field::Uid => uid = map.next_value()?,
                Field::Gid => gid = map.next_value()?,
                Field::Mtime => mtime = map.next_value()?,
                Field::Target => target = map.next_value()?,
                Field::Name => name = map.next_value()?,
                Field::Type => kind = Some(map.next_value::<String>()?),
                Field::Size => size = map.next_value()?,
                Field::Inode => inode = map.next_value()?,
                Field::Modestring => mode = map.next_value::<Option<String>>()?,
                Field::Inodes => {
                    if self.depth > 0 {
                        index.put(start, Entry::default())?;
                    }
                    children = Some(map.next_value_seed(Children(Node {
                        index,
                        depth: self.depth + 1,
                    }))?);
                }
                Field::Other => unreachable!(),
            }
        }
        let kind = kind.ok_or_else(|| Error::missing_field("type"))?;
        let directory = kind == "directory";
        if directory != children.is_some() || (self.depth == 0 && !directory) {
            return Err(Error::custom("invalid directory"));
        }
        if self.depth == 0 {
            return Ok(false);
        }
        if matches!(name.as_str(), "" | "." | "..") || name.contains(['/', '\0', '\u{fffd}']) {
            return Err(Error::custom("invalid path component"));
        }
        let modestring = mode.filter(|m| m.len() <= 16 && m.bytes().all(|c| c.is_ascii_graphic()));
        // Pattern extraction skips empty directories.
        let selectable = children.unwrap_or(matches!(kind.as_str(), "file" | "link"));
        let extra = if uid.is_some() || gid.is_some() || mtime.is_some() || target.is_some() {
            use sha2::{Digest, Sha256};
            Some(Box::new(
                Sha256::digest(
                    serde_json::to_vec(&(uid, gid, mtime, target)).map_err(Error::custom)?,
                )
                .into(),
            ))
        } else {
            None
        };
        let entry = Entry {
            extra,
            path: name.into_boxed_str(),
            depth: u8::try_from(self.depth - 1).map_err(Error::custom)?,
            directory,
            selectable,
            regular: kind == "file",
            inode,
            // A directory's displayed size is derived from its children in Rows::finish.
            size: if directory { None } else { size },
            modestring: modestring.map(String::into_boxed_str),
        };
        index.put(start, entry)?;
        Ok(selectable)
    }
}

struct Children<'a, 's>(Node<'a, 's>);

impl<'de> DeserializeSeed<'de> for Children<'_, '_> {
    type Value = bool;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<bool, D::Error> {
        d.deserialize_seq(self)
    }
}
impl<'de> Visitor<'de> for Children<'_, '_> {
    type Value = bool;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("inode array")
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<bool, S::Error> {
        let mut any = false;
        while let Some(selectable) = seq.next_element_seed(Node {
            index: self.0.index,
            depth: self.0.depth,
        })? {
            any |= selectable;
        }
        Ok(any)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::Action;

    fn load(pool: &Budget, data: &[u8]) -> Result<Browser, String> {
        Browser::build(data, INDEX_BUDGET, pool.clone(), &false.into())
    }

    #[test]
    fn other_tabs_trigger_earlier_spill_and_a_worker_holds_its_snapshot_until_drop() {
        let pool = Budget::new(14 * 1024 * 1024);
        let limit = pool.remaining();
        let name = "x".repeat(1200);
        let files = (0..4096)
            .map(|i| format!(r#"{{"type":"file","name":"{name}{i}"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let input = format!(r#"{{"root":{{"type":"directory","inodes":[{files}]}}}}"#);
        let first = load(&pool, input.as_bytes()).unwrap();
        assert!(!first.disk_backed());
        let after_first = pool.remaining();
        let second = load(&pool, input.as_bytes()).unwrap();
        assert!(second.disk_backed());
        assert_eq!(second.visible_count(), 4096);
        let job = second.search_job("x".into());
        drop(second);
        assert!(pool.remaining() < after_first);
        drop(job);
        assert_eq!(pool.remaining(), after_first);
        drop(first);
        assert_eq!(pool.remaining(), limit);
    }

    #[test]
    fn failed_views_keep_the_last_filter_and_never_broaden_extraction() {
        let pool = Budget::new(1024 * 1024);
        let data = br#"{"root":{"type":"directory","inodes":[
          {"type":"directory","name":"folder","inodes":[
            {"type":"file","name":"z","size":1},{"type":"file","name":"a","size":2}
          ]}
        ]}}"#;
        let mut tree = load(&pool, data).unwrap();
        tree.update(Action::Select(2));
        tree.update(Action::Search("type:file sort:name".into()));
        assert_eq!(tree.rows(), [2, 1]);
        let pressure = pool.reserve(pool.remaining()).unwrap();
        assert_eq!(tree.patterns().unwrap(), [":folder/a"]);
        tree.update(Action::Search("z".into()));
        assert!(tree.search_failed);
        assert_eq!(tree.rows(), [2, 1]);
        tree.update(Action::Invert);
        assert_eq!(tree.selection_error, Some(Key::TreeLimit));
        assert!(tree.patterns().is_err());
        assert_eq!(tree.selected_count(), 1);
        assert!(tree.row(0).unwrap().unwrap().selected);
        tree.update(Action::Search(String::new()));
        // Clearing the filter returns its memory, so occupy that too.
        let rest = pool.reserve(pool.remaining()).unwrap();
        tree.update(Action::Expand(0));
        assert!(tree.expansion_failed);
        assert!(!tree.row(0).unwrap().unwrap().expanded);
        assert_eq!(tree.visible_count(), 1);
        drop((pressure, rest));
        tree.update(Action::Expand(0));
        assert_eq!(tree.visible_count(), 3);
        assert!(!tree.expansion_failed);
        tree.update(Action::Select(1));
        assert_eq!(tree.patterns().unwrap(), [":folder/z", ":folder/a"]);
    }

    #[test]
    fn refused_load_releases_all_reservations_including_partial_sqlite() {
        let pool = Budget::new(super::super::budget::SQLITE_CACHE + 1024);
        let limit = pool.remaining();
        let files = (0..128)
            .map(|i| format!(r#"{{"type":"file","name":"f{i}"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let input = format!(r#"{{"root":{{"type":"directory","inodes":[{files}]}}}}"#);
        let tree = Browser::build(input.as_bytes(), 0, pool.clone(), &false.into());
        assert_eq!(tree.unwrap_err(), message(Key::TreeLimit));
        assert_eq!(pool.remaining(), limit);
        assert!(load(&pool, br#"{"root":{"type":"directory","inodes":[]}}"#).is_ok());
    }
}
