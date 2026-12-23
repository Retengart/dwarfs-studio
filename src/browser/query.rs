//! A flat search result can rank files across otherwise collapsed subtrees.
use super::{Indices, Key, Rows, message};
use std::sync::atomic::{AtomicBool, Ordering};
mod runs;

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

// Remove only a directive and one separator. Every other byte is literal path text.
fn without_directives(input: &str, mut remove: impl FnMut(&str) -> bool) -> String {
    let mut text = String::new();
    for token in input.split_inclusive(char::is_whitespace) {
        let word = token.trim_end();
        if !word.is_empty() && remove(word) {
            if word.len() == token.len() && text.ends_with(char::is_whitespace) {
                text.pop();
            }
        } else {
            text.push_str(token);
        }
    }
    text
}

pub fn literal_query(path: &str) -> String {
    if path.contains(':') {
        format!("path:{}", serde_json::Value::String(path.to_owned()))
    } else {
        path.to_owned()
    }
}

// Keep directives inside a quoted path out of both the parser and toolbar edits.
fn split_literal(input: &str) -> Option<(String, &str)> {
    let encoded = input.strip_prefix("path:")?;
    let end = encoded.rfind('"')? + 1;
    let (quoted, tail) = encoded.split_at(end);
    Some((serde_json::from_str(quoted).ok()?, tail.trim_start()))
}

pub fn toolbar_query(input: &str, instruction: &str) -> String {
    if let Some((path, tail)) = split_literal(input) {
        return format!(
            "{} {}",
            literal_query(&path),
            edit_directives(tail, instruction)
        );
    }
    edit_directives(input, instruction)
}

fn edit_directives(input: &str, instruction: &str) -> String {
    let replace_kind = instruction.starts_with("type:");
    let mut query = without_directives(input, |word| {
        let lower = word.to_ascii_lowercase();
        matches!(lower.as_str(), "sort:name" | "sort:size")
            || (replace_kind && matches!(lower.as_str(), "type:file" | "type:dir"))
    });
    if !query.is_empty() {
        query.push(' ');
    }
    query.push_str(instruction);
    query
}

// The parser already validated every component. Only the last dot of the
// basename can introduce an extension, and a leading dot alone never does.
fn extension(path: &str) -> Option<&str> {
    let (stem, suffix) = path.rsplit_once('.')?;
    (!stem.is_empty() && !stem.ends_with('/') && !suffix.contains('/')).then_some(suffix)
}

impl Query {
    fn accepts(&self, item: &super::Outline) -> bool {
        (self.extension.is_none() || item.regular())
            && self.kind.is_none_or(|directory| {
                if directory {
                    item.directory()
                } else {
                    item.regular()
                }
            })
            && self.min.is_none_or(|n| item.size().is_some_and(|s| s >= n))
            && self.max.is_none_or(|n| item.size().is_some_and(|s| s <= n))
    }

    fn matches_path(&self, path: &str, ascii: &mut String) -> bool {
        if let Some(ext) = &self.extension
            && !extension(path).is_some_and(|x| unicase::eq(x, ext.as_str()))
        {
            return false;
        }
        if self.text.is_empty() {
            true
        } else if path.is_ascii() {
            ascii.clear();
            ascii.push_str(path);
            ascii.make_ascii_lowercase();
            ascii.contains(&self.text)
        } else {
            unicase::UniCase::new(path)
                .to_folded_case()
                .contains(&self.text)
        }
    }

    fn parse(query: &str) -> Self {
        let literal = split_literal(query);
        let query = literal.as_ref().map_or(query, |(_, tail)| *tail);
        let folded = unicase::UniCase::new(query).to_folded_case();
        let mut q = Self::default();
        q.text = without_directives(&folded, |word| {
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
                _ => return false,
            }
            true
        });
        if let Some((path, _)) = literal {
            q.text
                .insert_str(0, &unicase::UniCase::new(path.as_str()).to_folded_case());
        }
        q
    }
}
fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        Err(message(Key::Cancelled).into())
    } else {
        Ok(())
    }
}

impl Rows {
    fn matching_paths(
        &self,
        q: &Query,
        stop: &AtomicBool,
        mut visit: impl FnMut(usize, &str) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let mut ascii = String::new();
        self.visit_paths_while(|i, path| {
            check(stop)?;
            if q.accepts(&self.outline[i]) && q.matches_path(path, &mut ascii) {
                visit(i, path)
            } else {
                Ok(true)
            }
        })
    }

    fn sorted_disk_hits(&self, q: &Query, stop: &AtomicBool) -> Result<Indices, String> {
        let mut hits = Indices::new(self.budget());
        // Already ordered matches need only the result IDs and one basename.
        // Equal names are visited in preorder. Longer names use the full index.
        let mut previous = [0u8; 255];
        let mut len = 0;
        if self.matching_paths(q, stop, |i, path| {
            let name = path.rsplit('/').next().unwrap_or_default().as_bytes();
            if name.len() > previous.len() || name < &previous[..len] {
                return Ok(false);
            }
            len = name.len();
            previous[..len].copy_from_slice(name);
            hits.push(i)?;
            Ok(true)
        })? {
            return Ok(hits);
        }

        // Release the partial prefix before replaying the immutable listing.
        drop(hits);
        if let Some(hits) = runs::sort(self, q, stop)? {
            return Ok(hits);
        }

        // Unusually long names or more runs than fit our merge buffers.
        let mut hits = Indices::new(self.budget());
        let _cache = self.budget().reserve(super::budget::SQLITE_CACHE)?;
        let db = crate::operations::temporary_index()?;
        db.execute_batch(
            "BEGIN; CREATE TABLE names(path TEXT, id INTEGER,
                PRIMARY KEY(path,id)) WITHOUT ROWID",
        )
        .map_err(|e| e.to_string())?;
        let mut insert = db
            .prepare("INSERT INTO names VALUES (?1,?2)")
            .map_err(|e| e.to_string())?;
        self.matching_paths(q, stop, |i, path| {
            let name = path.rsplit('/').next().unwrap_or_default();
            insert
                .execute(rusqlite::params![name, i])
                .map_err(|e| e.to_string())?;
            Ok(true)
        })?;
        let mut read = db
            .prepare("SELECT id FROM names ORDER BY path,id")
            .map_err(|e| e.to_string())?;
        for id in read
            .query_map([], |r| r.get::<_, usize>(0))
            .map_err(|e| e.to_string())?
        {
            check(stop)?;
            hits.push(id.map_err(|e| e.to_string())?)?;
        }
        Ok(hits)
    }

    pub(super) fn search(&self, query: &str, stop: &AtomicBool) -> Result<Indices, String> {
        check(stop)?;
        let q = Query::parse(query);
        if q.sort == Some("name") && self.on_disk() {
            let hits = self.sorted_disk_hits(&q, stop)?;
            check(stop)?;
            return Ok(hits);
        }
        let mut hits = Indices::new(self.budget());
        if q.text.is_empty() && q.extension.is_none() && q.sort != Some("name") {
            // Sizes and kinds already live in the immutable outline. Validate
            // the index without loading paths that the query never uses.
            for (page, items) in self.outline.chunks(super::storage::PAGE_ROWS).enumerate() {
                check(stop)?;
                let start = page * super::storage::PAGE_ROWS;
                self.check_outline_range(start, items.len())?;
                for (offset, item) in items.iter().enumerate() {
                    if q.accepts(item) {
                        hits.push(start + offset)?;
                    }
                }
            }
        } else {
            self.matching_paths(&q, stop, |i, _| {
                hits.push(i)?;
                Ok(true)
            })?;
        }
        check(stop)?;
        match q.sort {
            Some("size") => hits
                .sort_unstable_by_key(|&i| (std::cmp::Reverse(self.outline[i as usize].size()), i)),
            Some("name") => hits.sort_unstable_by(|&a, &b| {
                let name = |i: u32| {
                    self.memory[i as usize]
                        .path
                        .rsplit('/')
                        .next()
                        .unwrap_or_default()
                };
                name(a).cmp(name(b)).then(a.cmp(&b))
            }),
            _ => {}
        }
        check(stop)?;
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
        let top = tree.row(0).unwrap().unwrap();
        assert_eq!((top.files, top.size), (2, Some(3072)));
        tree.update(Action::Search("type:dir sort:size".into()));
        assert_eq!(tree.row(1).unwrap().unwrap().name, "z/nested");
        tree.update(Action::Search("type:file sort:name".into()));
        assert_eq!(tree.row(0).unwrap().unwrap().name, "z/a.png");
        tree.update(Action::Search("ext:png min:1KiB max:2k sort:name".into()));
        assert_eq!(tree.visible_count(), 2);
        assert_eq!(tree.row(0).unwrap().unwrap().name, "z/a.png");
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
    assert_eq!(tree.selection_error, Some(Key::SelectionLimit));
    assert_eq!(tree.selected_count(), 0);
    assert!(tree.patterns().is_err());
    tree.update(Action::Search("0_".into()));
    tree.update(Action::All);
    assert!(tree.selection_error.is_none());
    assert_eq!(tree.patterns().unwrap().len(), 2);
}

#[test]
fn usage_paths_do_not_turn_into_filters_or_sort_instructions() {
    use crate::browser::{Action, Browser};
    for path in [
        "ext:jpg/",
        "type:file",
        "file sort:name min:1",
        "x\" max:20",
    ] {
        let query = literal_query(path);
        for value in [query.clone(), toolbar_query(&query, "sort:size")] {
            let parsed = Query::parse(&value);
            assert_eq!(parsed.text, path);
            assert_eq!(parsed.extension, None);
            assert_eq!(parsed.kind, None);
            assert_eq!(parsed.min, None);
            assert_eq!(parsed.max, None);
            assert_eq!(parsed.sort, (value != query).then_some("size"));
        }
    }
    assert_eq!(Query::parse("ext:jpg").extension.as_deref(), Some("jpg"));
    let data = br#"{"root":{"type":"directory","inodes":[
        {"name":"ext:jpg","type":"directory","inodes":[{"name":"actual.txt","type":"file"}]},
        {"name":"photo.jpg","type":"file"}]}}"#;
    let mut tree = Browser::parse(data).unwrap();
    tree.update(Action::Search(literal_query("ext:jpg/")));
    assert_eq!(tree.visible_count(), 1);
    assert_eq!(tree.row(0).unwrap().unwrap().name, "ext:jpg/actual.txt");
    tree.update(Action::Search("ext:jpg".into()));
    assert_eq!(tree.visible_count(), 1);
    assert_eq!(tree.row(0).unwrap().unwrap().name, "photo.jpg");
}

#[test]
fn directives_and_toolbar_preserve_literal_whitespace_and_unrecognized_prefixes() {
    use crate::browser::{Action, Browser};
    let text = "  a  b\tc sort:later type:photo  ";
    assert_eq!(
        Query::parse(&format!("type:file {text} sort:name")).text,
        text
    );
    let edited = toolbar_query(&format!("TYPE:DIR {text} SORT:NAME"), "type:file sort:size");
    assert_eq!(edited, format!("{text} type:file sort:size"));
    let q = Query::parse(&edited);
    assert_eq!(q.text, text);
    assert_eq!(q.kind, Some(false));
    assert_eq!(q.sort, Some("size"));
    assert_eq!(
        toolbar_query("TYPE:FILE sort:name", "sort:size"),
        "TYPE:FILE sort:size"
    );
    for budget in [0, usize::MAX] {
        let data = br#"{"root":{"type":"directory","inodes":[
          {"name":"one  two.txt","type":"file","size":1},
          {"name":"one two.txt","type":"file","size":2}
        ]}}"#;
        let mut tree = Browser::parse_with_budget(data.as_slice(), budget).unwrap();
        tree.update(Action::Search(toolbar_query(
            "one  two ext:txt",
            "sort:size",
        )));
        assert_eq!(tree.visible_count(), 1);
        assert_eq!(tree.row(0).unwrap().unwrap().name, "one  two.txt");
    }
}

#[test]
fn cancelled_search_does_not_replace_the_last_complete_result() {
    use crate::browser::{Action, Browser};
    let data = br#"{"root":{"type":"directory","inodes":[
        {"name":"old","type":"file","size":1},{"name":"new","type":"file","size":2}
    ]}}"#;
    for budget in [0, usize::MAX] {
        let mut tree = Browser::parse_with_budget(data.as_slice(), budget).unwrap();
        tree.update(Action::Search("old".into()));
        tree.update(Action::All);
        let stop = AtomicBool::new(true);
        for query in ["new", "sort:size", "sort:name", "missing sort:name"] {
            assert_eq!(
                tree.entries.search(query, &stop).err().as_deref(),
                Some(message(Key::Cancelled))
            );
        }
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let search = tree.search_job_with_cancel("new".into(), stop.clone());
        stop.store(true, Ordering::Relaxed);
        tree.update(search());
        assert_eq!(tree.query(), "old");
        assert_eq!(tree.patterns().unwrap(), [":old"]);
        assert_eq!(tree.row(0).unwrap().unwrap().name, "old");
    }
}

#[test]
fn sorting_by_basename_preserves_preorder_ties_across_search_pages() {
    use crate::browser::Browser;
    let nodes: Vec<_> = (0..513).map(|i| serde_json::json!({
        "type":"directory", "name":format!("folder-{}", 513-i),
        "inodes":[{"type":"file", "name":if i % 256 == 0 {"β.dat"} else {"a.dat"}, "size":1}]
    })).collect();
    let data = serde_json::json!({"root":{"type":"directory","inodes":nodes}}).to_string();
    for budget in [0, usize::MAX] {
        let tree = Browser::parse_with_budget(data.as_bytes(), budget).unwrap();
        let stop = AtomicBool::new(false);
        let hits = tree.entries.search("type:file sort:name", &stop).unwrap();
        assert_eq!(hits.len(), 513);
        assert_eq!(&hits[510..], &[1, 513, 1025]);
        assert!(hits[..510].is_sorted());
        let sparse = tree.entries.search("Β.dat sort:name", &stop).unwrap();
        assert_eq!(&sparse[..], &[1, 513, 1025]);
        assert!(
            tree.entries
                .search("missing sort:name", &stop)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn extension_filter_agrees_with_linux_paths_for_valid_listing_components() {
    use std::path::Path;
    for parent in ["", "folder/", "parent.ext/", "папка.β/sub/"] {
        for name in [
            "file",
            ".hidden",
            ".hidden.txt",
            "a.b.c",
            "end.",
            "...",
            "..cfg",
            "α.Β",
            "a.b\\c",
            "a\n.b",
            "a.b\n",
            "а.ß",
        ] {
            let path = format!("{parent}{name}");
            assert_eq!(
                extension(&path),
                Path::new(&path).extension().and_then(|s| s.to_str()),
                "{path:?}"
            );
        }
    }
}

#[test]
fn metadata_filters_do_not_require_a_spare_sqlite_path_buffer() {
    use super::budget::{Budget, SQLITE_CACHE};
    let budget = Budget::new(SQLITE_CACHE + 16 * 1024);
    let mut rows = Rows::with_budget(budget.clone());
    rows.spill_at = 0;
    for (i, size) in [Some(5), None, Some(10), Some(5)].into_iter().enumerate() {
        rows.put(
            i,
            super::Entry {
                path: format!("{i}.txt").into(),
                regular: true,
                size,
                ..Default::default()
            },
        )
        .unwrap();
    }
    rows.finish().unwrap();
    // The four row identifiers fit. There is no memory for even one path page.
    let _pressure = budget
        .reserve(budget.remaining() - 4 * size_of::<u32>())
        .unwrap();
    let stop = AtomicBool::new(false);
    let hits = rows
        .search("type:file min:5 max:10 sort:size", &stop)
        .unwrap();
    assert_eq!(&hits[..], &[2, 0, 3]);
    drop(hits);
    assert!(rows.search("ext:txt", &stop).is_err());
}

#[test]
fn ordered_disk_matches_need_no_second_index_even_across_pages() {
    use super::budget::{Budget, SQLITE_CACHE};
    let budget = Budget::new(SQLITE_CACHE + 128 * 1024);
    let mut rows = Rows::with_budget(budget.clone());
    rows.spill_at = 0;
    for i in 0..600 {
        // Reverse parent order and interleave non-matches. Only the matching
        // basenames are ordered, with equal keys straddling a page boundary.
        let name = if i % 3 == 0 {
            "z.skip".to_owned()
        } else {
            format!("β-{:04}.txt", i / 10)
        };
        rows.put(
            i,
            super::Entry {
                path: format!("dir-{:04}/{name}", 600 - i).into(),
                regular: true,
                ..Default::default()
            },
        )
        .unwrap();
    }
    rows.finish().unwrap();
    let available = budget.remaining();
    let stop = AtomicBool::new(false);
    let hits = rows.search("ext:txt sort:name", &stop).unwrap();
    assert!(hits.iter().copied().eq((0..600).filter(|i| i % 3 != 0)));
    drop(hits);
    assert_eq!(budget.remaining(), available);
}

#[test]
fn last_page_inversion_must_reorder_the_entire_result() {
    let mut rows = Rows::default();
    rows.spill_at = 0;
    for i in 0..514 {
        rows.put(
            i,
            super::Entry {
                path: format!("dir-{i}/{}", if i == 513 { "a" } else { "b" }).into(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    rows.finish().unwrap();
    let ids = rows.search("sort:name", &false.into()).unwrap();
    assert!(ids.iter().copied().eq(std::iter::once(513).chain(0..513)));
}

#[test]
fn disk_sort_charges_its_cache_only_for_matches_and_releases_the_page_on_error() {
    use super::budget::{Budget, SQLITE_CACHE};
    let budget = Budget::new(SQLITE_CACHE + 16 * 1024);
    let mut rows = Rows::with_budget(budget.clone());
    rows.spill_at = 0;
    for (i, path) in ["b", "a"].into_iter().enumerate() {
        rows.put(
            i,
            super::Entry {
                path: path.into(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    rows.finish().unwrap();
    let available = budget.remaining();
    let stop = AtomicBool::new(false);
    assert!(rows.search("missing sort:name", &stop).unwrap().is_empty());
    assert_eq!(
        rows.search("sort:name", &stop).err().as_deref(),
        Some(message(Key::TreeLimit))
    );
    assert_eq!(budget.remaining(), available);
    assert_eq!(&rows.search("sort:size", &stop).unwrap()[..], &[0, 1]);
}

#[test]
fn failed_sort_keeps_the_last_successful_view_and_selection_usable() {
    use crate::browser::{Action, Browser, SearchResult};
    let data = br#"{"root":{"type":"directory","inodes":[
        {"name":"b","type":"file","size":1},{"name":"a","type":"file","size":2}
    ]}}"#;
    let mut tree = Browser::parse_with_budget(data.as_slice(), 0).unwrap();
    tree.update(Action::Search("a".into()));
    tree.update(Action::All);
    tree.update(Action::IndexError(SearchResult {
        entries: tree.entries.clone(),
        query: "sort:name".into(),
        matches: Indices::new(tree.entries.budget()).into(),
    }));
    assert!(tree.search_failed && !tree.over_limit);
    assert_eq!(tree.query(), "a");
    assert_eq!(tree.visible_count(), 1);
    assert_eq!(tree.row(0).unwrap().unwrap().name, "a");
    assert_eq!(tree.patterns().unwrap(), [":a"]);
    tree.update(Action::Search(String::new()));
    assert!(!tree.search_failed);
    assert_eq!(tree.visible_count(), 2);
}

#[test]
fn inversion_budget_applies_to_the_final_selection_even_when_old_hits_sort_last() {
    use crate::browser::{Action, Browser};
    let mut json = String::from(r#"{"root":{"type":"directory","inodes":["#);
    for i in 0..40000 {
        if i != 0 {
            json.push(',');
        }
        json.push_str(&format!(r#"{{"name":"{i}","type":"file","size":1}}"#));
    }
    json.push_str("]}}");
    let mut tree = Browser::parse(json.as_bytes()).unwrap();
    let mut selected = super::Selection::new(&tree.entries);
    for i in 20000..40000 {
        selected.insert(i).unwrap();
    }
    tree.selected = selected.recount(&tree.entries).into();
    assert!(tree.fits(&tree.selected.roots));
    tree.update(Action::Invert);
    assert!(tree.selection_error.is_none());
    assert!(tree.selected.roots.iter().copied().eq(0..20000));
    assert_eq!(tree.selection_totals().bytes, Some(20000));
    tree.update(Action::All);
    assert_eq!(tree.selection_error, Some(Key::SelectionLimit));
    assert!(tree.selected.roots.iter().copied().eq(0..20000));
}

#[test]
fn cancelled_space_check_on_empty_selection_must_not_return_success() {
    use crate::browser::Browser;
    use std::sync::atomic::AtomicBool;
    let job = Browser::default().unique_size_job();
    assert_eq!(
        job(&AtomicBool::new(true)).unwrap_err(),
        message(Key::Cancelled)
    );
}
