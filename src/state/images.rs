//! Keep the active image in the form. Switching moves the tree without cloning it.
use super::{Field, State};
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
        if self.busy() || !self.can_compare(index) {
            return;
        }
        let other = &self.images[index];
        let compare = self.browser.comparison(
            &other.browser,
            self.field(Field::Image).to_owned(),
            other.path.clone(),
        );
        self.start(crate::locale::Key::CompareImages, true, move |stop, _| {
            compare(stop)
        });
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
        self.start(crate::locale::Key::ContentRunning, true, move |stop, _| {
            crate::operations::compare_content(
                tools,
                source.as_ref(),
                target.as_ref(),
                offset,
                stop,
            )
        });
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
    assert!(s.file_preview(0).is_some());
    assert!(s.set_image_offset("43".into()));
    assert!(!s.browser.is_loaded());
    assert!(s.browser.patterns().unwrap().is_empty());
    assert!(s.file_preview(0).is_none());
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

#[test]
fn comparing_snapshots_keeps_the_active_selection_and_rejects_missing_trees() {
    let mut state = State::new(Some("/old".into()));
    state.browser =
        Browser::parse(br#"{"root":{"type":"directory","inodes":[{"name":"old","type":"file"}]}}"#)
            .unwrap();
    state.browser.update(crate::browser::Action::Select(0));
    state.open_image("/new".into());
    assert!(!state.can_compare(0));
    state.browser = Browser::limited();
    assert!(!state.can_compare(0));
    state.browser = Browser::parse(br#"{"root":{"type":"directory","inodes":[]}}"#).unwrap();
    state.switch_image(0);
    assert!(!state.can_compare(0));
    assert!(state.can_compare(1));
    state.compare_image(1);
    super::tests::wait(&mut state);
    assert!(state.output.contains("Only in first\told"));
    assert_eq!(state.field(Field::Image), "/old");
    assert_eq!(state.browser.patterns().unwrap(), [":old"]);
}
