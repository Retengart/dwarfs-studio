//! COSMIC application lifecycle and message routing.
mod labels;
mod picker;
mod sidebar;
#[cfg(test)]
mod tests;
mod view;
use crate::locale::Language;
use crate::operations::Export;
use crate::state::{Action, Field, Page, State, Status};
use cosmic::{
    Core, app, executor,
    iced::{self, Size, Subscription},
    prelude::*,
    widget::{icon, nav_bar},
};
use labels::Label;
use std::time::Duration;

fn filter_id() -> iced::id::Id {
    iced::id::Id::new("output-filter")
}

struct App {
    core: Core,
    nav: nav_bar::Model,
    sidebar: sidebar::Sidebar,
    state: State,
    value: String,
    confirm: Option<Edit>,
    filter: String,
    expanded: bool,
    report: usize,
    picker: Option<picker::Target>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Set,
    Remove,
}
#[derive(Clone, Debug)]
enum Msg {
    Language(usize),
    Theme,
    Resize(sidebar::Resize),
    Input(Field, String),
    Value(String),
    Browse(Field),
    Selected(Result<Option<String>, String>),
    Run(Action),

    Confirm(Edit),
    Dismiss,
    Apply,
    Cancel,
    Tick,
    Filter(String),
    Copy,
    Expand,
    Report(usize),
    Save,
    Clear,
}

fn navigation(lang: Language, current: Page) -> nav_bar::Model {
    let mut nav = nav_bar::Model::default();
    for (i, p) in Page::ALL.into_iter().enumerate() {
        let symbol = match p {
            Page::Pack => "package-x-generic-symbolic",
            Page::Inspect => "system-search-symbolic",
            Page::Extract => "folder-download-symbolic",
            Page::Mount => "drive-harddisk-symbolic",
            Page::Attributes => "document-properties-symbolic",
        };
        nav.insert()
            .text(p.label_in(lang))
            .icon(icon::from_name(symbol).size(18))
            .data(p);
        if current == p {
            nav.activate_position(i as u16);
        }
    }
    nav
}

impl cosmic::Application for App {
    type Executor = executor::Default;
    type Message = Msg;
    type Flags = ();
    const APP_ID: &'static str = "io.github.Retengart.DwarfsStudio";
    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }
    fn init(core: Core, _: ()) -> (Self, app::Task<Msg>) {
        let mut state = State::from_args();
        state.language = labels::system_language();
        let nav = navigation(state.language, state.page);
        let mut app = Self {
            core,
            nav,
            sidebar: sidebar::Sidebar::default(),
            state,
            value: String::new(),
            confirm: None,
            filter: String::new(),
            expanded: false,
            report: 0,
            picker: None,
        };
        app.set_header_title("DwarFS Studio".into());
        let task = app
            .core
            .main_window_id()
            .map_or_else(app::Task::none, |id| {
                app.set_window_title("DwarFS Studio".into(), id)
            });
        (app, task)
    }
    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav)
    }
    fn nav_bar(&self) -> Element<'_, cosmic::Action<Msg>> {
        self.sidebar()
    }
    fn on_window_resize(&mut self, id: iced::window::Id, width: f32, _height: f32) {
        if self.core.main_window_id() == Some(id) {
            self.sidebar
                .window_resized(width / self.core.scale_factor());
        }
    }
    fn on_nav_select(&mut self, id: nav_bar::Id) -> app::Task<Msg> {
        if !self.state.busy()
            && self.confirm.is_none()
            && self.picker.is_none()
            && let Some(&page) = self.nav.data::<Page>(id)
        {
            self.nav.activate(id);
            if page != self.state.page {
                self.state.output.clear();
                self.state.status = Status::Ready;
                self.filter.clear();
            }
            self.state.page = page;
            self.expanded = false;
        }
        app::Task::none()
    }
    fn header_end(&self) -> Vec<Element<'_, Msg>> {
        self.preferences()
    }
    fn view(&self) -> Element<'_, Msg> {
        self.content()
    }
    fn dialog(&self) -> Option<Element<'_, Msg>> {
        self.confirm.map(|edit| self.confirmation(edit))
    }
    fn on_search(&mut self) -> app::Task<Msg> {
        if self.state.output.is_empty() || self.state.busy() || self.confirm.is_some() {
            return app::Task::none();
        }
        self.expanded = true;
        cosmic::widget::text_input::focus(filter_id())
    }
    fn on_escape(&mut self) -> app::Task<Msg> {
        self.sidebar.update(sidebar::Resize::End);
        if self.confirm.take().is_none() {
            self.expanded = false;
            self.filter.clear();
        }
        app::Task::none()
    }
    fn subscription(&self) -> Subscription<Msg> {
        let drag = self.sidebar.subscription();
        if self.state.busy() {
            Subscription::batch([
                drag,
                iced::time::every(Duration::from_millis(80)).map(|_| Msg::Tick),
            ])
        } else {
            drag
        }
    }
    fn update(&mut self, msg: Msg) -> app::Task<Msg> {
        if self.picker.is_some() && !matches!(msg, Msg::Selected(_)) {
            return app::Task::none();
        }
        if self.confirm.is_some() && !matches!(msg, Msg::Dismiss | Msg::Apply) {
            return app::Task::none();
        }
        let s = &mut self.state;
        match msg {
            Msg::Resize(event) => self.sidebar.update(event),
            Msg::Theme => {
                return cosmic::command::set_theme(palette(!cosmic::theme::is_dark()));
            }
            Msg::Language(i) => {
                if let Some(&lang) = Language::ALL.get(i) {
                    s.language = lang;
                    self.nav = navigation(lang, s.page);
                }
            }
            Msg::Filter(query) => self.filter = query,
            Msg::Copy => return iced::clipboard::write(self.filtered().into_owned()),
            Msg::Expand => self.expanded = !self.expanded,
            Msg::Tick => {
                s.poll();
            }
            Msg::Cancel => s.cancel(),
            _ if s.busy() => {}
            Msg::Report(index) => self.report = index,
            Msg::Save => {
                let kind = match self.report {
                    1 => Export::Json,
                    2 => Export::Sha256,
                    _ => Export::Files,
                };
                return self.choose(picker::Target::Report(kind));
            }
            Msg::Selected(result) => {
                if let Some(target) = self.picker.take() {
                    match result {
                        Ok(Some(path)) => {
                            self.filter.clear();
                            match target {
                                picker::Target::Field(f) => {
                                    *s.field_mut(f) = path;
                                    s.status = Status::Ready;
                                    s.output.clear();
                                }
                                picker::Target::Report(kind) => s.export(kind, path),
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            self.filter.clear();
                            s.fail(error);
                        }
                    }
                }
            }
            Msg::Clear => {
                s.output.clear();
                s.status = Status::Ready;
                self.filter.clear();
                self.expanded = false;
            }
            Msg::Input(f, v) => *s.field_mut(f) = v,
            Msg::Value(v) => self.value = v,
            Msg::Browse(f) => return self.choose(picker::Target::Field(f)),
            Msg::Run(a) => {
                self.filter.clear();
                s.run(a);
            }
            Msg::Confirm(edit) => self.confirm = Some(edit),
            Msg::Dismiss => self.confirm = None,
            Msg::Apply => {
                if let Some(edit) = self.confirm.take() {
                    self.filter.clear();
                    s.edit_attribute((edit == Edit::Set).then(|| self.value.clone()));
                }
            }
        }
        app::Task::none()
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    app::run::<App>(
        app::Settings::default()
            // On X11 a transparent surface uses depth 32. The software fallback
            // needs a 24-bit visual, including on headless X servers.
            .transparent(std::env::var_os("WAYLAND_DISPLAY").is_some())
            .default_icon_theme("Adwaita")
            .theme(palette(
                cosmic::theme::system_preference().theme_type.is_dark(),
            ))
            .size(Size::new(1030., 710.))
            .size_limits(
                iced::advanced::layout::Limits::NONE
                    .min_width(760.)
                    .min_height(490.),
            ),
        (),
    )?;
    Ok(())
}

fn palette(dark: bool) -> cosmic::Theme {
    use cosmic::cosmic_theme::{ThemeBuilder, palette::Srgb};
    let builder = if dark {
        ThemeBuilder::dark().accent(Srgb::new(0.36, 0.86, 0.77))
    } else {
        ThemeBuilder::light().accent(Srgb::new(0.0, 0.42, 0.40))
    };
    cosmic::Theme::custom(builder.build().into())
}
