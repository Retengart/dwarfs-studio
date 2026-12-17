//! Widths are logical pixels. COSMIC caps the entire navigation slot at 280.
use super::{App, Msg};
use cosmic::{
    Action, Element, app,
    iced::{self, Length::Fill, Subscription, mouse},
    theme, widget,
};

const GRIP: f32 = 12.;
const DEFAULT: f32 = 184.;
const MIN: f32 = 172.;
const MAX: f32 = 280. - GRIP;

pub(super) struct Sidebar {
    preferred: f32,
    limit: f32,
    dragging: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            preferred: DEFAULT,
            limit: MAX,
            dragging: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Resize {
    Start,
    To(f32),
    End,
    Reset,
}

impl Sidebar {
    pub fn window_resized(&mut self, width: f32) {
        // Keep enough room for the localized form and its action row.
        self.limit = (width - 540.).clamp(MIN, MAX);
    }

    fn width(&self) -> f32 {
        self.preferred.min(self.limit)
    }

    pub fn update(&mut self, event: Resize) {
        match event {
            Resize::Start => self.dragging = true,
            Resize::To(x) if self.dragging => {
                self.preferred = (x - 8. - GRIP / 2.).round().clamp(MIN, self.limit);
            }
            Resize::To(_) => {}
            Resize::End => self.dragging = false,
            Resize::Reset => {
                self.dragging = false;
                self.preferred = DEFAULT;
            }
        }
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        if !self.dragging {
            return Subscription::none();
        }
        iced::event::listen_with(|event, _, _| {
            let resize = match event {
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Resize::To(position.x)
                }
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | iced::Event::Window(iced::window::Event::Unfocused) => Resize::End,
                _ => return None,
            };
            Some(Msg::Resize(resize))
        })
    }
}

impl App {
    pub(super) fn sidebar(&self) -> Element<'_, Action<Msg>> {
        let nav = widget::nav_bar(&self.nav, |id| Action::Cosmic(app::Action::NavBar(id)))
            .window_id_maybe(self.core.main_window_id())
            .on_surface_action(|action| Action::Surface(action.flatten()))
            .into_container()
            .width(self.sidebar.width());

        let dragging = self.sidebar.dragging;
        let grip = widget::container(widget::space().width(3).height(36)).class(
            theme::Container::custom(move |theme| {
                let color = if dragging {
                    theme.cosmic().accent_color()
                } else {
                    theme.cosmic().bg_divider()
                };
                iced::widget::container::Style {
                    background: Some(iced::Background::Color(color.into())),
                    border: iced::Border::default().rounded(2),
                    ..Default::default()
                }
            }),
        );
        let handle =
            iced::widget::mouse_area(widget::container(grip).center_x(GRIP).center_y(Fill))
                .interaction(mouse::Interaction::ResizingHorizontally)
                .on_press(Action::App(Msg::Resize(Resize::Start)))
                .on_double_press(Action::App(Msg::Resize(Resize::Reset)))
                .on_release(Action::App(Msg::Resize(Resize::End)));
        widget::row::with_capacity(2).push(nav).push(handle).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_windows_reserve_form_space_without_forgetting_the_users_width() {
        let mut sidebar = Sidebar::default();
        sidebar.update(Resize::Start);
        sidebar.update(Resize::To(264.));
        sidebar.update(Resize::End);
        let chosen = sidebar.width();
        assert!(chosen > DEFAULT);
        sidebar.window_resized(760.);
        assert!(760. - sidebar.width() >= 540.);
        sidebar.window_resized(1030.);
        assert_eq!(sidebar.width(), chosen);
    }

    #[test]
    fn motion_only_resizes_during_a_drag_and_reset_restores_the_default() {
        let mut sidebar = Sidebar::default();
        sidebar.update(Resize::To(0.));
        assert_eq!(sidebar.width(), DEFAULT);
        sidebar.update(Resize::Start);
        sidebar.update(Resize::To(0.));
        assert_eq!(sidebar.width(), MIN);
        sidebar.update(Resize::To(1024.));
        assert_eq!(sidebar.width(), MAX);
        sidebar.update(Resize::End);
        sidebar.update(Resize::To(0.));
        assert_eq!(sidebar.width(), MAX);
        sidebar.update(Resize::Reset);
        assert_eq!(sidebar.width(), DEFAULT);
    }
}
