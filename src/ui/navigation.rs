use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct TreeSearch {
    stop: Arc<AtomicBool>,
    _task: gpui_kit::Task<()>,
}

impl Drop for TreeSearch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Gui {
    pub(super) fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        if !self.tabs.contains(&page) {
            self.tabs.push(page);
        }
        self.clear_file(cx);
        self.state.packing = None;
        self.state.page = page;
        self.extract_tree = false;

        self.panel = None;
        self.expanded = false;
        self.log = false;
        if page == Page::Mount {
            self.state.refresh_mounts();
        }
        cx.notify();
    }
    pub(super) fn toggle(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.confirm.is_none() {
            self.panel = (self.panel != Some(panel)).then_some(panel);
            self.expanded = false;
            cx.notify();
        }
    }
    pub(super) fn set_field(
        &mut self,
        f: Field,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if f == Field::Image {
            self.commit_image(path, window, cx);
            return;
        }
        self.fields[f as usize].update(cx, |input, cx| input.set_value(path.clone(), window, cx));
        self.update_form_field(f, path, window, cx);
        cx.notify();
    }
    pub(super) fn update_form_field(
        &mut self,
        f: Field,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.state.details;
        self.state.set_field(f, path);
        if previous != self.state.details {
            self.sync_output(window, cx);
        }
        if f == Field::Source
            && let Some(image) = self.state.apply_archive_suggestion()
        {
            self.fields[Field::Archive as usize]
                .update(cx, |input, cx| input.set_value(image, window, cx));
        }
    }
    pub(super) fn commit_image(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.page == Page::Inspect {
            self.open_image(path, window, cx);
        } else {
            self.state.open_image(path);
            self.sync_image(window, cx);
        }
    }

    pub(super) fn open_image(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        self.state.open_image(path);
        self.activate_image(window, cx);
    }

    pub(super) fn search_tree(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_file(window, cx);
        // Also stop a synchronous scan that has already passed the debounce.
        self.tree_search = None;
        if self.state.loading_tree() {
            return;
        }
        self.notify_browser(cx);
        if query == self.state.browser().query() && !self.state.browser().search_failed {
            return;
        }
        if query.is_empty() {
            self.state.update_browser(browser::Action::Search(query));
            self.tree_scroll = Default::default();
            self.notify_browser(cx);
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let job = self
            .state
            .browser()
            .search_job_with_cancel(query, stop.clone());
        let executor = cx.background_executor().clone();
        let active = stop.clone();
        let task = cx.spawn_in(window, async move |weak, cx| {
            executor.timer(Duration::from_millis(130)).await;
            let result = executor.spawn(async move { job() }).await;
            let _ = weak.update_in(cx, |gui, window, cx| {
                if active.load(Ordering::Relaxed) {
                    return;
                }
                if matches!(result, browser::Action::ApplySearch(_)) {
                    gui.close_file(window, cx);
                    gui.tree_scroll = Default::default();
                }
                gui.state.update_browser(result);
                gui.notify_browser(cx);
            });
        });
        self.tree_search = Some(TreeSearch { stop, _task: task });
    }

    pub(super) fn reset_tree_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tree_search = None;
        self.tree_revision = self.tree_revision.wrapping_add(1);
        self.close_file(window, cx);
        self.tree_scroll = Default::default();
    }

    pub(super) fn sync_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_output(window, cx);
        for field in [
            Field::Image,
            Field::Destination,
            Field::Pattern,
            Field::Mountpoint,
        ] {
            let value = self.state.field(field);
            if self.fields[field as usize].read(cx).value().as_str() != value {
                self.fields[field as usize].update(cx, |input, cx| {
                    input.set_value(value.to_owned(), window, cx)
                });
            }
        }
        self.sync_settings(window, cx);
        self.search.update(cx, |input, cx| {
            input.set_value(self.state.browser().query().to_owned(), window, cx)
        });
        self.reset_tree_view(window, cx);
    }

    pub(super) fn activate_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_image(window, cx);
        self.navigate(Page::Inspect, window, cx);
    }
    pub(super) fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        if self.image_draft(cx) {
            self.sync_image(window, cx);
        }
        self.go(page, cx);
        if page == Page::Inspect && !self.state.browser().is_loaded() && self.state.has_image() {
            self.load_tree(window, cx);
        }
    }
    pub(super) fn show_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.browser().is_loaded() {
            self.extract_tree = self.state.page == Page::Extract;
            self.log = false;
            cx.notify();
        } else {
            self.load_tree(window, cx);
        }
    }

    pub(super) fn load_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || !self.state.has_image() {
            return;
        }
        self.reset_tree_view(window, cx);
        self.extract_tree = self.state.page == Page::Extract;
        self.start(window, cx, State::load_tree);
        self.log = self.state.status == Status::Failed;
    }
}
