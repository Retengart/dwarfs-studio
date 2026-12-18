//! GPUI adapter. State owns validation, job scheduling and all tool execution.
mod labels;
mod packing;
mod panels;
mod picker;
mod settings;
mod sidebar;
#[cfg(test)]
mod tests;
mod tree;
mod view;

use crate::{
    browser, library,
    locale::{Key, Language},
    operations::{self, Export, Inspect},
    state::{Action, Field, Page, State, Status},
};
use gpui_kit::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, Theme, ThemeMode,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rgb,
};
use labels::Label;
use std::{path::PathBuf, process::ExitCode, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Advanced,
    Profiles,
    Queue,
    Export,
    Preview,
    About,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Set,
    Remove,
}

struct Gui {
    state: State,
    library: library::Library,
    settings: settings::Settings,
    language: Entity<sidebar::LanguageSelect>,
    fields: [Entity<InputState>; Field::COUNT],
    value: Entity<InputState>,
    search: Entity<InputState>,
    filter: Entity<InputState>,
    output: Entity<TextareaState>,
    displayed: SharedString,
    detail_rows: usize,
    file_view: Option<tree::FileView>,
    tree_scroll: gpui_kit::UniformListScrollHandle,
    tree_revision: u64,
    tabs: Vec<Page>,
    panel: Option<Panel>,
    log: bool,
    expanded: bool,
    picking: bool,
    confirm: Option<Edit>,
    sidebar_width: gpui_kit::Pixels,
    sidebar_open: bool,
    extract_tree: bool,
    _subscriptions: Vec<Subscription>,
}
const FIELDS: [Field; Field::COUNT] = [
    Field::Source,
    Field::Archive,
    Field::Level,
    Field::Image,
    Field::Destination,
    Field::Pattern,
    Field::Mountpoint,
    Field::LocalPath,
    Field::Attribute,
];

pub fn run() -> ExitCode {
    use gpui_kit::{Bounds, TitlebarOptions, WindowBounds, WindowOptions, size};
    use std::{cell::Cell, rc::Rc};
    let failed = Rc::new(Cell::new(false));
    let failure = failed.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::base::set_popups_beyond_window(false, cx);
            apply_theme(ThemeMode::Dark, cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1120.), px(744.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(780.), px(520.))),
                app_id: Some("io.github.Retengart.DwarfsStudio".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some("DwarFS Studio".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let open =
                gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Gui::new(window, cx)));
            cx.spawn(async move |cx| {
                if let Err(e) = open.await {
                    eprintln!("DwarFS Studio: {e:#}");
                    failure.set(true);
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    if failed.get() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn apply_theme(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        let dark = mode.is_dark();
        let pair = |a, b| rgb(if dark { a } else { b }).into();
        let c = &mut theme.colors;
        c.background = pair(0x1e2023, 0xfafafa);
        c.sidebar = pair(0x141518, 0xf1f1f1);
        c.muted = pair(0x282b30, 0xebebeb);
        c.foreground = pair(0xe0e3e7, 0x191919);
        c.muted_foreground = pair(0xadb3bb, 0x565656);
        c.border = pair(0x42454b, 0xc6c6c6);
        // GPUI Kit uses input for both editable fields and outlined buttons.
        c.input = pair(0x868b93, 0x808080);
        c.primary = pair(0xb0c3d6, 0x202020);
        c.primary_hover = pair(0xc9d8e6, 0x393939);
        c.primary_active = pair(0x94aabe, 0x080808);
        c.primary_foreground = pair(0x12181e, 0xffffff);
        c.accent = pair(0x333e48, 0xdcdcdc);
        c.accent_foreground = c.foreground;
        c.list_active = c.accent;
        c.list_hover = pair(0x282b30, 0xe9e9e9);
        c.table_head = c.muted;
        c.popover = pair(0x202020, 0xffffff);
        c.popover_foreground = c.foreground;
        c.selection = c.primary.opacity(0.24);
        c.switch = pair(0x707070, 0x868686);
        c.button_primary = c.primary;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.button_primary_foreground = c.primary_foreground;
        c.ring = c.primary;
        c.success = c.primary;
        theme.font_family = "Noto Sans".into();
        theme.radius = px(3.);
        theme.radius_lg = theme.radius;
        theme.window_radius = px(0.);
        theme.shadow = false;
    });
}

impl Gui {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut state = State::from_args();
        let library = library::Library::load().unwrap_or_else(|e| {
            state.fail(e.to_string());
            Default::default()
        });
        state.language = library.language().unwrap_or_else(labels::system_language);
        state.restore_queue();
        if library.light {
            apply_theme(ThemeMode::Light, cx);
        }
        let fields = FIELDS.map(|f| {
            cx.new(|cx| InputState::new(window, cx).default_value(state.field(f).to_owned()))
        });
        let value = cx.new(|cx| InputState::new(window, cx));
        let search = cx.new(|cx| InputState::new(window, cx));
        let filter = cx.new(|cx| InputState::new(window, cx));
        let output = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(false));
        let (language, listener) = sidebar::language_select(state.language, window, cx);
        let mut subscriptions = vec![listener];
        for f in FIELDS {
            subscriptions.push(cx.subscribe_in(
                &fields[f as usize],
                window,
                move |gui, field, event, window, cx| {
                    if gui.locked() || f == Field::Level {
                        return;
                    }
                    if f == Field::Image && matches!(event, InputEvent::PressEnter { .. }) {
                        let path = field.read(cx).value().to_string();
                        if !path.trim().is_empty() {
                            gui.commit_image(path, window, cx);
                        }
                    }
                    if matches!(event, InputEvent::Change) {
                        // An edited image path is only a draft until Enter or a successful picker.
                        if f != Field::Image {
                            *gui.state.field_mut(f) = field.read(cx).value().to_string();
                        }
                        cx.notify();
                    }
                },
            ));
        }
        subscriptions.push(
            cx.subscribe_in(&search, window, |gui, field, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    gui.state
                        .browser
                        .update(browser::Action::Search(field.read(cx).value().to_string()));
                    gui.tree_scroll = Default::default();
                    cx.notify();
                }
            }),
        );
        subscriptions.push(
            cx.subscribe_in(&filter, window, |gui, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    gui.sync_output(window, cx);
                }
            }),
        );
        let owner = window.window_handle().window_id();
        let weak = cx.weak_entity();
        subscriptions.push(cx.intercept_keystrokes(move |ev, window, cx| {
            let key = &ev.keystroke;
            if owner != window.window_handle().window_id() {
                return;
            }
            if let Some(gui) = weak.upgrade() {
                gui.update(cx, |g, cx| {
                    if g.picking {
                        return;
                    }
                    if key.key == "escape" {
                        use gpui_kit::Focusable;
                        if g.language
                            .read(cx)
                            .focus_handle(cx)
                            .contains_focused(window, cx)
                        {
                            return;
                        }
                        if g.confirm.take().is_none() && g.file_view.take().is_none() {
                            if g.expanded {
                                g.expanded = false;
                            } else if g.panel.take().is_none() {
                                if g.log {
                                    g.log = false;
                                } else {
                                    g.search.update(cx, |s, cx| s.set_value("", window, cx));
                                    g.state
                                        .browser
                                        .update(browser::Action::Search(String::new()));
                                    g.tree_scroll = Default::default();
                                }
                            }
                        }
                    } else if g.confirm.is_some() {
                        return;
                    } else if key.modifiers.control && key.key == "f" {
                        let target = if g.in_tree()
                            && !g.state.browser.over_limit
                            && !g.expanded
                            && !g.log
                        {
                            &g.search
                        } else {
                            g.log = true;
                            &g.filter
                        };
                        target.update(cx, |s, cx| {
                            s.focus(window, cx);
                            s.select_all(window, cx);
                        });
                    } else if key.modifiers.control && key.key == "o" {
                        g.pick(picker::Target::OpenImage, window, cx);
                    } else {
                        return;
                    }
                    cx.notify();
                    cx.stop_propagation();
                });
            }
        }));
        let page = state.page;
        let mut gui = Self {
            library,
            settings: settings::Settings::new(window, cx),
            language,
            tabs: vec![page],
            log: !state.output.is_empty(),
            state,
            fields,
            value,
            search,
            filter,
            output,
            displayed: SharedString::default(),
            detail_rows: panels::ROW_BATCH,
            file_view: None,
            tree_scroll: Default::default(),
            tree_revision: 0,
            panel: None,
            expanded: false,
            picking: false,
            confirm: None,
            sidebar_width: px(211.),
            sidebar_open: true,
            extract_tree: false,
            _subscriptions: subscriptions,
        };
        gui.sync_output(window, cx);
        if page == Page::Inspect && gui.state.status != Status::Failed {
            gui.load_tree(window, cx);
        }
        gui
    }

    fn in_tree(&self) -> bool {
        self.state.browser.is_loaded()
            && (self.state.page == Page::Inspect
                || (self.state.page == Page::Extract && self.extract_tree))
    }
    fn image_draft(&self, cx: &App) -> bool {
        self.fields[Field::Image as usize].read(cx).value().as_str()
            != self.state.field(Field::Image)
    }
    fn image_ready(&self, cx: &App) -> bool {
        self.state.has_image() && !self.image_draft(cx)
    }
    fn locked(&self) -> bool {
        self.state.busy() || self.picking || self.confirm.is_some()
    }
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        if !self.tabs.contains(&page) {
            self.tabs.push(page);
        }
        self.file_view = None;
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
    fn toggle(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.confirm.is_none() {
            self.panel = (self.panel != Some(panel)).then_some(panel);
            self.expanded = false;
            cx.notify();
        }
    }
    fn set_field(&mut self, f: Field, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if f == Field::Image {
            self.state.select_image(path.clone());
        } else {
            *self.state.field_mut(f) = path.clone();
        }
        self.fields[f as usize].update(cx, |input, cx| input.set_value(path, window, cx));
        cx.notify();
    }
    fn commit_image(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.page == Page::Inspect {
            self.open_image(path, window, cx);
        } else {
            self.state.open_image(path);
            self.sync_image(window, cx);
        }
    }

    fn open_image(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        self.state.open_image(path);
        self.activate_image(window, cx);
    }

    fn reset_tree_view(&mut self) {
        self.tree_revision = self.tree_revision.wrapping_add(1);
        self.file_view = None;
        self.tree_scroll = Default::default();
    }

    fn sync_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            input.set_value(self.state.browser.query().to_owned(), window, cx)
        });
        self.reset_tree_view();
    }

    fn activate_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_image(window, cx);
        self.navigate(Page::Inspect, window, cx);
    }
    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        if self.image_draft(cx) {
            self.sync_image(window, cx);
        }
        self.go(page, cx);
        if page == Page::Inspect && !self.state.browser.is_loaded() && self.state.has_image() {
            self.load_tree(window, cx);
        }
    }
    fn show_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.browser.is_loaded() {
            self.extract_tree = self.state.page == Page::Extract;
            self.log = false;
            cx.notify();
        } else {
            self.load_tree(window, cx);
        }
    }

    fn load_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || !self.state.has_image() {
            return;
        }
        self.reset_tree_view();
        self.extract_tree = self.state.page == Page::Extract;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.start(window, cx, State::load_tree);
        self.log = self.state.status == Status::Failed;
    }
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>, run: impl FnOnce(&mut State)) {
        if self.locked() {
            return;
        }
        self.read_settings(window, cx);
        self.filter.update(cx, |s, cx| s.set_value("", window, cx));
        self.log = true;
        self.expanded = false;
        if self.state.page == Page::Pack {
            let path = self.state.field(Field::Archive);
            let name = State::archive_name(path);
            if name != path {
                self.set_field(Field::Archive, name, window, cx);
            }
        }
        run(&mut self.state);
        if self.state.packing.is_some() {
            self.log = false;
            self.panel = None;
        }
        if self.state.page == Page::Mount {
            let mount = self.state.field(Field::Mountpoint);
            if self.fields[Field::Mountpoint as usize]
                .read(cx)
                .value()
                .as_str()
                != mount
            {
                self.set_field(Field::Mountpoint, mount.to_owned(), window, cx);
            }
        }
        self.sync_output(window, cx);
        if !self.state.busy() {
            return;
        }
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                executor.timer(Duration::from_millis(80)).await;
                let active = weak.update_in(cx, |gui, window, cx| {
                    let status = gui.state.status;
                    let progress = gui.state.percent;
                    let elapsed = gui.state.packing.as_ref().map(|p| p.elapsed.as_secs());
                    if let Some(path) = gui.state.poll()
                        && let Err(e) = gui.library.record(path)
                    {
                        gui.state.output.push_str(&format!("\n{e}"));
                        gui.log = true;
                    }
                    if !gui.state.busy() {
                        let image = gui.state.field(Field::Image);
                        if gui.fields[Field::Image as usize].read(cx).value().as_str() != image {
                            gui.sync_image(window, cx);
                        }
                        if gui.state.page == Page::Mount {
                            gui.state.refresh_mounts();
                        }
                        if gui.state.details.is_some() {
                            gui.expanded = true;
                            gui.log = true;
                        }
                        if gui.state.status == Status::Failed {
                            gui.log = true;
                        }
                    }
                    if elapsed != gui.state.packing.as_ref().map(|p| p.elapsed.as_secs()) {
                        cx.notify();
                    }
                    if status != gui.state.status
                        || progress != gui.state.percent
                        || gui.displayed.as_str() != gui.state.output
                    {
                        gui.sync_output(window, cx);
                    }
                    gui.state.busy()
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }
}
