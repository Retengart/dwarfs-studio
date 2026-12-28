//! GPUI adapter. State owns validation, job scheduling and all tool execution.
mod explorer;
mod labels;
mod log;
mod navigation;
mod packing;
mod panels;
mod picker;
mod settings;
mod sidebar;
#[cfg(test)]
mod tests;
mod tray;
mod tree;
mod treemap;
mod view;

use crate::{
    browser, library,
    locale::{Key, Language},
    operations::{self, Export, Inspect},
    state::{Action, ComparisonView, Field, Page, State, Status},
};
use gpui_kit::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    base::{LayoutDirection, LogicalStyledExt},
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
    Unmount,
    Set,
    Remove,
    Recover,
}

const TAB_HEIGHT: f32 = 42.;
const IMAGE_TAB_HEIGHT: f32 = 33.;
const STATUS_HEIGHT: f32 = 33.;
// GPUI scrolls from the physical left edge. Reverse only the content so
// overflowing RTL controls stay inside the scrollable range.
fn scrolling_row(id: &'static str, row: gpui_kit::Div, cx: &App) -> impl IntoElement + 'static {
    h_flex()
        .id(id)
        .overflow_x_scroll()
        .flex_none()
        .child(row.flex_row_dir(cx).min_w_full().flex_none())
}
type Save = Box<dyn FnOnce() -> std::io::Result<library::Library> + Send>;

struct Gui {
    state: State,
    library: library::Library,
    settings: settings::Settings,
    language: Entity<sidebar::LanguageSelect>,
    fields: [Entity<InputState>; Field::COUNT],
    value: Entity<InputState>,
    search: Entity<InputState>,
    image_browser: Entity<explorer::ImageBrowser>,
    filter: Entity<InputState>,
    output_panel: Entity<log::OutputPanel>,
    pack_panel: Entity<packing::PackingProgress>,
    sidebar_view: Entity<view::Bar>,
    tab_view: Entity<view::Bar>,
    status_view: Entity<view::Bar>,
    notice: Option<String>,
    close_after_save: bool,
    file_view: Option<tree::FileView>,
    tree_scroll: gpui_kit::UniformListScrollHandle,
    tree_revision: u64,
    tree_search: Option<navigation::TreeSearch>,
    saving: bool,
    saves: std::collections::VecDeque<Save>,
    tabs: Vec<Page>,
    panel: Option<Panel>,
    log: bool,
    expanded: bool,
    lab_open: bool,
    lab_goals: [bool; 5],
    picking: bool,
    queue_notify: bool,
    tray: Option<gpui_kit::Task<()>>,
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
                icon: Some(
                    image::load_from_memory(include_bytes!("../assets/dwarfs.png"))
                        .expect("embedded DwarFS Studio icon")
                        .into_rgba8()
                        .into(),
                ),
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
        use crate::state::Startup;
        let (mut state, startup) = State::from_args();
        let library = library::Library::load().unwrap_or_else(|e| {
            state.fail(e.to_string());
            Default::default()
        });
        state.language = library.language().unwrap_or_else(labels::system_language);
        LayoutDirection::from_locale(state.language.code()).set_global(cx);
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
        let owner = cx.weak_entity();
        let sidebar_view = cx.new(|_| view::Bar::Sidebar(owner.clone()));
        let tab_view = cx.new(|_| view::Bar::Tabs(owner.clone()));
        let status_view = cx.new(|_| view::Bar::Status(owner.clone()));
        let pack_panel = cx.new(|_| packing::PackingProgress(owner.clone()));
        let output_panel =
            cx.new(|cx| log::OutputPanel::new(owner.clone(), filter.clone(), window, cx));
        window.on_window_should_close(cx, move |_, cx| {
            owner
                .update(cx, |gui, _| {
                    gui.close_after_save = gui.saving;
                    !gui.saving
                })
                .unwrap_or(true)
        });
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
                            gui.update_form_field(
                                f,
                                field.read(cx).value().to_string(),
                                window,
                                cx,
                            );
                        }
                        cx.notify();
                    }
                },
            ));
        }
        subscriptions.push(
            cx.subscribe_in(&search, window, |gui, field, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    gui.search_tree(field.read(cx).value().to_string(), window, cx);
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
                    use gpui_kit::Focusable;
                    if g.picking
                        || (matches!(key.key.as_str(), "escape" | "left" | "right" | "f11")
                            && g.language
                                .read(cx)
                                .focus_handle(cx)
                                .contains_focused(window, cx))
                    {
                        return;
                    }
                    if g.confirm.is_none()
                        && g.file_view.is_some()
                        && g.gallery_key(&key.key, window, cx)
                    {
                        cx.stop_propagation();
                        return;
                    }
                    if key.key == "escape" {
                        if g.confirm.is_some() {
                            g.dismiss_confirmation(window, cx);
                        } else {
                            if g.expanded {
                                g.expanded = false;
                            } else if g.panel.take().is_none() {
                                if g.log {
                                    g.log = false;
                                } else {
                                    g.search.update(cx, |s, cx| s.set_value("", window, cx));
                                    g.search_tree(String::new(), window, cx);
                                    g.tree_scroll = Default::default();
                                }
                            }
                        }
                    } else if g.confirm.is_some() {
                        return;
                    } else if key.modifiers.control && key.key == "f" {
                        let target = if g.in_tree()
                            && !g.state.browser().over_limit
                            && !g.expanded
                            && !g.log
                        {
                            &g.search
                        } else {
                            g.log = true;
                            g.update_output(window, cx);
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
        let owner = cx.weak_entity();
        let image_browser = cx.new(|_| explorer::ImageBrowser { owner });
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
            image_browser,
            filter,
            output_panel,
            pack_panel,
            sidebar_view,
            tab_view,
            status_view,
            notice: None,
            close_after_save: false,
            file_view: None,
            tree_scroll: Default::default(),
            tree_revision: 0,
            tree_search: None,
            saving: false,
            saves: Default::default(),
            panel: None,
            expanded: false,
            lab_open: false,
            lab_goals: [false, true, true, true, false],
            picking: false,
            queue_notify: false,
            tray: None,
            confirm: None,
            sidebar_width: px(211.),
            sidebar_open: true,
            extract_tree: false,
            _subscriptions: subscriptions,
        };
        gui.sync_output(window, cx);
        if gui.state.status != Status::Failed {
            match startup {
                Some(Startup::Profile) => {
                    if gui.state.apply_last_profile(&gui.library) {
                        gui.sync_settings(window, cx);
                    } else {
                        gui.toggle(Panel::Profiles, cx);
                    }
                }
                Some(Startup::Compare) => gui.start(window, cx, |s| s.compare_image_content(1)),
                Some(Startup::Analyze) => gui.start(window, cx, State::analyze_source),
                Some(Startup::Verify) => {
                    gui.start(window, cx, |s| s.run(Action::Inspect(Inspect::Verify)))
                }
                Some(Startup::Summary) => {
                    gui.start(window, cx, |s| s.run(Action::Inspect(Inspect::Summary)))
                }
                None if page == Page::Inspect => gui.load_tree(window, cx),
                None if page == Page::Mount => gui.state.refresh_mounts(),
                _ => {}
            }
        }
        gui
    }

    fn in_tree(&self) -> bool {
        self.state.browser().is_loaded()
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
        self.state.busy() || self.saving || self.picking || self.confirm.is_some()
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
        self.watch_job(window, cx);
    }

    fn edit_queue(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut State),
    ) {
        if self.locked() {
            return;
        }
        self.read_settings(window, cx);
        edit(&mut self.state);
        if let Some(error) = self.state.take_queue_error() {
            self.notice = Some(error);
        }
        self.watch_job(window, cx);
        cx.notify();
    }

    fn notify_queue(&self, summary: String, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async move {
            use std::process::{Command, Stdio};
            Command::new("/usr/bin/notify-send")
                .args(["--app-name=DwarFS Studio", "--", "DwarFS Studio", &summary])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        });
        cx.spawn_in(window, async move |this, cx| {
            if !task.await {
                let _ = this.update(cx, |gui, cx| {
                    gui.notice = Some(gui.state.language.text(Key::QueueNotifyFailed).into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn watch_job(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.busy() {
            return;
        }
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                executor.timer(Duration::from_millis(80)).await;
                let active = weak.update_in(cx, |gui, window, cx| {
                    let status = gui.state.status;
                    let editing = gui.state.editing_queue();
                    let applying_selection = gui.state.applying_selection();
                    let loading_tree = gui.state.loading_tree();
                    let queued = gui.state.queued().len();
                    let queue_clock = gui.state.queue_seconds();
                    let progress = gui.state.percent;
                    let elapsed = gui.state.packing.as_ref().map(|p| p.elapsed.as_secs());
                    if let Some(path) = gui.state.poll()
                        && gui.library.remember
                    {
                        gui.schedule_save(
                            window,
                            cx,
                            Box::new(move || library::Library::recording(path)),
                        );
                    }
                    if queue_clock.is_some() && !gui.state.busy() {
                        gui.log = true;
                        if gui.queue_notify
                            && let Some(summary) = gui.state.queue_summary()
                        {
                            gui.notify_queue(summary, window, cx);
                        }
                    }
                    if editing {
                        if !gui.state.busy() {
                            if let Some(error) = gui.state.take_queue_error() {
                                gui.notice = Some(error);
                            }
                            cx.notify();
                        }
                        return gui.state.busy();
                    }
                    if !gui.state.busy() {
                        if loading_tree {
                            gui.reset_tree_view(window, cx);
                            gui.search.update(cx, |input, cx| {
                                input.set_value(gui.state.browser().query().to_owned(), window, cx)
                            });
                            gui.notify_browser(cx);
                        }
                        if applying_selection && gui.state.status == Status::Done {
                            gui.notify_browser(cx);
                        }
                        let image = gui.state.field(Field::Image);
                        if gui.fields[Field::Image as usize].read(cx).value().as_str() != image {
                            gui.sync_image(window, cx);
                        }
                        if gui.state.page == Page::Mount {
                            gui.state.refresh_mounts();
                        }
                        if gui.state.details.is_some()
                            && !matches!(
                                gui.state.details,
                                Some(operations::ReportView::ReadError { .. })
                            )
                        {
                            gui.expanded = true;
                            gui.log = true;
                        }
                        if matches!(gui.state.status, Status::RecoveryRequired(_)) {
                            gui.confirm = Some(Edit::Recover);
                        }
                        if matches!(gui.state.status, Status::Failed | Status::Warnings) {
                            gui.log = true;
                        }
                    }
                    let job_changed = !gui.state.busy()
                        || status != gui.state.status
                        || queued != gui.state.queued().len();
                    let progress_changed = progress != gui.state.percent;
                    if job_changed
                        || queue_clock != gui.state.queue_seconds()
                        || (progress_changed && (gui.state.packing.is_none() || gui.expanded))
                    {
                        cx.notify();
                    }
                    // Refresh secondary counters with the clock while the percentage is stable.
                    if !gui.expanded
                        && gui.state.packing.is_some()
                        && (job_changed
                            || progress_changed
                            || elapsed != gui.state.packing.as_ref().map(|p| p.elapsed.as_secs()))
                    {
                        App::notify(cx, gui.pack_panel.entity_id());
                    }
                    gui.update_output(window, cx);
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
