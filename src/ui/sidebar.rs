use super::*;
use gpui_kit::base::InteractiveElementExt;
use gpui_kit::{
    Axis, DragMoveEvent,
    component::resizable::{HandleEdge, resize_handle},
};

use gpui_kit::component::{
    IndexPath,
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
};

#[derive(Clone)]
pub(super) struct LocaleItem(Language);

impl SelectItem for LocaleItem {
    type Value = Language;
    fn title(&self) -> SharedString {
        self.0.text(Key::LanguageName).into()
    }
    fn value(&self) -> &Language {
        &self.0
    }
    fn matches(&self, query: &str) -> bool {
        let q = query.to_lowercase();
        self.0.code().contains(&q.replace('_', "-")) || self.title().to_lowercase().contains(&q)
    }
}

pub(super) type LanguageSelect = SelectState<SearchableVec<LocaleItem>>;

pub(super) fn language_select(
    current: Language,
    window: &mut Window,
    cx: &mut Context<Gui>,
) -> (Entity<LanguageSelect>, Subscription) {
    let mut items = Language::ALL.map(LocaleItem).to_vec();
    items.sort_by_cached_key(|item| item.title().to_lowercase());
    let selected = items
        .iter()
        .position(|item| item.0 == current)
        .map(IndexPath::new);
    let search = items.len() > 6;
    let state = cx.new(|cx| {
        SelectState::new(SearchableVec::new(items), selected, window, cx).searchable(search)
    });
    let listener = cx.subscribe_in(&state, window, |gui, _, event, window, cx| {
        if let SelectEvent::Confirm(Some(language)) = event {
            gui.state.language = *language;
            let code = language.code();
            LayoutDirection::from_locale(code).set_global(cx);
            gui.save_library(window, cx, move |lib| lib.locale = Some(code.to_owned()));
        }
    });
    (state, listener)
}

#[derive(Clone)]
struct SidebarEdge;
impl Render for SidebarEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(super) fn symbol(page: Page) -> IconName {
    match page {
        Page::Pack => IconName::Plus,
        Page::Inspect => IconName::FolderOpen,
        Page::Extract => IconName::ArrowDown,
        Page::Mount => IconName::HardDrive,
        Page::Attributes => IconName::Settings2,
    }
}
pub(super) fn section(label: &'static str, cx: &App) -> impl IntoElement + 'static {
    div()
        .px_3()
        .pb_1()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(label.to_uppercase())
}
impl Gui {
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let theme = cx.theme();
        let accent = theme.primary;
        let dim = theme.muted_foreground;
        let hover = theme.border;
        let mut rail = v_flex()
            .relative()
            .flex_shrink_0()
            .h_full()
            .w(self.sidebar_width)
            .bg(theme.sidebar)
            .border_e(px(1.), cx)
            .border_color(hover)
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .h(px(50.))
                    .px_4()
                    .gap_2()
                    .child(
                        Icon::new(IconName::GalleryVerticalEnd)
                            .with_size(px(20.))
                            .text_color(accent),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .truncate()
                            .child("DwarFS Studio"),
                    ),
            );
        let mut nav = v_flex()
            .px_2()
            .pt_4()
            .gap_1()
            .child(section(l.text(Key::Workspace), cx));
        for page in Page::ALL {
            let active = self.state.page == page;
            nav = nav.child(
                h_flex()
                    .flex_row_dir(cx)
                    .id(("nav", page as usize))
                    .h(px(33.))
                    .px_3()
                    .gap_3()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .when(active, |row| {
                        row.bg(accent.opacity(0.12)).text_color(accent)
                    })
                    .when(!active, |row| row.hover(move |s| s.bg(hover.opacity(0.65))))
                    .child(
                        Icon::new(symbol(page))
                            .with_size(px(16.))
                            .text_color(if active { accent } else { dim }),
                    )
                    .child(div().flex_1().truncate().child(page.label_in(l)))
                    .on_click(cx.listener(move |gui, _, w, cx| gui.navigate(page, w, cx))),
            );
        }
        nav = nav
            .child(div().h_5())
            .child(section(l.text(Key::Tools), cx));
        for (i, (panel, name, icon)) in [
            (Panel::Queue, Key::Queue, IconName::Inbox),
            (Panel::Profiles, Key::Profiles, IconName::Settings),
            (Panel::About, Key::AboutStudio, IconName::Info),
        ]
        .into_iter()
        .enumerate()
        {
            nav = nav.child(
                h_flex()
                    .flex_row_dir(cx)
                    .id(("side", i))
                    .h(px(32.))
                    .gap_3()
                    .px_3()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover.opacity(0.65)))
                    .when(self.panel == Some(panel), |row| {
                        row.bg(accent.opacity(0.12)).text_color(accent)
                    })
                    .child(Icon::new(icon).with_size(px(16.)).text_color(dim))
                    .child(div().flex_1().truncate().child(l.text(name)))
                    .when(panel == Panel::Queue, |row| {
                        let waiting = self.state.queued().len();
                        let count = if self.state.unfinished_job().is_some() && !self.state.busy() {
                            format!("! {waiting}")
                        } else {
                            waiting.to_string()
                        };
                        row.child(div().text_xs().text_color(dim).child(count))
                    })
                    .on_click(cx.listener(move |gui, _, _, cx| gui.toggle(panel, cx))),
            );
        }
        rail = rail
            .child(div().flex_1().min_h_0().overflow_y_scrollbar().child(nav))
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .px_2()
                    .gap_1()
                    .h(px(46.))
                    .border_t_1()
                    .border_color(hover)
                    .child(
                        div().min_w_0().flex_1().child(
                            Select::new(&self.language)
                                .small()
                                .w_full()
                                .menu_width(px(232.))
                                .search_placeholder(l.text(Key::Language))
                                .menu_max_h(px(260.))
                                .accessibility_label(l.text(Key::Language)),
                        ),
                    )
                    .child(
                        Button::new("theme")
                            .small()
                            .ghost()
                            .tooltip(l.text(if theme.is_dark() {
                                Key::ThemeLight
                            } else {
                                Key::ThemeDark
                            }))
                            .icon(if theme.is_dark() {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            })
                            .on_click(cx.listener(|gui, _, window, cx| {
                                let light = cx.theme().is_dark();
                                apply_theme(
                                    if light {
                                        ThemeMode::Light
                                    } else {
                                        ThemeMode::Dark
                                    },
                                    cx,
                                );
                                gui.save_library(window, cx, move |lib| lib.light = light);
                            })),
                    ),
            );
        rail.on_drag_move(cx.listener(|gui, e: &DragMoveEvent<SidebarEdge>, _, cx| {
            let width = if LayoutDirection::global(cx).is_rtl() {
                e.bounds.right() - e.event.position.x
            } else {
                e.event.position.x - e.bounds.left()
            };
            gui.sidebar_width = width.clamp(px(164.), px(315.));
            cx.notify();
        }))
        .child(
            resize_handle("sidebar-edge", Axis::Horizontal)
                .inside(if LayoutDirection::global(cx).is_rtl() {
                    HandleEdge::Leading
                } else {
                    HandleEdge::Trailing
                })
                .on_drag(SidebarEdge, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_double_click(cx.listener(|gui, _, _, cx| {
                    gui.sidebar_width = px(211.);
                    cx.notify();
                })),
        )
    }
    pub(super) fn tabs(
        &self,
        width: gpui_kit::Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + 'static {
        let l = self.state.language;
        let theme = cx.theme();
        let dim = theme.muted_foreground;
        let mut tabs = h_flex()
            .flex_row_dir(cx)
            .h(px(TAB_HEIGHT))
            .flex_shrink_0()
            .bg(theme.sidebar)
            .border_b_1()
            .border_color(theme.border)
            .child(
                div().px_2().child(
                    Button::new("side-toggle")
                        .small()
                        .ghost()
                        .icon(if LayoutDirection::global(cx).is_rtl() {
                            IconName::PanelRight
                        } else {
                            IconName::PanelLeft
                        })
                        .tooltip(l.text(Key::HideSidebar))
                        .on_click(cx.listener(|g, _, _, cx| {
                            g.sidebar_open = !g.sidebar_open;
                            cx.notify();
                        })),
                ),
            );
        // Preserve the active title when close buttons would leave only ellipses.
        let compact = width < px(90. + 152. * self.tabs.len() as f32);
        for &page in &self.tabs {
            let active = page == self.state.page;
            if compact && !active {
                tabs = tabs.child(
                    div().px_1().child(
                        Button::new(("compact-tab", page as usize))
                            .ghost()
                            .icon(symbol(page))
                            .tooltip(page.label_in(l))
                            .disabled(self.locked())
                            .on_click(cx.listener(move |gui, _, w, cx| gui.navigate(page, w, cx))),
                    ),
                );
                continue;
            }
            tabs = tabs.child(
                h_flex()
                    .flex_row_dir(cx)
                    .id(("tab", page as usize))
                    .min_w_0()
                    .h_full()
                    .gap_2()
                    .px_3()
                    .cursor_pointer()
                    .bg(if active {
                        theme.background
                    } else {
                        theme.sidebar
                    })
                    .border_t_2()
                    .border_color(if active { theme.primary } else { theme.sidebar })
                    .text_color(if active { theme.foreground } else { dim })
                    .child(Icon::new(symbol(page)).small())
                    .child(div().min_w_0().truncate().child(page.label_in(l)))
                    .on_click(cx.listener(move |g, _, w, cx| g.navigate(page, w, cx)))
                    .when(self.tabs.len() > 1, |tab| {
                        tab.child(
                            Button::new(("close-tab", page as usize))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .disabled(self.locked())
                                .on_click(cx.listener(move |g, _, w, cx| {
                                    cx.stop_propagation();
                                    if g.locked() || g.tabs.len() < 2 {
                                        return;
                                    }
                                    g.tabs.retain(|p| *p != page);
                                    if g.state.page == page {
                                        g.navigate(*g.tabs.last().unwrap(), w, cx);
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        tabs.child(div().flex_1()).child(
            div().px_2().child(
                Button::new("open")
                    .small()
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .tooltip(format!("{}  Ctrl+O", l.text(Key::OpenImage)))
                    .disabled(self.locked())
                    .on_click(cx.listener(|g, _, w, cx| {
                        g.pick(picker::Target::OpenImage, w, cx);
                    })),
            ),
        )
    }
}

#[test]
fn language_search_uses_native_names_and_codes() {
    let item = LocaleItem(Language::Russian);
    assert!(item.matches("РУС"));
    assert!(item.matches("RU"));
    assert!(!item.matches("de"));
    assert_eq!(*item.value(), Language::Russian);
    for language in Language::ALL {
        let item = LocaleItem(language);
        assert!(item.matches(&language.code().replace('-', "_")));
        assert!(item.matches(&item.title()));
    }
}

impl Gui {
    pub(super) fn image_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let mut row = h_flex()
            .flex_row_dir(cx)
            .id("images")
            .h(px(IMAGE_TAB_HEIGHT))
            .overflow_x_scroll()
            .flex_none()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border);
        for (i, (path, active)) in self.state.images().enumerate() {
            let title = std::path::Path::new(path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(self.state.language.text(Key::OpenImage));
            row = row.child(
                h_flex()
                    .flex_row_dir(cx)
                    .flex_none()
                    .child(
                        Button::new(("image-tab", i))
                            .small()
                            .max_w(px(210.))
                            .label(title.to_owned())
                            .tooltip(path.to_owned())
                            .disabled(self.locked())
                            .map(|b| if active { b.outline() } else { b.ghost() })
                            .on_click(cx.listener(move |gui, _, w, cx| {
                                gui.state.switch_image(i);
                                gui.activate_image(w, cx);
                            })),
                    )
                    .when(
                        self.state.page == Page::Inspect && self.state.can_compare(i),
                        |row| {
                            row.child(
                                Button::new(("compare-image", i))
                                    .xsmall()
                                    .ghost()
                                    .label("⇄")
                                    .tooltip(self.state.language.text(Key::CompareImages))
                                    .disabled(self.locked() || !self.image_ready(cx))
                                    .on_click(cx.listener(move |gui, _, w, cx| {
                                        gui.start(w, cx, |state| state.compare_image(i));
                                    })),
                            )
                            .child(
                                Button::new(("compare-links", i))
                                    .xsmall()
                                    .ghost()
                                    .label("↗")
                                    .tooltip(self.state.language.text(Key::CompareLinks))
                                    .disabled(self.locked() || !self.image_ready(cx))
                                    .on_click(cx.listener(move |gui, _, w, cx| {
                                        gui.start(w, cx, |state| state.compare_metadata(i, true))
                                    })),
                            )
                        },
                    )
                    .when(self.state.page == Page::Inspect && !active, |row| {
                        row.child(
                            Button::new(("compare-content", i))
                                .xsmall()
                                .ghost()
                                .label("SHA-256")
                                .tooltip(self.state.language.text(Key::ContentImages))
                                .disabled(self.locked() || !self.image_ready(cx))
                                .on_click(cx.listener(move |gui, _, w, cx| {
                                    gui.start(w, cx, |state| state.compare_image_content(i));
                                })),
                        )
                    })
                    .child(
                        Button::new(("close-image", i))
                            .xsmall()
                            .ghost()
                            .icon(IconName::Close)
                            .disabled(self.locked())
                            .on_click(cx.listener(move |gui, _, w, cx| {
                                gui.state.close_image(i);
                                gui.activate_image(w, cx);
                            })),
                    ),
            );
        }
        row
    }
}
