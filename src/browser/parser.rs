//! Decode directly into preorder rows. JSON keys may appear in any order,
//! so a directory's name is not necessarily known when its children arrive.
use super::{Browser, Entry, Key, message};
use serde::de::{DeserializeSeed, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::{fmt, io::Read, sync::Arc};

const INDEX_BUDGET: usize = 128 * 1024 * 1024;

struct Index {
    rows: Vec<Entry>,
    remaining: usize,
    limited: bool,
}

impl Index {
    fn charge<E: Error>(&mut self, bytes: usize) -> Result<(), E> {
        self.remaining = self.remaining.checked_sub(bytes).ok_or_else(|| {
            self.limited = true;
            E::custom("tree index budget")
        })?;
        Ok(())
    }
}

impl Browser {
    #[cfg(test)]
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with_budget(bytes, INDEX_BUDGET)
    }

    pub(crate) fn read_tree(input: impl Read) -> Result<Self, String> {
        Self::parse_with_budget(input, INDEX_BUDGET)
    }

    pub(super) fn parse_with_budget(input: impl Read, budget: usize) -> Result<Self, String> {
        let mut index = Index {
            rows: Vec::new(),
            remaining: budget,
            limited: false,
        };
        let mut json = serde_json::Deserializer::from_reader(input);
        use serde::Deserializer;
        let result = json
            .deserialize_map(Listing(&mut index))
            .and_then(|_| json.end());
        if index.limited {
            return Ok(Self::limited());
        }
        result.map_err(|_| message(Key::BrowserInvalid).to_owned())?;
        let mut prefix = String::new();
        let mut offsets = vec![0];
        for row in &mut index.rows {
            offsets.truncate(usize::from(row.depth) + 1);
            prefix.truncate(offsets[usize::from(row.depth)]);
            let Some(left) = index.remaining.checked_sub(prefix.len()) else {
                return Ok(Self::limited());
            };
            index.remaining = left;
            if !prefix.is_empty() {
                row.path = format!("{prefix}{}", row.path).into_boxed_str();
            }
            if row.directory {
                prefix.clear();
                prefix.push_str(&row.path);
                prefix.push('/');
                offsets.push(prefix.len());
            }
        }
        let mut tree = Self {
            loaded: true,
            entries: Arc::new(index.rows),
            ..Self::default()
        };
        tree.refresh();
        Ok(tree)
    }
}

struct Listing<'a>(&'a mut Index);

impl<'de> Visitor<'de> for Listing<'_> {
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

struct Node<'a> {
    index: &'a mut Index,
    depth: usize,
}

impl<'de> DeserializeSeed<'de> for Node<'_> {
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
    #[serde(other)]
    Other,
}

impl<'de> Visitor<'de> for Node<'_> {
    type Value = bool;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("DwarFS inode")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<bool, M::Error> {
        let index = self.index;
        let start = index.rows.len();
        let mut seen = 0u8;
        let mut name = String::new();
        let mut kind = None;
        let mut size = None;
        let mut inode = None;
        let mut mode = None;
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
                Field::Name => name = map.next_value()?,
                Field::Type => kind = Some(map.next_value::<String>()?),
                Field::Size => size = map.next_value()?,
                Field::Inode => inode = map.next_value()?,
                Field::Modestring => mode = map.next_value::<Option<String>>()?,
                Field::Inodes => {
                    if self.depth > 0 {
                        index.charge(size_of::<Entry>())?;
                        index.rows.push(Entry::default());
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
        let entry = Entry {
            path: name.into_boxed_str(),
            depth: u8::try_from(self.depth - 1).map_err(Error::custom)?,
            directory,
            selectable,
            regular: kind == "file",
            inode,
            size,
            modestring: modestring.map(String::into_boxed_str),
        };
        if directory {
            index.rows[start] = entry;
        } else {
            index.charge(size_of::<Entry>())?;
            index.rows.push(entry);
        }
        Ok(selectable)
    }
}

struct Children<'a>(Node<'a>);

impl<'de> DeserializeSeed<'de> for Children<'_> {
    type Value = bool;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<bool, D::Error> {
        d.deserialize_seq(self)
    }
}
impl<'de> Visitor<'de> for Children<'_> {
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
