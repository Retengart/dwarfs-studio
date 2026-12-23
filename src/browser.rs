//! Browse the structured tree, never split a --list listing on newlines.
use crate::locale::{Key, message};
pub(crate) mod budget;
mod compare;
mod parser;
mod query;
mod usage;
pub use query::{literal_query, toolbar_query};
mod storage;
mod unique;
use budget::{Indices, Reservation};
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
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
    matches: Arc<Indices>,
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
            if entry.selectable() && !entry.directory() {
                return Some(next - 1);
            }
        }
    })
}

// Share the exact selection with a space-check worker, even if the UI clears
// it before the worker finishes. Root and range counts are bounded by argv.
#[derive(Debug, Default)]
struct Selection {
    roots: BTreeSet<usize>,
    folders: Vec<std::ops::Range<usize>>,
    totals: SelectionTotals,
    charge: Reservation,
}

#[derive(Debug, Default)]
pub struct Browser {
    pub(crate) image_stamp: Option<crate::operations::ImageStamp>,
    loaded: bool,
    pub over_limit: bool,
    entries: Arc<Rows>,
    expanded: BTreeSet<usize>,
    selected: Arc<Selection>,
    pub selection_error: Option<Key>,
    pub search_failed: bool,
    pub expansion_failed: bool,
    query: String,
    visible: Arc<Indices>,
    matches: Arc<Indices>,
    expansion_charge: Reservation,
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

    pub(crate) fn trim_inactive_view(&mut self) {
        if let Some(visible) = Arc::get_mut(&mut self.visible) {
            visible.trim();
        }
        if let Some(matches) = Arc::get_mut(&mut self.matches) {
            matches.trim();
        }
    }

    pub fn selected_count(&self) -> usize {
        self.selected.roots.len()
    }

    pub fn selection_totals(&self) -> SelectionTotals {
        self.selected.totals
    }

    pub(crate) fn patterns(&self) -> Result<Vec<String>, String> {
        // An oversized bulk selection must never fall back to extracting everything.
        if let Some(error) = self.selection_error {
            return Err(message(error).into());
        }
        if self.over_limit && !self.selected.roots.is_empty() {
            return Err(message(Key::BrowserInvalid).to_owned());
        }
        self.selected
            .roots
            .iter()
            .map(|&i| self.pattern(i))
            .collect()
    }
    /// Replay literal tree selections against the pinned image, including queued jobs.
    pub(crate) fn visit_directories(
        &self,
        patterns: &[String],
        stop: &AtomicBool,
        mut visit: impl FnMut(&std::path::Path) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.over_limit {
            return Err(message(Key::TreeLimit).to_owned());
        }
        let mut roots: BTreeSet<_> = patterns.iter().filter(|p| p.ends_with("/**")).collect();
        let mut end = if patterns.is_empty() {
            self.entries.outline.len()
        } else {
            0
        };
        for (index, row) in self.entries.outline.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                return Err(message(Key::Cancelled).into());
            }
            if !row.directory() {
                continue;
            }
            if !roots.is_empty() && roots.remove(&self.pattern(index)?) {
                end = end.max(self.entries.subtree_end(index));
            }
            if index < end {
                visit(std::path::Path::new(&*self.entries.get(index)?.path))?;
            } else if roots.is_empty() {
                break;
            }
        }
        if !roots.is_empty() {
            return Err(message(Key::ComparisonChanged).into());
        }
        Ok(())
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
        Ok(Self::literal_pattern(&entry.path, entry.directory))
    }

    pub(crate) fn literal_pattern(path: &str, directory: bool) -> String {
        // Leading ':' prevents 'i:' in a filename enabling case-insensitive matching.
        let mut glob = String::from(":");
        for c in path.chars() {
            if matches!(c, '\\' | '*' | '?' | '[' | ']' | '{' | '}') {
                glob.push('\\');
            }
            glob.push(c);
        }
        if directory {
            glob.push_str("/**");
        }
        glob
    }

    fn refresh(&mut self) -> Result<(), String> {
        let mut visible = Indices::new(self.entries.budget());
        let mut depth = 0;
        for (i, entry) in self.entries.outline.iter().enumerate() {
            if entry.depth > depth {
                continue;
            }
            depth = entry.depth + u8::from(self.expanded.contains(&i));
            visible.push(i)?;
        }
        self.visible = Arc::new(visible);
        Ok(())
    }

    fn checked(&self, i: usize) -> bool {
        let folders = &self.selected.folders;
        self.selected.roots.contains(&i)
            || folders
                .get(folders.partition_point(|range| range.end <= i))
                .is_some_and(|range| range.contains(&i))
    }

    // Merge the old roots and the requested rows in preorder. Each folder
    // covers one interval, even if a search also lists some of its children.
    // Descend only where an inversion cuts a hole in a covered interval.
    fn revised_selection(&self, hits: &[u32], invert: bool) -> Result<Selection, Key> {
        let rows = &self.entries.outline;
        let mut ordered = Indices::new(self.entries.budget());
        let hits = if hits.is_sorted() {
            hits
        } else {
            ordered.copy_from(hits).map_err(|_| Key::TreeLimit)?;
            ordered.sort_unstable();
            &ordered
        };
        let mut edits = hits
            .iter()
            .map(|&i| i as usize)
            .filter(|&i| rows[i].selectable())
            .peekable();
        let mut old = self.selected.roots.iter().copied().peekable();
        let mut selected = Selection::new(&self.entries);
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
                    .next_if(|&child| {
                        child < end && hits.binary_search_by_key(&child, |&i| i as usize).is_err()
                    })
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
            if rows[i].selectable() && (!invert || (i < old_end) != (i < edit_end)) {
                // Every pattern costs at least 32 bytes. Bound temporary storage
                // by the command budget, counting only the final roots.
                selected.insert(i)?;
            }
            i = end;
        }
        self.fits(&selected.roots)
            .then_some(selected)
            .ok_or(Key::SelectionLimit)
    }

    /// The worker shares only immutable paths. UI selection and expansion stay local.
    pub fn search_job(&self, query: String) -> impl FnOnce() -> Action + Send + use<> {
        self.search_job_with_cancel(query, Arc::new(AtomicBool::new(false)))
    }

    pub fn search_job_with_cancel(
        &self,
        query: String,
        stop: Arc<AtomicBool>,
    ) -> impl FnOnce() -> Action + Send + use<> {
        let entries = self.entries.clone();
        move || {
            // Clearing must not wait on a worker that is still unwinding.
            let result = if query.is_empty() {
                Ok(Indices::new(entries.budget()))
            } else {
                let _scan = entries
                    .search_lock
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                entries.budget().refresh();
                entries.search(&query, &stop)
            };
            let success = result.is_ok() && !stop.load(Ordering::Relaxed);
            let result = SearchResult {
                matches: Arc::new(result.unwrap_or_default()),
                entries,
                query,
            };
            if success {
                Action::ApplySearch(result)
            } else {
                Action::IndexError(result)
            }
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
                if self.entries.outline.get(i).is_some_and(|e| e.directory()) {
                    self.expansion_failed = self.toggle_folder(i).is_err();
                }
            }
            Action::Select(_) | Action::All | Action::Invert => {
                let selection = match action {
                    Action::Select(i) => {
                        if !self
                            .entries
                            .outline
                            .get(i)
                            .is_some_and(|row| row.selectable())
                        {
                            return;
                        }
                        u32::try_from(i)
                            .map_err(|_| Key::TreeLimit)
                            .and_then(|id| self.revised_selection(&[id], self.checked(i)))
                    }
                    _ => self.revised_selection(self.rows(), matches!(action, Action::Invert)),
                };
                match selection {
                    Ok(selected) => {
                        self.selected = Arc::new(selected.recount(&self.entries));
                        self.selection_error = None;
                    }
                    Err(key) => self.selection_error = Some(key),
                }
            }
            Action::Clear => {
                self.selected = Arc::default();
                self.selection_error = None;
            }
        }
    }

    fn toggle_folder(&mut self, i: usize) -> Result<(), String> {
        // Estimate node overhead for sparse expansion marks. If the replacement
        // view cannot fit, both the old rows and the expander must stay intact.
        const MARK: usize = 64;
        let closing = self.expanded.remove(&i);
        if !closing {
            self.expansion_charge.grow(MARK)?;
            self.expanded.insert(i);
        }
        let result = self.refresh();
        match (closing, &result) {
            (true, Ok(())) => self.expansion_charge.release(MARK),
            (true, Err(_)) => {
                self.expanded.insert(i);
            }
            (false, Err(_)) => {
                self.expanded.remove(&i);
                self.expansion_charge.release(MARK);
            }
            (false, Ok(())) => {}
        }
        result
    }

    pub(crate) fn apply_selection(&mut self, change: Self) -> Result<(), String> {
        if !Arc::ptr_eq(&self.entries, &change.entries) {
            return Err(message(Key::ComparisonChanged).into());
        }
        // The worker computes only selection. Leave the live tab's search,
        // scroll/expansion and any in-flight search results intact.
        self.selected = change.selected;
        self.selection_error = None;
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
            let mut selected = Selection::new(&entries);
            entries.visit(|i, row| {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(message(Key::Cancelled).into());
                }
                if !row.directory && row.selectable && paths.remove(row.path.as_bytes()) {
                    selected.insert(i).map_err(|key| message(key).to_owned())?;
                }
                Ok(())
            })?;
            if !paths.is_empty() || selected.roots.is_empty() {
                return Err(message(Key::ComparisonChanged).into());
            }
            let tree = Self {
                loaded: true,
                selected: Arc::new(selected.recount(&entries)),
                entries,
                ..Self::default()
            };
            if !tree.fits(&tree.selected.roots) {
                return Err(message(Key::DiffSelectionLimit).into());
            }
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
            let cost = self.entries.outline[i].cost();
            if cost > 128 * 1024 || cost > budget {
                return false;
            }
            budget -= cost;
        }
        true
    }

    fn rows(&self) -> &[u32] {
        if self.query.is_empty() {
            &self.visible
        } else {
            &self.matches
        }
    }

    pub fn visible_count(&self) -> usize {
        self.rows().len()
    }

    /// Walk the current result order off the UI thread, sharing the charged index.
    /// A reverse page ends just before `start`. Results always follow display order.
    pub fn gallery_job(
        &self,
        start: usize,
        reverse: bool,
        limit: usize,
        photos: bool,
    ) -> impl FnOnce(&AtomicBool) -> Result<Vec<(usize, usize)>, String> + Send + use<> {
        let rows = if self.query.is_empty() {
            self.visible.clone()
        } else {
            self.matches.clone()
        };
        let entries = self.entries.clone();
        move |stop| {
            let mut result = Vec::new();
            let mut cursor = start.min(rows.len());
            while result.len() < limit && !stop.load(Ordering::Relaxed) {
                if reverse {
                    if cursor == 0 {
                        break;
                    }
                    cursor -= 1;
                }
                let Some(&index) = rows.get(cursor) else {
                    break;
                };
                let entry = entries.get(index as usize)?;
                if entry.regular
                    && entry
                        .size
                        .is_some_and(|size| size <= crate::operations::MAX_FILE)
                    && (!photos
                        || entry.path.rsplit_once('.').is_some_and(|(_, ext)| {
                            ["png", "jpg", "jpeg", "webp", "gif"]
                                .iter()
                                .any(|e| ext.eq_ignore_ascii_case(e))
                        }))
                {
                    result.push((cursor, index as usize));
                }
                if !reverse {
                    cursor += 1;
                }
            }
            if reverse {
                result.reverse();
            }
            Ok(result)
        }
    }

    pub fn is_selected(&self, index: usize) -> bool {
        index < self.entries.outline.len() && self.checked(index)
    }
    /// Returns `None` outside the current filtered or expanded view.
    ///
    /// # Errors
    /// Returns the storage error if a visible row cannot be read.
    pub fn row(&self, position: usize) -> Result<Option<Row>, String> {
        let Some(&index) = self.rows().get(position) else {
            return Ok(None);
        };
        let index = index as usize;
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

impl Selection {
    fn new(rows: &Rows) -> Self {
        Self {
            charge: Reservation::new(rows.budget()),
            ..Self::default()
        }
    }

    fn insert(&mut self, index: usize) -> Result<(), Key> {
        if self.roots.len() >= 32768 {
            return Err(Key::SelectionLimit);
        }
        // Estimate both the sparse tree node and its cached directory range.
        if self.roots.len().is_multiple_of(64) {
            self.charge.grow(64 * 64).map_err(|_| Key::TreeLimit)?;
        }
        self.roots.insert(index);
        Ok(())
    }

    fn recount(mut self, rows: &Rows) -> Self {
        // Cache directory ranges so the viewport never walks the tree to
        // resolve inherited marks.
        self.folders = self
            .roots
            .iter()
            .copied()
            .filter(|&i| rows.outline[i].directory())
            .map(|i| i..rows.subtree_end(i))
            .collect();
        for i in selected_entries(&rows.outline, &self.roots, || false) {
            let entry = &rows.outline[i];
            self.totals.paths += 1;
            if entry.regular() {
                self.totals.bytes = self
                    .totals
                    .bytes
                    .and_then(|total| total.checked_add(entry.size()?));
            }
        }
        self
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
    fn folders_only_must_not_report_an_unavailable_tree_as_empty() {
        let stop = AtomicBool::new(false);
        let empty = Browser::parse(br#"{"root":{"type":"directory","inodes":[]}}"#).unwrap();
        let visit = |_: &std::path::Path| panic!("unexpected directory");
        empty.visit_directories(&[], &stop, visit).unwrap();
        assert_eq!(
            Browser::limited().visit_directories(&[], &stop, visit),
            Err(message(Key::TreeLimit).to_owned())
        );
    }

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
        assert_eq!(tree.selection_error, Some(Key::SelectionLimit));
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
        assert_eq!(tree.patterns().unwrap(), [":i:Dir/**", ":empty/**"]);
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
    fn gallery_follows_visible_search_order_and_skips_links_and_oversized_photos() {
        let listing = br#"{"root":{"type":"directory","inodes":[
            {"type":"directory","name":"dir","inodes":[
                {"type":"file","name":"a.JPG","size":50},
                {"type":"link","name":"b.jpg","size":20},
                {"type":"file","name":"c.png","size":8388609},
                {"type":"file","name":"d.txt","size":15},
                {"type":"file","name":"e.webp","size":80}
            ]},
            {"type":"file","name":"f.gif","size":70}
        ]}}"#;
        for budget in [usize::MAX, 0] {
            let mut tree = Browser::parse_with_budget(&listing[..], budget).unwrap();
            let stop = AtomicBool::new(false);
            assert_eq!(
                tree.gallery_job(0, false, 6, true)(&stop).unwrap(),
                [(1, 6)]
            );
            tree.update(Action::Search("type:file sort:size".into()));
            let hits = tree.gallery_job(0, false, 2, true)(&stop).unwrap();
            assert_eq!(hits, [(1, 5), (2, 6)]);
            assert_eq!(
                tree.gallery_job(3, false, 1, true)(&stop).unwrap(),
                [(3, 1)]
            );
            assert_eq!(tree.gallery_job(3, true, 2, true)(&stop).unwrap(), hits);
            assert_eq!(
                tree.gallery_job(4, false, 1, false)(&stop).unwrap(),
                [(4, 4)]
            );
            stop.store(true, Ordering::Relaxed);
            assert!(
                tree.gallery_job(0, false, 6, true)(&stop)
                    .unwrap()
                    .is_empty()
            );
        }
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
        let original = fs::read(source.join("test.png"))?;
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
        // The gallery saves original bytes, never a texture or a re-encoded image.
        // Replacing an image at the same path must invalidate an old preview.
        let path = root.path().join("photo.png");
        let mut export_tools = tools.clone();
        export_tools.selected_image = tree.image_stamp;
        let export = |source: &std::path::Path, output: &std::path::Path| {
            crate::operations::export_file(
                &export_tools,
                source,
                &properties.path,
                &tree.pattern(index).unwrap(),
                properties.size.unwrap(),
                output,
                &stop,
            )
        };
        export(&image, &path)?;
        assert_eq!(fs::read(&path)?, original);
        assert!(export(&image, &path).is_err());
        let copy = root.path().join("copy.dwarfs");
        fs::copy(&image, &copy)?;
        let stale = root.path().join("stale.png");
        assert!(export(&copy, &stale).is_err());
        assert!(!stale.exists());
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
