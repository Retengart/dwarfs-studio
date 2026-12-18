//! Browse the structured tree, never split a --list listing on newlines.
use crate::locale::{Key, message};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Debug)]
pub enum Action {
    Search(String),
    ApplySearch(SearchResult),
    Expand(usize),
    Select(usize),
    Clear,
}

#[derive(Deserialize)]
struct Listing {
    root: Node,
}

#[derive(Deserialize)]
struct Node {
    #[serde(default)]
    name: String,
    #[serde(rename = "type")]
    kind: String,
    inode: Option<u64>,
    inodes: Option<Vec<Node>>,
    size: Option<u64>,
    modestring: Option<String>,
}

#[derive(Debug, Clone)]
struct Entry {
    path: String,
    depth: usize,
    directory: bool,
    selectable: bool,
    regular: bool,
    inode: Option<u64>,
    size: Option<u64>,
    modestring: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    entries: Arc<Vec<Entry>>,
    query: String,
    matches: Vec<usize>,
}

#[derive(Debug, Default, Clone)]
pub struct Browser {
    loaded: bool,
    pub over_limit: bool,
    entries: Arc<Vec<Entry>>,
    expanded: BTreeSet<usize>,
    selected: BTreeSet<usize>,
    query: String,
    visible: Vec<usize>,
    matches: Vec<usize>,
}

enum TreeError {
    Invalid,
    Limit,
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
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with_budget(bytes, 128 * 1024 * 1024)
    }

    fn parse_with_budget(bytes: &[u8], mut budget: usize) -> Result<Self, String> {
        let invalid = || message(Key::BrowserInvalid).to_owned();
        let listing: Listing = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if listing.root.kind != "directory" {
            return Err(invalid());
        }
        let mut entries = Vec::new();
        match Self::append(
            &mut entries,
            listing.root.inodes.ok_or_else(invalid)?,
            "",
            0,
            &mut budget,
        ) {
            Err(TreeError::Limit) => return Ok(Self::limited()),
            Err(TreeError::Invalid) => return Err(invalid()),
            Ok(_) => {}
        }
        let mut tree = Self {
            loaded: true,
            entries: Arc::new(entries),
            ..Self::default()
        };
        tree.refresh();
        Ok(tree)
    }

    // Limit expansion of shared path prefixes in untrusted images.
    fn append(
        entries: &mut Vec<Entry>,
        nodes: Vec<Node>,
        prefix: &str,
        depth: usize,
        budget: &mut usize,
    ) -> Result<bool, TreeError> {
        let mut any = false;
        for node in nodes {
            let name = node.name;
            if matches!(name.as_str(), "" | "." | "..") || name.contains(['/', '\0', '\u{fffd}']) {
                return Err(TreeError::Invalid);
            }
            let path = format!("{prefix}{name}");
            *budget = budget
                .checked_sub(path.len() + size_of::<Entry>())
                .ok_or(TreeError::Limit)?;
            let i = entries.len();
            let directory = node.kind == "directory";
            let selectable = matches!(node.kind.as_str(), "file" | "link");
            entries.push(Entry {
                path,
                depth,
                directory,
                selectable,
                regular: node.kind == "file",
                inode: node.inode,
                size: node.size,
                modestring: node
                    .modestring
                    .filter(|m| m.len() <= 16 && m.bytes().all(|c| c.is_ascii_graphic())),
            });
            if directory {
                let child_prefix = format!("{}/", entries[i].path);
                // dwarfsextract's pattern mode skips empty directories.
                entries[i].selectable = Self::append(
                    entries,
                    node.inodes.ok_or(TreeError::Invalid)?,
                    &child_prefix,
                    depth + 1,
                    budget,
                )?;
            }
            any |= entries[i].selectable;
        }
        Ok(any)
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    pub(crate) fn patterns(&self) -> Vec<String> {
        self.selected.iter().map(|&i| self.pattern(i)).collect()
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn properties(&self, index: usize) -> Option<Properties<'_>> {
        let entry = self.entries.get(index)?;
        Some(Properties {
            path: &entry.path,
            inode: entry.inode,
            size: entry.size,
            mode: entry.modestring.as_deref(),
            regular: entry.regular,
        })
    }
    pub(crate) fn pattern(&self, index: usize) -> String {
        let entry = &self.entries[index];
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
        glob
    }

    fn refresh(&mut self) {
        self.visible.clear();
        let mut depth = 0;
        for (i, entry) in self.entries.iter().enumerate() {
            if entry.depth > depth {
                continue;
            }
            depth = entry.depth + usize::from(self.expanded.contains(&i));
            self.visible.push(i);
        }
    }

    /// The worker shares only immutable paths. UI selection and expansion stay local.
    pub fn search_job(&self, query: String) -> impl FnOnce() -> Action + Send + use<> {
        let entries = self.entries.clone();
        move || {
            let needle = unicase::UniCase::new(&query).to_folded_case();
            let mut matches = Vec::new();
            if !needle.is_empty() {
                let mut ascii = String::new();
                for (i, entry) in entries.iter().enumerate() {
                    let hit = if entry.path.is_ascii() {
                        ascii.clear();
                        ascii.push_str(&entry.path);
                        ascii.make_ascii_lowercase();
                        ascii.contains(&needle)
                    } else {
                        unicase::UniCase::new(&entry.path)
                            .to_folded_case()
                            .contains(&needle)
                    };
                    if hit {
                        matches.push(i);
                    }
                }
            }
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
            Action::ApplySearch(result) => {
                if Arc::ptr_eq(&self.entries, &result.entries) {
                    self.query = result.query;
                    self.matches = result.matches;
                }
            }
            Action::Expand(i) => {
                if self.entries.get(i).is_some_and(|e| e.directory) {
                    if !self.expanded.remove(&i) {
                        self.expanded.insert(i);
                    }
                    self.refresh();
                }
            }
            Action::Select(i) => {
                if self.entries.get(i).is_some_and(|e| e.selectable) && !self.selected.remove(&i) {
                    self.selected.insert(i);
                }
            }
            Action::Clear => self.selected.clear(),
        }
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
    pub fn row(&self, position: usize) -> Option<Row<'_>> {
        let index = *self.rows().get(position)?;
        let entry = &self.entries[index];
        let searching = !self.query.is_empty();
        Some(Row {
            index,
            name: if searching {
                &entry.path
            } else {
                entry.path.rsplit('/').next()?
            },
            depth: if searching { 0 } else { entry.depth },
            directory: entry.directory,
            expanded: self.expanded.contains(&index),
            foldable: entry.directory
                && !searching
                && self
                    .entries
                    .get(index + 1)
                    .is_some_and(|e| e.depth > entry.depth),
            selectable: entry.selectable,
            selected: self.selected.contains(&index),
            size: entry.size,
            mode: entry.modestring.as_deref(),
        })
    }
}

pub struct Properties<'a> {
    pub path: &'a str,
    pub inode: Option<u64>,
    pub size: Option<u64>,
    pub mode: Option<&'a str>,
    pub regular: bool,
}

/// A borrowed row for the current viewport, keyed by its stable index in the full tree.
pub struct Row<'a> {
    pub index: usize,
    pub name: &'a str,
    pub depth: usize,
    pub directory: bool,
    pub expanded: bool,
    pub foldable: bool,
    pub selectable: bool,
    pub selected: bool,
    pub size: Option<u64>,
    pub mode: Option<&'a str>,
}

#[cfg(test)]
mod tests {
    use super::*;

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
            tree.patterns(),
            [r":i:Dir/x\{a,b\}\[\*\]\?\\file", ":second"]
        );
        tree.update(Action::Search(String::new()));
        tree.update(Action::Expand(0));
        assert_eq!(tree.rows(), [0, 1, 2, 3]);
        tree.update(Action::Clear);
        tree.update(Action::Select(0));
        tree.update(Action::Select(3));
        assert_eq!(tree.patterns(), [":i:Dir/**"]);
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
        assert_eq!(first.row(0).unwrap().name, "ΟΣ");
    }

    #[test]
    fn expanded_paths_can_exhaust_the_tree_budget_without_losing_export() {
        let listing = br#"{"root":{"type":"directory","inodes":[{"name":"a","type":"directory","inodes":[{"name":"b","type":"file"}]}]}}"#;
        let tree = Browser::parse_with_budget(listing, 2 * size_of::<Entry>() + 3).unwrap();
        assert!(tree.is_loaded() && tree.over_limit);
        assert_eq!(tree.visible_count(), 0);
        let invalid = br#"{"root":{"type":"directory","inodes":[{"name":"..","type":"file"}]}}"#;
        assert!(Browser::parse_with_budget(invalid, 0).is_err());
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
        assert_eq!(tree.row(40).unwrap().name, "entry-40");
        tree.update(Action::Search("entry-999".into()));
        assert_eq!(tree.row(0).unwrap().name, "entry-999");
        assert!(tree.row(1).is_none());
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
        let unselected = ["a", "xa", "xb", "test", "i:TEST", "backslash"];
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
            .iter()
            .position(|e| e.path == "test.png")
            .unwrap();
        let properties = tree.properties(index).unwrap();
        assert!(properties.regular && properties.inode.is_some());
        let preview = crate::operations::read_file(
            &tools,
            &image,
            properties.path,
            &tree.pattern(index),
            properties.size.unwrap(),
            &stop,
        )?;
        assert!(matches!(preview, crate::operations::FilePreview::Image(pixels) if pixels == png));
        for path in ["folder/deep/ok", "*", "i:test"] {
            let index = tree.entries.iter().position(|e| e.path == path).unwrap();
            let preview = crate::operations::read_file(
                &tools,
                &image,
                path,
                &tree.pattern(index),
                path.len() as u64,
                &stop,
            )?;
            assert!(matches!(preview,crate::operations::FilePreview::Text(value) if value == path));
        }
        for path in chosen {
            let index = tree
                .entries
                .iter()
                .position(|e| e.path == path)
                .expect("fixture entry");
            tree.update(Action::Select(index));
        }
        tools.patterns = tree.patterns();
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
