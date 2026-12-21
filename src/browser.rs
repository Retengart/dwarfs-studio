//! Browse the structured tree, never split a --list listing on newlines.
use crate::locale::{Key, message};
mod compare;
mod parser;
mod query;
pub use query::toolbar_query;
mod storage;
use std::{collections::BTreeSet, sync::Arc};
use storage::{Outline, Rows};

#[derive(Clone, Debug)]
pub enum Action {
    Search(String),
    ApplySearch(SearchResult),
    IndexError(SearchResult),
    Expand(usize),
    Select(usize),
    All,
    Invert,
    Clear,
}

#[derive(Debug, Clone, Default)]
struct Entry {
    path: Box<str>,
    depth: u8,
    directory: bool,
    selectable: bool,
    regular: bool,
    inode: Option<u64>,
    size: Option<u64>,
    modestring: Option<Box<str>>,
    extra: Option<Box<[u8; 32]>>,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    entries: Arc<Rows>,
    query: String,
    matches: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionTotals {
    pub paths: usize,
    pub bytes: Option<u64>,
}

impl Default for SelectionTotals {
    fn default() -> Self {
        Self {
            paths: 0,
            bytes: Some(0),
        }
    }
}

// Entries are in preorder. A selected directory covers its descendants even
// when collapsed or filtered. Ignore explicit selections inside that range.
fn selected_entries<'a>(
    entries: &'a [Outline],
    selected: &'a BTreeSet<usize>,
    mut cancelled: impl FnMut() -> bool,
) -> impl Iterator<Item = usize> {
    let mut roots = selected.iter().copied();
    let mut next = 0;
    let mut depth = 0;
    std::iter::from_fn(move || {
        loop {
            // Empty subtrees and already covered selections may never yield a file.
            if cancelled() {
                return None;
            }
            if entries.get(next).is_none_or(|entry| entry.depth <= depth) {
                let root = roots.next()?;
                if root < next {
                    continue;
                }
                next = root;
                depth = entries[next].depth;
            }
            let entry = &entries[next];
            next += 1;
            if entry.selectable && !entry.directory {
                return Some(next - 1);
            }
        }
    })
}

#[derive(Debug, Default, Clone)]
pub struct Browser {
    pub(crate) image_stamp: Option<crate::operations::ImageStamp>,
    loaded: bool,
    pub over_limit: bool,
    entries: Arc<Rows>,
    expanded: BTreeSet<usize>,
    selected: BTreeSet<usize>,
    selected_folders: Vec<std::ops::Range<usize>>,
    totals: SelectionTotals,
    pub selection_limit: bool,
    pub search_failed: bool,
    query: String,
    visible: Vec<usize>,
    matches: Vec<usize>,
}

impl Browser {
    // The image opened, but building the tree exceeded its memory budget.
    // Keep verification and streaming export available.
    pub(crate) fn limited() -> Self {
        Self {
            loaded: true,
            over_limit: true,
            ..Self::default()
        }
    }
    pub fn disk_backed(&self) -> bool {
        self.entries.on_disk()
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    pub fn selection_totals(&self) -> SelectionTotals {
        self.totals
    }

    // Only the explicit space check allocates an inode set, off the UI thread.
    pub(crate) fn unique_size_job(
        &self,
    ) -> impl FnOnce(&std::sync::atomic::AtomicBool) -> Result<Option<u64>, String> + use<> {
        let entries = self.entries.clone();
        let selected = self.selected.clone();
        move |stop| {
            let mut inodes = std::collections::HashSet::new();
            let mut bytes = Some(0u64);
            let cancelled = || stop.load(std::sync::atomic::Ordering::Relaxed);
            for i in selected_entries(&entries.outline, &selected, cancelled) {
                let entry = entries.get(i)?;
                if entry.regular && entry.inode.is_none_or(|inode| inodes.insert(inode)) {
                    bytes = bytes.and_then(|total| total.checked_add(entry.size?));
                }
            }
            if cancelled() {
                return Err(message(Key::Cancelled).into());
            }
            Ok(bytes)
        }
    }
    pub(crate) fn patterns(&self) -> Result<Vec<String>, String> {
        // An oversized bulk selection must never fall back to extracting everything.
        if self.selection_limit {
            return Err(message(Key::SelectionLimit).into());
        }
        if self.over_limit && !self.selected.is_empty() {
            return Err(message(Key::BrowserInvalid).to_owned());
        }
        self.selected.iter().map(|&i| self.pattern(i)).collect()
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    /// Returns `None` if this index is outside the current tree.
    ///
    /// # Errors
    /// Returns the storage error if an existing entry cannot be read.
    pub fn properties(&self, index: usize) -> Result<Option<Properties>, String> {
        let Some(info) = self.entries.outline.get(index) else {
            return Ok(None);
        };
        let entry = self.entries.get(index)?;
        Ok(Some(Properties {
            path: entry.path.into_string(),
            inode: entry.inode,
            size: info.size(),
            mode: entry.modestring.map(String::from),
            regular: entry.regular,
        }))
    }
    pub(crate) fn pattern(&self, index: usize) -> Result<String, String> {
        let entry = self.entries.get(index)?;
        // Leading ':' prevents 'i:' in a filename enabling case-insensitive matching.
        let mut glob = String::from(":");
        for c in entry.path.chars() {
            if matches!(c, '\\' | '*' | '?' | '[' | ']' | '{' | '}') {
                glob.push('\\');
            }
            glob.push(c);
        }
        if entry.directory {
            glob.push_str("/**");
        }
        Ok(glob)
    }

    fn refresh(&mut self) {
        self.visible.clear();
        let mut depth = 0;
        for (i, entry) in self.entries.outline.iter().enumerate() {
            if entry.depth > depth {
                continue;
            }
            depth = entry.depth + u8::from(self.expanded.contains(&i));
            self.visible.push(i);
        }
    }

    fn checked(&self, i: usize) -> bool {
        let folders = &self.selected_folders;
        self.selected.contains(&i)
            || folders
                .get(folders.partition_point(|range| range.end <= i))
                .is_some_and(|range| range.contains(&i))
    }

    // Merge the old roots and the requested rows in preorder. Each folder
    // covers one interval, even if a search also lists some of its children.
    // Descend only where an inversion cuts a hole in a covered interval.
    fn revised_selection(&self, hits: &[usize], invert: bool) -> Option<BTreeSet<usize>> {
        let rows = &self.entries.outline;
        let mut hits = std::borrow::Cow::Borrowed(hits);
        if !hits.is_sorted() {
            hits.to_mut().sort_unstable();
        }
        let mut edits = hits
            .iter()
            .copied()
            .filter(|&i| rows[i].selectable)
            .peekable();
        let mut old = self.selected.iter().copied().peekable();
        let mut selected = BTreeSet::new();
        let (mut i, mut old_end, mut edit_end) = (0, 0, 0);
        loop {
            if i >= old_end && i >= edit_end {
                let Some(&next) = old.peek().into_iter().chain(edits.peek()).min() else {
                    break;
                };
                i = next;
            }
            let end = self.entries.subtree_end(i);
            if edits.next_if_eq(&i).is_some() {
                edit_end = end;
                while edits.next_if(|&child| child < end).is_some() {}
            }
            if invert && i < edit_end {
                // Inverting a displayed folder selects it as a whole. Only
                // displayed marks can make holes in that new folder pattern.
                while old
                    .next_if(|&child| child < end && hits.binary_search(&child).is_err())
                    .is_some()
                {}
            }
            if old.next_if_eq(&i).is_some() {
                old_end = end;
            }
            if !invert {
                // Adding a whole folder supersedes any narrower patterns.
                while old.next_if(|&child| child < end).is_some() {}
                while edits.next_if(|&child| child < end).is_some() {}
            } else if old.peek().is_some_and(|&child| child < end)
                || edits.peek().is_some_and(|&child| child < end)
            {
                i += 1;
                continue;
            }
            if rows[i].selectable && (!invert || (i < old_end) != (i < edit_end)) {
                // Every pattern costs at least 32 bytes. Bound temporary storage
                // by the command budget, counting only the final roots.
                if selected.len() >= 32768 {
                    return None;
                }
                selected.insert(i);
            }
            i = end;
        }
        self.fits(&selected).then_some(selected)
    }

    /// The worker shares only immutable paths. UI selection and expansion stay local.
    pub fn search_job(&self, query: String) -> impl FnOnce() -> Action + Send + use<> {
        let entries = self.entries.clone();
        move || {
            let matches = if query.is_empty() {
                Vec::new()
            } else {
                match entries.search(&query) {
                    Ok(matches) => matches,
                    Err(_) => {
                        return Action::IndexError(SearchResult {
                            entries,
                            query,
                            matches: Vec::new(),
                        });
                    }
                }
            };
            Action::ApplySearch(SearchResult {
                entries,
                query,
                matches,
            })
        }
    }

    pub fn update(&mut self, action: Action) {
        match action {
            Action::Search(query) => self.update(self.search_job(query)()),
            Action::IndexError(result) => {
                if Arc::ptr_eq(&self.entries, &result.entries) {
                    // A temporary sort index can fail even while the listing is intact.
                    self.search_failed = true;
                }
            }
            Action::ApplySearch(result) => {
                if Arc::ptr_eq(&self.entries, &result.entries) {
                    self.search_failed = false;
                    self.query = result.query;
                    self.matches = result.matches;
                }
            }
            Action::Expand(i) => {
                if self.entries.outline.get(i).is_some_and(|e| e.directory) {
                    if !self.expanded.remove(&i) {
                        self.expanded.insert(i);
                    }
                    self.refresh();
                }
            }
            Action::Select(_) | Action::All | Action::Invert => {
                let selection = match action {
                    Action::Select(i) => {
                        if !self
                            .entries
                            .outline
                            .get(i)
                            .is_some_and(|row| row.selectable)
                        {
                            return;
                        }
                        self.revised_selection(&[i], self.checked(i))
                    }
                    _ => self.revised_selection(self.rows(), matches!(action, Action::Invert)),
                };
                let Some(selected) = selection else {
                    self.selection_limit = true;
                    return;
                };
                self.selected = selected;
                self.recount();
            }
            Action::Clear => {
                self.selected.clear();
                self.selected_folders.clear();
                self.selection_limit = false;
                self.totals = SelectionTotals::default();
            }
        }
    }

    pub(crate) fn apply_selection(&mut self, change: Self) -> Result<(), String> {
        if !Arc::ptr_eq(&self.entries, &change.entries) {
            return Err(message(Key::ComparisonChanged).into());
        }
        // The worker computes only selection. Leave the live tab's search,
        // scroll/expansion and any in-flight search results intact.
        self.selected = change.selected;
        self.selected_folders = change.selected_folders;
        self.totals = change.totals;
        self.selection_limit = false;
        Ok(())
    }

    pub(crate) fn change_selection(
        &self,
    ) -> impl FnOnce(
        std::collections::HashSet<Vec<u8>>,
        &std::sync::atomic::AtomicBool,
    ) -> Result<Self, String>
    + Send
    + use<> {
        let entries = self.entries.clone();
        move |mut paths, stop| {
            let mut selected = BTreeSet::new();
            entries.visit(|i, row| {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(message(Key::Cancelled).into());
                }
                if !row.directory && row.selectable && paths.remove(row.path.as_bytes()) {
                    selected.insert(i);
                }
                Ok(())
            })?;
            if !paths.is_empty() || selected.is_empty() {
                return Err(message(Key::ComparisonChanged).into());
            }
            let mut tree = Self {
                loaded: true,
                entries,
                selected,
                ..Self::default()
            };
            if !tree.fits(&tree.selected) {
                return Err(message(Key::DiffSelectionLimit).into());
            }
            tree.refresh();
            tree.recount();
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(message(Key::Cancelled).into());
            }
            Ok(tree)
        }
    }

    fn fits(&self, selected: &BTreeSet<usize>) -> bool {
        // Allow for escaping every byte, option prefixes and argv pointers.
        let mut budget = 1024 * 1024;
        for &i in selected {
            let cost = self.entries.outline[i].cost;
            if cost > 128 * 1024 || cost > budget {
                return false;
            }
            budget -= cost;
        }
        true
    }

    fn recount(&mut self) {
        self.selection_limit = false;
        // Cache only selected directory ranges, so viewport rows never need
        // to walk the tree or query the disk index to resolve inherited marks.
        self.selected_folders = self
            .selected
            .iter()
            .copied()
            .filter(|&i| self.entries.outline[i].directory)
            .map(|i| i..self.entries.subtree_end(i))
            .collect();
        let mut totals = SelectionTotals::default();
        for i in selected_entries(&self.entries.outline, &self.selected, || false) {
            let entry = &self.entries.outline[i];
            totals.paths += 1;
            if entry.regular {
                totals.bytes = totals
                    .bytes
                    .and_then(|total| total.checked_add(entry.size()?));
            }
        }
        self.totals = totals;
    }

    fn rows(&self) -> &[usize] {
        if self.query.is_empty() {
            &self.visible
        } else {
            &self.matches
        }
    }

    pub fn visible_count(&self) -> usize {
        self.rows().len()
    }
    /// Returns `None` outside the current filtered or expanded view.
    ///
    /// # Errors
    /// Returns the storage error if a visible row cannot be read.
    pub fn row(&self, position: usize) -> Result<Option<Row>, String> {
        let Some(&index) = self.rows().get(position) else {
            return Ok(None);
        };
        let entry = self.entries.get(index)?;
        let searching = !self.query.is_empty();
        Ok(Some(Row {
            index,
            name: if searching {
                entry.path.into_string()
            } else {
                entry.path.rsplit('/').next().unwrap_or_default().to_owned()
            },
            depth: if searching {
                0
            } else {
                usize::from(entry.depth)
            },
            directory: entry.directory,
            expanded: self.expanded.contains(&index),
            foldable: entry.directory
                && !searching
                && self
                    .entries
                    .outline
                    .get(index + 1)
                    .is_some_and(|e| e.depth > entry.depth),
            selectable: entry.selectable,
            previewable: entry.regular && entry.size.is_some(),
            selected: entry.selectable && self.checked(index),
            size: self.entries.outline[index].size(),
            files: self.entries.outline[index].files,
            mode: entry.modestring.map(String::from),
        }))
    }
}

pub struct Properties {
    pub path: String,
    pub inode: Option<u64>,
    pub size: Option<u64>,
    pub mode: Option<String>,
    pub regular: bool,
}

/// A row for the current viewport, keyed by its stable index in the full tree.
pub struct Row {
    pub files: u32,
    pub index: usize,
    pub name: String,
    pub depth: usize,
    pub directory: bool,
    pub expanded: bool,
    pub foldable: bool,
    pub selectable: bool,
    pub previewable: bool,
    pub selected: bool,
    pub size: Option<u64>,
    pub mode: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_stops_inside_a_run_of_empty_directories() {
        let tree = Browser::parse(
            br#"{"root":{"type":"directory","inodes":[
          {"type":"directory","name":"selected","inodes":[
            {"type":"file","name":"first"},
            {"type":"directory","name":"empty-a","inodes":[]},
            {"type":"directory","name":"empty-b","inodes":[]},
            {"type":"file","name":"last"}]}]}}"#,
        )
        .unwrap();
        let roots = BTreeSet::from([0, 1]);
        let rows = &tree.entries.outline;
        assert!(selected_entries(rows, &roots, || false).eq([1, 4]));
        // Stop at the second empty directory, before the next file can be yielded.
        let mut checks = 0;
        let selected = selected_entries(rows, &roots, || {
            checks += 1;
            checks >= 4
        });
        assert!(selected.eq([1]));
        assert_eq!(checks, 4);
    }

    #[test]
    fn unchecking_a_filtered_child_keeps_only_the_other_branches() {
        let json = br#"{"root":{"type":"directory","inodes":[
          {"name":"A","type":"directory","inodes":[
            {"name":"B","type":"directory","inodes":[
              {"name":"omit","type":"file","size":9},
              {"name":"keep*","type":"file","size":4}]},
            {"name":"C","type":"directory","inodes":[
              {"name":"keep","type":"file","size":7}]}]},
          {"name":"outside","type":"file","size":1}]}}"#;
        for budget in [0, usize::MAX] {
            let mut tree = Browser::parse_with_budget(json.as_slice(), budget).unwrap();
            tree.update(Action::Select(0));
            tree.update(Action::Search("omit".into()));
            let child = tree.row(0).unwrap().unwrap();
            assert!(child.selected);
            tree.update(Action::Select(child.index));
            assert!(!tree.row(0).unwrap().unwrap().selected);
            assert_eq!(tree.patterns().unwrap(), [r":A/B/keep\*", ":A/C/**"]);
            assert_eq!(tree.selection_totals().paths, 2);
            assert_eq!(tree.selection_totals().bytes, Some(11));
            tree.update(Action::Search("keep*".into()));
            tree.update(Action::Invert);
            assert_eq!(tree.patterns().unwrap(), [":A/C/**"]);
            tree.update(Action::All);
            tree.update(Action::Search("type:file sort:name".into()));
            tree.update(Action::Invert);
            assert_eq!(tree.patterns().unwrap(), [":A/B/omit", ":outside"]);
        }
    }

    #[test]
    fn bulk_selection_and_inversion_cover_each_visible_subtree_once() {
        let mut tree = Browser::parse(
            br#"{"root":{"type":"directory","inodes":[
              {"name":"A","type":"directory","inodes":[
                {"name":"a","type":"file","size":1},
                {"name":"b","type":"file","size":2}]}]}}"#,
        )
        .unwrap();
        tree.update(Action::Expand(0));
        tree.update(Action::All);
        assert_eq!(tree.patterns().unwrap(), [":A/**"]);
        tree.update(Action::Select(2));
        assert_eq!(tree.patterns().unwrap(), [":A/a"]);
        assert!(!tree.row(0).unwrap().unwrap().selected);
        assert!(tree.row(1).unwrap().unwrap().selected);
        assert!(!tree.row(2).unwrap().unwrap().selected);
        tree.update(Action::Invert);
        assert_eq!(tree.patterns().unwrap(), [":A/b"]);
        assert_eq!(tree.selection_totals().bytes, Some(2));
    }

    #[test]
    fn inverting_a_collapsed_folder_keeps_explicit_marks_hidden_inside_it() {
        let mut tree = Browser::parse(
            br#"{"root":{"type":"directory","inodes":[
              {"name":"A","type":"directory","inodes":[
                {"name":"a","type":"file","size":1},
                {"name":"b","type":"file","size":2}]},
              {"name":"other","type":"file","size":4}]}}"#,
        )
        .unwrap();
        tree.update(Action::Expand(0));
        tree.update(Action::Select(1));
        tree.update(Action::Expand(0));
        tree.update(Action::Invert);
        assert_eq!(tree.selection_totals().paths, 3);
        assert!(tree.row(0).unwrap().unwrap().selected);
        tree.update(Action::Expand(0));
        assert!(tree.row(1).unwrap().unwrap().selected);
    }

    #[test]
    fn oversized_folder_split_blocks_extraction_without_losing_the_previous_selection() {
        let nodes: Vec<_> = (0..12)
            .map(|i| serde_json::json!({"type":"file","name":format!("{i}_{}", "x".repeat(50000))}))
            .collect();
        let json = serde_json::json!({"root":{"type":"directory","inodes":[
            {"type":"directory","name":"A","inodes":nodes}]}})
        .to_string();
        let mut tree = Browser::parse(json.as_bytes()).unwrap();
        tree.update(Action::Select(0));
        tree.update(Action::Select(1));
        assert!(tree.selection_limit);
        assert!(tree.patterns().is_err());
        assert_eq!(tree.selection_totals().paths, 12);
        assert!(tree.row(0).unwrap().unwrap().selected);
    }

    #[test]
    fn search_finds_collapsed_paths_without_losing_other_selections() {
        let mut tree = Browser::parse(
            br#"{"root":{"type":"directory","inodes":[
          {"type":"directory","name":"i:Dir","inodes":[
            {"type":"file","name":"x{a,b}[*]?\\file","size":12}]},
          {"type":"file","name":"second"},
          {"type":"directory","name":"empty","inodes":[]}
        ]}}"#,
        )
        .unwrap();
        assert_eq!(tree.rows(), [0, 2, 3]);
        tree.update(Action::Select(2));
        tree.update(Action::Search("dir/X".into()));
        assert_eq!(tree.rows(), [1]);
        tree.update(Action::Select(1));
        assert_eq!(
            tree.patterns().unwrap(),
            [r":i:Dir/x\{a,b\}\[\*\]\?\\file", ":second"]
        );
        tree.update(Action::Search(String::new()));
        tree.update(Action::Expand(0));
        assert_eq!(tree.rows(), [0, 1, 2, 3]);
        tree.update(Action::Clear);
        tree.update(Action::Select(0));
        tree.update(Action::Select(3));
        assert_eq!(tree.patterns().unwrap(), [":i:Dir/**"]);
    }

    #[test]
    fn search_from_replaced_listing_cannot_supply_stale_indices() {
        let first = Browser::parse(
            r#"{"root":{"type":"directory","inodes":[{"name":"ΟΣ","type":"file"}]}}"#.as_bytes(),
        )
        .unwrap();
        let mut other = Browser::parse(br#"{"root":{"type":"directory","inodes":[]}}"#).unwrap();
        let result = first.search_job("Σ".into())();
        other.update(result.clone());
        assert_eq!(other.visible_count(), 0);
        let mut first = first;
        first.update(result);
        assert_eq!(first.row(0).unwrap().unwrap().name, "ΟΣ");
    }

    #[test]
    fn preview_requires_a_regular_file_with_known_size_in_both_indexes() {
        let listing = br#"{"root":{"type":"directory","inodes":[
            {"type":"directory","name":"dir","inodes":[
                {"type":"file","name":"empty","size":0},
                {"type":"file","name":"unknown"},
                {"type":"link","name":"alias","size":4}
            ]}
        ]}}"#;
        for budget in [usize::MAX, 0] {
            let mut tree = Browser::parse_with_budget(&listing[..], budget).unwrap();
            assert_eq!(tree.disk_backed(), budget == 0);
            tree.update(Action::Expand(0));
            for (pos, expected) in [false, true, false, false].into_iter().enumerate() {
                assert_eq!(tree.row(pos).unwrap().unwrap().previewable, expected);
            }
            tree.update(Action::Search("empty".into()));
            assert!(tree.row(0).unwrap().unwrap().previewable);
        }
    }

    #[test]
    fn expanded_paths_move_to_disk_without_losing_selection() {
        let listing = br#"{"root":{"type":"directory","inodes":[{"name":"a","type":"directory","inodes":[{"name":"b","type":"file"}]}]}}"#;
        let mut tree = Browser::parse_with_budget(
            &listing[..],
            2 * (size_of::<Entry>() + size_of::<Outline>()) + 3,
        )
        .unwrap();
        assert!(tree.is_loaded() && !tree.over_limit && tree.entries.on_disk());
        tree.update(Action::Expand(0));
        assert_eq!(tree.visible_count(), 2);
        tree.update(Action::Search("a/b".into()));
        let index = tree.row(0).unwrap().unwrap().index;
        tree.update(Action::Select(index));
        assert_eq!(tree.patterns().unwrap(), [":a/b"]);
        let invalid = br#"{"root":{"type":"directory","inodes":[{"name":"..","type":"file"}]}}"#;
        assert!(Browser::parse_with_budget(&invalid[..], 0).is_err());
    }

    #[test]
    fn disk_index_preserves_out_of_order_directories_links_and_unsigned_metadata() {
        let json = br#"{"root":{"inodes":[{"inodes":[
          {"type":"file","name":"x*","size":9,"inode":18446744073709551615,"modestring":"-rw-------"},
          {"type":"file","name":"other","size":9,"inode":18446744073709551615}
        ],"name":"folder","type":"directory"}],"type":"directory"}}"#;
        let mut tree = Browser::parse_with_budget(&json[..], 0).unwrap();
        assert!(tree.disk_backed());
        let properties = tree.properties(1).unwrap().unwrap();
        assert_eq!(properties.inode, Some(u64::MAX));
        assert_eq!(properties.mode.as_deref(), Some("-rw-------"));
        tree.update(Action::Select(0));
        assert_eq!(tree.selection_totals().bytes, Some(18));
        assert_eq!(
            tree.unique_size_job()(&std::sync::atomic::AtomicBool::new(false)).unwrap(),
            Some(9)
        );
        tree.update(Action::Select(1));
        assert_eq!(tree.patterns().unwrap(), [":folder/other"]);
        assert_eq!(tree.selection_totals().bytes, Some(9));
        let other = Browser::parse(json).unwrap();
        let compare = tree.comparison(&other, "disk".into(), "ram".into(), false);
        drop(tree);
        let (report, _) = compare(&std::sync::atomic::AtomicBool::new(false)).unwrap();
        assert!(
            report
                .output
                .contains("Matching\t3\nChanged\t0\nOnly in first\t0\nOnly in second\t0")
        );
    }

    #[test]
    fn invalid_components_cannot_inject_extraction_paths() {
        for name in ["..", ".", "a/b", "", "a\0b"] {
            let listing = serde_json::json!({"root":{"type":"directory","inodes":[{"type":"file","name":name}]}});
            assert!(Browser::parse(listing.to_string().as_bytes()).is_err());
        }
    }

    #[test]
    fn virtual_viewport_does_not_limit_search_to_preview_or_current_rows() {
        let nodes: Vec<_> = (0..1000)
            .map(|i| serde_json::json!({"type":"file","name":format!("entry-{i}")}))
            .collect();
        let listing = serde_json::json!({"root":{"type":"directory","inodes":nodes}}).to_string();
        assert!(listing.len() > 24 * 1024);
        let mut tree = Browser::parse(listing.as_bytes()).unwrap();
        assert_eq!(tree.visible_count(), 1000);
        assert_eq!(tree.row(40).unwrap().unwrap().name, "entry-40");
        tree.update(Action::Search("entry-999".into()));
        assert_eq!(tree.row(0).unwrap().unwrap().name, "entry-999");
        assert!(tree.row(1).unwrap().is_none());
        assert_eq!(tree.rows(), [999]);
    }

    #[test]
    fn actual_image_selection_cannot_expand_filename_globs()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::operations::{Operation, Tools, browse};
        use std::{fs, sync::atomic::AtomicBool};

        let mut tools = Tools::default();
        let stop = AtomicBool::new(false);
        let root = tempfile::tempdir()?;
        let source = root.path().join("input");
        let image = root.path().join("image.dwarfs");
        let output = root.path().join("output");
        fs::create_dir_all(source.join("folder/deep"))?;
        let chosen = ["*", "?", "[a]", "x{a,b}", "i:test", r"back\slash", "folder"];
        let unselected = [
            "a",
            "xa",
            "xb",
            "test",
            "i:TEST",
            "backslash",
            "folder/deep/omit",
        ];
        for path in chosen[..6]
            .iter()
            .chain(&unselected)
            .chain(&["folder/deep/ok"])
        {
            fs::write(source.join(path), path.as_bytes())?;
        }
        let png = image::RgbaImage::from_pixel(2, 1, image::Rgba([1, 2, 3, 255]));
        png.save(source.join("test.png"))?;
        Operation::Pack {
            source,
            output: image.clone(),
            level: 0,
        }
        .run(&tools, &stop, &mut |_| {})?;
        let mut tree = browse(&tools, &image, &stop)?;
        let index = tree
            .entries
            .memory
            .iter()
            .position(|e| e.path.as_ref() == "test.png")
            .unwrap();
        let properties = tree.properties(index).unwrap().unwrap();
        assert!(properties.regular && properties.inode.is_some());
        let preview = crate::operations::read_file(
            &tools,
            &image,
            &properties.path,
            &tree.pattern(index).unwrap(),
            properties.size.unwrap(),
            &stop,
        )?;
        assert!(matches!(preview, crate::operations::FilePreview::Image(pixels) if pixels == png));
        for path in ["folder/deep/ok", "*", "i:test"] {
            let index = tree
                .entries
                .memory
                .iter()
                .position(|e| e.path.as_ref() == path)
                .unwrap();
            let preview = crate::operations::read_file(
                &tools,
                &image,
                path,
                &tree.pattern(index).unwrap(),
                path.len() as u64,
                &stop,
            )?;
            assert!(matches!(preview,crate::operations::FilePreview::Text(value) if value == path));
        }
        for path in chosen {
            let index = tree
                .entries
                .memory
                .iter()
                .position(|e| e.path.as_ref() == path)
                .expect("fixture entry");
            tree.update(Action::Select(index));
        }
        tree.update(Action::Search("folder/deep/omit".into()));
        tree.update(Action::Select(tree.row(0).unwrap().unwrap().index));
        tools.patterns = tree.patterns().unwrap();
        Operation::Extract {
            image,
            output: output.clone(),
            pattern: String::new(),
        }
        .run(&tools, &stop, &mut |_| {})?;
        for path in chosen[..6].iter().chain(&["folder/deep/ok"]) {
            assert_eq!(fs::read(output.join(path))?, path.as_bytes());
        }
        for path in unselected {
            assert!(
                !output.join(path).exists(),
                "unexpected extraction of {path}"
            );
        }
        Ok(())
    }
}
