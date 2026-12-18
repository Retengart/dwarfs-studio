//! A flat search result can rank files across otherwise collapsed subtrees.
use super::{Key, Rows, message};
use std::path::Path;

#[derive(Default)]
struct Query {
    text: String,
    extension: Option<String>,
    min: Option<u64>,
    max: Option<u64>,
    kind: Option<bool>,
    sort: Option<&'static str>,
}

fn bytes(text: &str) -> Option<u64> {
    let n = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let scale = match &text[n.len()..] {
        "" | "b" => 1,
        "k" | "kib" => 1 << 10,
        "m" | "mib" => 1 << 20,
        "g" | "gib" => 1 << 30,
        "t" | "tib" => 1 << 40,
        _ => return None,
    };
    n.parse::<u64>().ok()?.checked_mul(scale)
}

impl Query {
    fn parse(query: &str) -> Self {
        let folded = unicase::UniCase::new(query).to_folded_case();
        let mut q = Self::default();
        let mut words = Vec::new();
        for word in folded.split_whitespace() {
            match word {
                "type:file" => q.kind = Some(false),
                "type:dir" => q.kind = Some(true),
                "sort:size" => q.sort = Some("size"),
                "sort:name" => q.sort = Some("name"),
                w if w.starts_with("ext:") && w.len() > 4 => {
                    q.extension = Some(w[4..].trim_start_matches('.').to_owned())
                }
                w if w.starts_with("min:") && bytes(&w[4..]).is_some() => q.min = bytes(&w[4..]),
                w if w.starts_with("max:") && bytes(&w[4..]).is_some() => q.max = bytes(&w[4..]),
                _ => words.push(word),
            }
        }
        q.text = if q.kind.is_none()
            && q.extension.is_none()
            && q.sort.is_none()
            && q.min.is_none()
            && q.max.is_none()
        {
            folded
        } else {
            words.join(" ")
        };
        q
    }
}

impl Rows {
    pub(super) fn search(&self, query: &str) -> Result<Vec<usize>, String> {
        let q = Query::parse(query);
        let mut hits = Vec::new();
        let mut ascii = String::new();
        self.visit_paths(|i, path| {
            let item = &self.outline[i];
            if q.kind
                .is_some_and(|d| if d { !item.directory } else { !item.regular })
                || q.min.is_some_and(|n| item.size().is_none_or(|s| s < n))
                || q.max.is_some_and(|n| item.size().is_none_or(|s| s > n))
            {
                return;
            }
            if let Some(ext) = &q.extension
                && (!item.regular
                    || !Path::new(path)
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| unicase::eq(x, ext.as_str())))
            {
                return;
            }
            let hit = if q.text.is_empty() {
                true
            } else if path.is_ascii() {
                ascii.clear();
                ascii.push_str(path);
                ascii.make_ascii_lowercase();
                ascii.contains(&q.text)
            } else {
                unicase::UniCase::new(path)
                    .to_folded_case()
                    .contains(&q.text)
            };
            if hit {
                hits.push(i);
            }
        })?;
        match q.sort {
            Some("size") => {
                hits.sort_unstable_by_key(|&i| (std::cmp::Reverse(self.outline[i].size()), i))
            }
            Some("name") if !self.on_disk() => hits.sort_unstable_by(|&a, &b| {
                let name = |i: usize| self.memory[i].path.rsplit('/').next().unwrap_or_default();
                name(a).cmp(name(b)).then(a.cmp(&b))
            }),
            Some("name") => {
                // Keep expanded paths off the heap even when every entry matches.
                let db = crate::operations::temporary_index()?;
                db.execute_batch("BEGIN; CREATE TABLE names(path TEXT, id INTEGER, PRIMARY KEY(path,id)) WITHOUT ROWID").map_err(|e| e.to_string())?;
                let mut insert = db
                    .prepare("INSERT INTO names VALUES (?1,?2)")
                    .map_err(|e| e.to_string())?;
                let mut next = hits.iter().copied().peekable();
                let mut error = None;
                self.visit_paths(|i, path| {
                    if next.peek() == Some(&i) && error.is_none() {
                        next.next();
                        error = insert
                            .execute(rusqlite::params![
                                path.rsplit('/').next().unwrap_or_default(),
                                i as i64
                            ])
                            .err();
                    }
                })?;
                if error.is_some() || next.next().is_some() {
                    return Err(message(Key::BrowserInvalid).to_owned());
                }
                hits.clear();
                let mut read = db
                    .prepare("SELECT id FROM names ORDER BY path,id")
                    .map_err(|e| e.to_string())?;
                for id in read
                    .query_map([], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())?
                {
                    hits.push(id.map_err(|e| e.to_string())? as usize);
                }
            }
            _ => {}
        }
        Ok(hits)
    }
}

#[test]
fn filters_rank_collapsed_descendants_and_count_only_regular_files() {
    use crate::browser::{Action, Browser};
    let json = br#"{"root":{"type":"directory","inodes":[
    {"name":"z","type":"directory","inodes":[
    {"name":"nested","type":"directory","inodes":[
    {"name":"b.PNG","type":"file","size":2048}]},
    {"name":"link","type":"link","target":"nested/b.PNG"},
    {"name":"a.png","type":"file","size":1024}]},
    {"name":"a","type":"directory","inodes":[{"name":"c.png","type":"file","size":10}]}
    ]}}"#;
    for budget in [0, usize::MAX] {
        let mut tree = Browser::parse_with_budget(json.as_slice(), budget).unwrap();
        let top = tree.row(0).unwrap();
        assert_eq!((top.files, top.size), (2, Some(3072)));
        tree.update(Action::Search("type:dir sort:size".into()));
        assert_eq!(tree.row(1).unwrap().name, "z/nested");
        tree.update(Action::Search("type:file sort:name".into()));
        assert_eq!(tree.row(0).unwrap().name, "z/a.png");
        tree.update(Action::Search("ext:png min:1KiB max:2k sort:name".into()));
        assert_eq!(tree.visible_count(), 2);
        assert_eq!(tree.row(0).unwrap().name, "z/a.png");
        tree.update(Action::All);
        assert_eq!(tree.selection_totals().bytes, Some(3072));
        tree.update(Action::Search("ext:png max:1K".into()));
        tree.update(Action::Invert);
        assert_eq!(tree.patterns().unwrap(), [":z/nested/b.PNG", ":a/c.png"]);
    }
}

#[test]
fn rejected_bulk_selection_cannot_turn_into_whole_image_extraction() {
    use crate::browser::{Action, Browser};
    let names:Vec<_>=(0..12).map(|i|serde_json::json!({"type":"file","name":format!("{i}_{}","a".repeat(50000)),"size":1})).collect();
    let data = serde_json::json!({"root":{"type":"directory","inodes":names}}).to_string();
    let mut tree = Browser::parse(data.as_bytes()).unwrap();
    tree.update(Action::All);
    assert!(tree.selection_limit);
    assert_eq!(tree.selected_count(), 0);
    assert!(tree.patterns().is_err());
    tree.update(Action::Search("0_".into()));
    tree.update(Action::All);
    assert!(!tree.selection_limit);
    assert_eq!(tree.patterns().unwrap().len(), 2);
}
