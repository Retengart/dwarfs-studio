//! Keep the active image in the form. Switching moves the tree without cloning it.
use super::{Field, Key, Report, State};
use crate::operations::compare::Files;
use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};

#[derive(Clone)]
pub(super) struct Snapshot {
    files: Arc<Mutex<Files>>,
    from: String,
    to: String,
    scope: Key,
    stamps: [Option<crate::operations::ImageStamp>; 2],
    offsets: [Option<String>; 2],
}

use crate::browser::Browser;

#[derive(Default)]
pub(super) struct Image {
    path: String,
    destination: String,
    pattern: String,
    mountpoint: String,
    offset: String,
    browser: Browser,
}

impl State {
    /// Returns true if the displayed filesystem changed, including an invalid edit.
    pub fn set_image_offset(&mut self, offset: String) -> bool {
        self.edit_options(|o| o.offset = offset)
    }

    pub fn images(&self) -> impl Iterator<Item = (&str, bool)> {
        self.images.iter().enumerate().map(|(i, image)| {
            if i == self.active {
                (self.field(Field::Image), true)
            } else {
                (image.path.as_str(), false)
            }
        })
    }

    pub fn can_compare(&self, index: usize) -> bool {
        index != self.active
            && self.browser.is_loaded()
            && !self.browser.over_limit
            && self
                .images
                .get(index)
                .is_some_and(|image| image.browser.is_loaded() && !image.browser.over_limit)
    }

    pub fn compare_image(&mut self, index: usize) {
        self.compare_metadata(index, false);
    }

    pub fn compare_metadata(&mut self, index: usize, links_only: bool) {
        if self.busy() || !self.can_compare(index) {
            return;
        }
        let other = &self.images[index];
        let compare = self.browser.comparison(
            &other.browser,
            self.field(Field::Image).to_owned(),
            other.path.clone(),
            links_only,
        );
        self.compare_job(
            other.path.clone(),
            Some(other.offset.clone()),
            if links_only {
                Key::LinksScope
            } else {
                Key::ComparisonScope
            },
            compare,
        );
    }

    pub fn compare_image_content(&mut self, index: usize) {
        if index != self.active
            && let Some(other) = self.images.get(index)
        {
            self.compare_content(other.path.clone(), Some(other.offset.clone()));
        }
    }

    pub fn compare_folder(&mut self, path: String) {
        self.compare_content(path, None);
    }

    fn compare_content(&mut self, target: String, offset: Option<String>) {
        if self.busy() || !self.has_image() || target.is_empty() {
            return;
        }
        let source = self.field(Field::Image).to_owned();
        let tools = self.configured();
        self.compare_job(
            target.clone(),
            offset.clone(),
            Key::ContentScope,
            move |stop| {
                crate::operations::compare_content(
                    tools,
                    source.as_ref(),
                    target.as_ref(),
                    offset,
                    stop,
                )
            },
        );
    }

    fn compare_job(
        &mut self,
        to: String,
        offset: Option<String>,
        scope: Key,
        job: impl FnOnce(&AtomicBool) -> Result<(Report, Files), String> + Send + 'static,
    ) {
        let from = self.field(Field::Image).to_owned();
        let offsets = [Some(self.options.offset.clone()), offset];
        self.comparison = None;
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending_comparison = Some(rx);
        self.start(
            if scope == Key::ContentScope {
                Key::ContentRunning
            } else {
                Key::CompareImages
            },
            true,
            move |stop, _| {
                let (report, files) = job(stop)?;
                for (stamp, path) in files.stamps.iter().zip([&from, &to]) {
                    if let Some(stamp) = stamp {
                        stamp.verify(path.as_ref())?;
                    }
                }
                let _ = tx.send(Snapshot {
                    stamps: files.stamps,
                    files: Arc::new(Mutex::new(files)),
                    from,
                    to,
                    scope,
                    offsets,
                });
                Ok(report)
            },
        );
    }

    pub fn has_comparison(&self) -> bool {
        self.comparison.is_some()
    }

    pub fn filter_comparison(&mut self, filter: Option<u8>, export: Option<(String, bool)>) {
        if self.busy() {
            return;
        }
        let Some(snapshot) = self.comparison.clone() else {
            return;
        };
        let filter = match self.details {
            Some(crate::operations::ReportView::Comparison {
                filter: current, ..
            }) if export.is_some() => current,
            _ => filter,
        };
        let read_only = export.is_none();
        self.comparison_action(move |stop| {
            let mut files = snapshot.files.lock().map_err(|e| e.to_string())?;
            let mut report = files.filtered(
                snapshot.from.as_ref(),
                snapshot.to.as_ref(),
                stop,
                snapshot.scope,
                filter,
            )?;
            if let Some((path, json)) = export {
                let saved = files.export(path.as_ref(), json, stop)?;
                report.output = format!(
                    "{}\t{}\n{}",
                    crate::locale::message(Key::Report),
                    saved.output,
                    report.output
                );
            }
            Ok(report)
        });
        if let Some(job) = &mut self.job {
            job.read_only_comparison = read_only;
        }
    }

    // A follow-up reads the retained database. Keep the report and its controls
    // usable for retries even if the worker fails or the user cancels it.
    fn comparison_action(
        &mut self,
        run: impl FnOnce(&AtomicBool) -> Result<Report, String> + Send + 'static,
    ) {
        let snapshot = self.comparison.take();
        let details = self.details;
        let output = std::mem::take(&mut self.output);
        self.start(Key::CompareImages, true, move |stop, _| run(stop));
        self.comparison = snapshot;
        self.details = details;
        if self.busy() {
            self.output = output;
        } else {
            self.output = format!(
                "{}\t{:?}\n{output}",
                self.language.text(Key::StatusFailed),
                self.output
            );
        }
    }

    fn comparison_index(&self, right: bool) -> Option<usize> {
        let snapshot = self.comparison.as_ref()?;
        let path = if right { &snapshot.to } else { &snapshot.from };
        let Some(crate::operations::ReportView::Comparison { selectable, .. }) = self.details
        else {
            return None;
        };
        if !selectable[usize::from(right)] {
            return None;
        }
        let offset = snapshot.offsets[usize::from(right)].as_ref()?;
        let i = self.images().position(|(name, _)| name == path)?;
        let (tree, current) = if i == self.active {
            (&self.browser, &self.options.offset)
        } else {
            (&self.images[i].browser, &self.images[i].offset)
        };
        let stamp = snapshot.stamps[usize::from(right)]?;
        (current == offset
            && !tree.over_limit
            && (tree.image_stamp == Some(stamp)
                || (!tree.is_loaded() && snapshot.scope == Key::ContentScope)))
            .then_some(i)
    }

    pub fn applying_selection(&self) -> bool {
        self.pending_selection.is_some()
    }

    pub fn can_select_changes(&self, right: bool) -> bool {
        self.comparison_index(right).is_some()
    }

    pub fn select_changes(&mut self, right: bool) {
        if self.busy() {
            return;
        }
        let Some(i) = self.comparison_index(right) else {
            return;
        };
        let Some(snapshot) = self.comparison.clone() else {
            return;
        };
        let tree = if i == self.active {
            &self.browser
        } else {
            &self.images[i].browser
        };
        let select = tree.is_loaded().then(|| tree.change_selection());
        let mut tools = self.configured();
        let (tx, rx) = mpsc::sync_channel(1);
        self.comparison_action(move |stop| {
            let path = if right { &snapshot.to } else { &snapshot.from };
            let stamp = snapshot.stamps[usize::from(right)]
                .ok_or_else(|| crate::locale::message(Key::ComparisonChanged).to_owned())?;
            stamp.verify(path.as_ref())?;
            let paths = snapshot.files.lock().map_err(|e| e.to_string())?.changed(
                right,
                snapshot.scope == Key::ContentScope,
                stop,
            )?;
            let tree = if let Some(select) = select {
                select(paths, stop)?
            } else {
                // Dolphin can start a content comparison before either tab has a tree.
                tools.options.offset = snapshot.offsets[usize::from(right)]
                    .clone()
                    .ok_or_else(|| crate::locale::message(Key::ComparisonChanged).to_owned())?;
                let mut tree = crate::operations::browse(&tools, path.as_ref(), stop)?;
                if tree.over_limit {
                    return Err(crate::locale::message(Key::TreeLimit).to_owned());
                }
                if tree.image_stamp != Some(stamp) {
                    return Err(crate::locale::message(Key::ComparisonChanged).to_owned());
                }
                let selection = tree.change_selection()(paths, stop)?;
                tree.apply_selection(selection)?;
                tree
            };
            let output = format!(
                "{}: {}",
                crate::locale::message(Key::BrowserSelected),
                tree.selected_count()
            );
            stamp.verify(path.as_ref())?;
            tx.send(tree).map_err(|e| e.to_string())?;
            Ok(Report {
                publication: None,
                details: None,
                partial: false,
                output,
            })
        });
        if self.busy() {
            self.pending_selection = Some((right, rx));
        }
    }

    pub(super) fn commit_selection(&mut self, right: bool, change: Browser) -> Result<(), String> {
        let changed = || self.language.text(Key::ComparisonChanged).to_owned();
        let i = self.comparison_index(right).ok_or_else(changed)?;
        let snapshot = self.comparison.as_ref().ok_or_else(changed)?;
        let path = if right { &snapshot.to } else { &snapshot.from };
        snapshot.stamps[usize::from(right)]
            .ok_or_else(changed)?
            .verify(path.as_ref())?;
        let tree = if i == self.active {
            &mut self.browser
        } else {
            &mut self.images[i].browser
        };
        if tree.is_loaded() {
            tree.apply_selection(change)?;
        } else if change.is_loaded() && change.image_stamp == snapshot.stamps[usize::from(right)] {
            *tree = change;
        } else {
            return Err(changed());
        }
        self.switch_image(i);
        self.comparison = None;
        Ok(())
    }

    fn swap_image(&mut self, index: usize) {
        self.clear_image_details();
        use std::mem::swap;
        let image = &mut self.images[index];
        swap(&mut image.path, &mut self.fields[Field::Image as usize]);
        swap(
            &mut image.destination,
            &mut self.fields[Field::Destination as usize],
        );
        swap(
            &mut image.pattern,
            &mut self.fields[Field::Pattern as usize],
        );
        swap(
            &mut image.mountpoint,
            &mut self.fields[Field::Mountpoint as usize],
        );
        swap(&mut image.offset, &mut self.options.offset);
        swap(&mut image.browser, &mut self.browser);
    }

    pub fn switch_image(&mut self, index: usize) {
        if self.busy() || index >= self.images.len() || index == self.active {
            return;
        }
        self.browser.trim_inactive_view();
        self.swap_image(self.active);
        self.active = index;
        self.swap_image(index);
    }

    pub fn open_image(&mut self, path: String) {
        if self.busy() {
            return;
        }
        let existing = self.images().position(|(name, _)| name == path);
        if let Some(index) = existing {
            self.switch_image(index);
        } else {
            if !self.field(Field::Image).is_empty() {
                self.images.push(Image::default());
                self.switch_image(self.images.len() - 1);
            }
            self.select_image(path);
        }
    }

    pub fn close_image(&mut self, index: usize) {
        if self.busy() || index >= self.images.len() {
            return;
        }
        if self.images.len() == 1 {
            self.swap_image(0);
            self.images[0] = Image::default();
            return;
        }
        if self.active == index {
            self.switch_image(if index == 0 { 1 } else { index - 1 });
        }
        self.images.remove(index);
        if index < self.active {
            self.active -= 1;
        }
    }
}

#[test]
fn switching_preserves_search_selection_and_extraction_target() {
    use crate::browser::Action;
    let mut s = State::new(Some("/a/test".into()));
    s.browser = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[{"name":"file","type":"file"}]}}"#,
    )
    .unwrap();
    s.browser.update(Action::Search("fil".into()));
    s.browser.update(Action::Select(0));
    *s.field_mut(Field::Destination) = "/out".into();
    s.options.offset = "42".into();
    s.open_image("/b/test".into());
    assert_eq!(s.browser.selected_count(), 0);
    assert_eq!(s.field(Field::Destination), "");
    assert!(s.options.offset.is_empty());
    s.open_image("/a/test".into());
    assert_eq!(s.images().count(), 2);
    assert_eq!(s.browser.query(), "fil");
    assert_eq!(s.browser.patterns().unwrap(), [":file"]);
    assert_eq!(s.options.offset, "42");
    assert_eq!(s.field(Field::Destination), "/out");
    s.close_image(0);
    assert_eq!(s.field(Field::Image), "/b/test");
    s.close_image(0);
    assert_eq!(s.field(Field::Image), "");
}

#[test]
fn changing_effective_offset_discards_old_selections_and_preview() {
    let mut s = State::new(Some("/a/test".into()));
    assert!(s.set_image_offset("42".into()));
    s.browser = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[{"name":"shared","type":"file","size":12}]}}"#,
    )
    .unwrap();
    s.browser.update(crate::browser::Action::Select(0));
    assert!(!s.set_image_offset(" 042 ".into()));
    assert_eq!(s.browser.selected_count(), 1);
    assert!(s.file_preview(0).unwrap().is_some());
    assert!(s.set_image_offset("43".into()));
    assert!(!s.browser.is_loaded());
    assert!(s.browser.patterns().unwrap().is_empty());
    assert!(s.file_preview(0).unwrap().is_none());
}

#[test]
fn pending_listing_cannot_switch_to_another_image_or_offset() {
    let mut s = State::new(Some("/a/test".into()));
    s.load_tree();
    assert!(s.busy());
    s.select_image("/b/other".into());
    assert_eq!(s.field(Field::Image), "/a/test");
    assert!(!s.set_image_offset("42".into()));
    assert!(s.options.offset.is_empty());
}

#[cfg(test)]
fn stamp_tree(state: &mut State) {
    let metadata = std::fs::metadata(state.field(Field::Image)).unwrap();
    state.browser.image_stamp = Some(crate::operations::ImageStamp::from_metadata(&metadata));
}

#[test]
fn comparing_snapshots_keeps_the_active_selection_and_rejects_missing_trees() {
    let first = tempfile::NamedTempFile::new().unwrap();
    let second = tempfile::NamedTempFile::new().unwrap();
    let mut state = State::new(Some(first.path().to_str().unwrap().into()));
    state.browser =
        Browser::parse(br#"{"root":{"type":"directory","inodes":[{"name":"old","type":"file"}]}}"#)
            .unwrap();
    state.browser.update(crate::browser::Action::Select(0));
    stamp_tree(&mut state);
    state.open_image(second.path().to_str().unwrap().into());
    assert!(!state.can_compare(0));
    state.browser = Browser::limited();
    assert!(!state.can_compare(0));
    state.browser = Browser::parse(br#"{"root":{"type":"directory","inodes":[]}}"#).unwrap();
    stamp_tree(&mut state);
    state.switch_image(0);
    assert!(!state.can_compare(0));
    assert!(state.can_compare(1));
    state.compare_image(1);
    super::tests::wait(&mut state);
    assert!(state.output.contains("Only in first\told"));
    assert!(state.can_select_changes(false));
    assert!(!state.can_select_changes(true));
    assert_eq!(state.field(Field::Image), first.path().to_str().unwrap());
    assert_eq!(state.browser.patterns().unwrap(), [":old"]);
}

#[test]
fn metadata_filters_and_selection_use_the_correct_snapshot_and_side() {
    let first = tempfile::NamedTempFile::new().unwrap();
    let second = tempfile::NamedTempFile::new().unwrap();
    let mut state = State::new(Some(first.path().to_str().unwrap().into()));
    state.browser = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
    {"name":"same","type":"file","size":12},
    {"name":"file","type":"file","size":5,"uid":10,"mtime":13},
    {"name":"link","type":"link","target":"file"}]}}"#,
    )
    .unwrap();
    stamp_tree(&mut state);
    state.open_image(second.path().to_str().unwrap().into());
    state.browser = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
    {"name":"same","type":"file","size":12},
    {"name":"file","type":"file","size":5,"uid":11,"mtime":14},
    {"name":"link","type":"link","target":"same"},
    {"name":"added","type":"file","size":0}]}}"#,
    )
    .unwrap();
    stamp_tree(&mut state);
    state
        .browser
        .update(crate::browser::Action::Search("added".into()));
    state.switch_image(0);
    state.compare_metadata(1, true);
    super::tests::wait(&mut state);
    assert!(state.output.contains("Changed\tlink"));
    assert!(!state.output.contains("Changed\tfile"));
    assert!(
        !state.comparison_text("link"),
        "symlinks have no file data to preview"
    );
    state.compare_image(1);
    super::tests::wait(&mut state);
    assert!(state.output.contains("Changed\tfile"));
    assert!(state.comparison_text("file"));
    assert!(!state.comparison_text("link"));
    state.filter_comparison(Some(0), None);
    super::tests::wait(&mut state);
    assert!(!state.output.contains("Changed\tfile"));
    assert!(state.output.contains("Only in second\tadded"));
    state.select_changes(true);
    super::tests::wait(&mut state);
    assert_eq!(state.field(Field::Image), second.path().to_str().unwrap());
    assert_eq!(state.browser.query(), "added");
    assert_eq!(state.browser.visible_count(), 1);
    assert!(
        !state.has_comparison(),
        "selection must release the temporary comparison database"
    );
    assert_eq!(
        state.browser.patterns().unwrap(),
        [":file", ":link", ":added"]
    );
}

#[cfg(test)]
pub(super) fn compared_images() -> (tempfile::TempDir, State) {
    let dir = tempfile::tempdir().unwrap();
    let mut state = State::new(None);
    for name in ["first", "second"] {
        let path = dir.path().join(name);
        std::fs::write(&path, name).unwrap();
        state.open_image(path.to_str().unwrap().to_owned());
        let json = serde_json::json!({"root":{"type":"directory","inodes":[{"name":name,"type":"file"},{"name":"same","type":"file"}]}});
        state.browser = Browser::parse(json.to_string().as_bytes()).unwrap();
        stamp_tree(&mut state);
        state
            .browser
            .update(crate::browser::Action::Search("same".into()));
        state.browser.update(crate::browser::Action::Select(1));
    }
    state.switch_image(0);
    state.compare_image(1);
    super::tests::wait(&mut state);
    assert!(state.can_select_changes(true));
    (dir, state)
}

#[test]
fn replacing_image_after_comparison_cannot_change_selection_or_switch_tabs() {
    let (dir, mut state) = compared_images();
    let replacement = dir.path().join("replacement");
    std::fs::write(&replacement, "second").unwrap();
    std::fs::rename(replacement, dir.path().join("second")).unwrap();
    state.select_changes(true);
    super::tests::wait(&mut state);
    assert_eq!(state.status, super::Status::Failed);
    assert_eq!(state.active, 0);
    assert_eq!(state.browser.query(), "same");
    assert_eq!(state.images[1].browser.patterns().unwrap(), [":same"]);
    assert!(
        state
            .output
            .contains(state.language.text(Key::ComparisonChanged))
    );
    assert!(state.has_comparison());
    state.images[1].browser.image_stamp = state.browser.image_stamp;
    assert!(!state.can_select_changes(true));
    assert!(state.can_select_changes(false));
}

#[test]
fn cancellation_after_selection_worker_finishes_does_not_replace_view() {
    let (_dir, mut state) = compared_images();
    state.select_changes(true);
    let (right, rx) = state.pending_selection.take().unwrap();
    let change = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    tx.send(change).unwrap();
    state.pending_selection = Some((right, rx));
    state.cancel();
    super::tests::wait(&mut state);
    assert_eq!(state.status, super::Status::Cancelled);
    assert_eq!(state.active, 0);
    assert_eq!(state.images[1].browser.patterns().unwrap(), [":same"]);
    assert!(state.can_select_changes(true));
}

#[test]
fn failed_and_cancelled_exports_preserve_report_controls_for_retry() {
    let (dir, mut state) = compared_images();
    state.filter_comparison(Some(1), None);
    super::tests::wait(&mut state);
    let view = state.details;
    let original = state.output.clone();
    let path = dir.path().join("report.json");
    std::fs::write(&path, b"existing").unwrap();
    state.filter_comparison(None, Some((path.to_str().unwrap().into(), true)));
    super::tests::wait(&mut state);
    assert_eq!(state.status, super::Status::Failed);
    assert_eq!(std::fs::read(path).unwrap(), b"existing");
    assert!(state.output.ends_with(&original));
    assert_eq!(state.details, view);
    assert!(state.can_select_changes(true));
    let out = dir.path().join("new.json");
    let snapshot = state.comparison.clone().unwrap();
    let gate = snapshot.files.lock().unwrap();
    state.filter_comparison(None, Some((out.to_str().unwrap().into(), true)));
    state.cancel();
    drop(gate);
    super::tests::wait(&mut state);
    assert_eq!(state.status, super::Status::Cancelled);
    assert_eq!(state.details, view);
    assert!(state.output.ends_with(&original));
    assert!(!out.exists());
    state.filter_comparison(None, Some((out.to_str().unwrap().into(), true)));
    super::tests::wait(&mut state);
    assert_eq!(state.status, super::Status::Done);
    assert_eq!(state.details, view);
    assert!(out.exists());
}

pub enum ComparisonView {
    Html(String),
    Text(String),
    Renames,
}

impl State {
    pub fn comparison_content(&self) -> bool {
        self.comparison
            .as_ref()
            .is_some_and(|s| s.scope == Key::ContentScope)
    }
    pub fn comparison_text(&self, name: &str) -> bool {
        self.comparison.as_ref().is_some_and(|s| {
            s.offsets[1].is_some()
                && s.files
                    .try_lock()
                    .is_ok_and(|files| files.text_sizes.contains_key(name))
        })
    }
    pub fn comparison_view(&mut self, view: ComparisonView) {
        if self.busy() {
            return;
        }
        let (Some(s), Some(details)) = (self.comparison.clone(), self.details) else {
            return;
        };
        let mut tools = self.configured();
        let read_only = !matches!(view, ComparisonView::Html(_));
        self.comparison_action(move |stop| {
            let files = s.files.lock().map_err(|e| e.to_string())?;
            let mut partial = false;
            let output = match view {
                ComparisonView::Html(dest) => files.html(dest.as_ref(), stop)?.output,
                ComparisonView::Text(name) => {
                    use crate::operations::{FilePreview, read_file};
                    let sizes = files
                        .text_sizes
                        .get(&name)
                        .ok_or_else(|| crate::locale::message(Key::FileUnsupported).to_owned())?;
                    let pattern = Browser::literal_pattern(&name, false);
                    let mut read = |i: usize, image: &str| -> Result<String, String> {
                        tools.options.offset = s.offsets[i].clone().ok_or_else(|| {
                            crate::locale::message(Key::FileUnsupported).to_owned()
                        })?;
                        tools.selected_image = Some(s.stamps[i].ok_or_else(|| {
                            crate::locale::message(Key::ComparisonChanged).to_owned()
                        })?);
                        match read_file(&tools, image.as_ref(), &name, &pattern, sizes[i], stop)? {
                            FilePreview::Text(t) => Ok(t),
                            _ => Err(crate::locale::message(Key::FileUnsupported).into()),
                        }
                    };
                    format!(
                        "{}\t{name}\n{}",
                        crate::locale::message(Key::DiffPath),
                        crate::operations::text_changes(
                            &read(0, &s.from)?,
                            &read(1, &s.to)?,
                            stop
                        )?
                    )
                }
                ComparisonView::Renames if s.scope == Key::ContentScope => {
                    let (result, truncated) = files.renames(stop)?;
                    partial = truncated;
                    result
                }
                ComparisonView::Renames => {
                    return Err(crate::locale::message(Key::FileUnsupported).into());
                }
            };
            Ok(Report {
                output,
                details: Some(details),
                publication: None,
                partial,
            })
        });
        if let Some(job) = &mut self.job {
            job.read_only_comparison = read_only;
        }
    }
}
