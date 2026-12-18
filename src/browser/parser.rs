//! Decode directly into preorder rows. JSON keys may appear in any order,
//! so a directory's name is not necessarily known when its children arrive.
use super::{Browser, Entry, Key, Rows, message};
use serde::de::{DeserializeSeed, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{fmt, io::Read, sync::Arc};

const INDEX_BUDGET: usize = 128 * 1024 * 1024;

struct Index<'a> {
    stop: &'a AtomicBool,
    rows: Rows,
    remaining: usize,
    failure: Option<String>,
}

impl Index<'_> {
    fn charge<E: Error>(&mut self, bytes: usize) -> Result<(), E> {
        if let Some(left) = self.remaining.checked_sub(bytes) {
            self.remaining = left;
        } else if let Err(e) = self.rows.spill(self.stop) {
            self.failure = Some(e);
            return Err(E::custom("index storage"));
        }
        Ok(())
    }
    fn put<E: Error>(&mut self, at: usize, entry: Entry) -> Result<(), E> {
        self.rows.put(at, entry).map_err(|e| {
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
        Self::build(input, INDEX_BUDGET, stop)
    }

    #[cfg(test)]
    pub(super) fn parse_with_budget(input: impl Read, budget: usize) -> Result<Self, String> {
        Self::build(input, budget, &AtomicBool::new(false))
    }

    fn build(input: impl Read, budget: usize, stop: &AtomicBool) -> Result<Self, String> {
        let mut index = Index {
            stop,
            rows: Rows::default(),
            remaining: budget,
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
            if depth == 0 && !info.directory {
                continue;
            }
            let mut row = index.rows.get(i)?;
            if !prefix.is_empty() {
                if let Some(left) = index.remaining.checked_sub(prefix.len()) {
                    index.remaining = left;
                } else {
                    index.rows.spill(stop)?;
                }
                row.path = format!("{prefix}{}", row.path).into_boxed_str();
            }
            if row.directory {
                prefix.clear();
                prefix.push_str(&row.path);
                prefix.push('/');
                offsets.push(prefix.len());
            }
            if depth > 0 {
                index.rows.put(i, row)?;
            }
        }
        index.rows.finish()?;
        let mut tree = Self {
            loaded: true,
            entries: Arc::new(index.rows),
            ..Self::default()
        };
        tree.refresh();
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
                        index.charge(size_of::<Entry>() + size_of::<super::Outline>())?;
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
        index.charge(name.len() + modestring.as_ref().map_or(0, String::len))?;
        // Pattern extraction skips empty directories.
        let selectable = children.unwrap_or(matches!(kind.as_str(), "file" | "link"));
        let extra = if uid.is_some() || gid.is_some() || mtime.is_some() || target.is_some() {
            use sha2::{Digest, Sha256};
            index.charge(32)?;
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
        if !directory {
            index.charge(size_of::<Entry>() + size_of::<super::Outline>())?;
        }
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
