//! Render just the visible rows; the browser owns selection and filtering.
use super::Gui;
use crate::{browser::Action, locale::Key};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    assets::IconName,
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, uniform_list,
};

mod gallery;
pub(super) use gallery::FileView;
use gpui_kit::{
    ClipboardItem,
    component::menu::{ContextMenuExt, PopupMenuItem},
};

impl Gui {
    fn file_properties(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<crate::browser::Properties> {
        self.state
            .browser()
            .properties(index)
            .unwrap_or_else(|error| {
                self.state.fail(format!(
                    "{} ({error})",
                    self.state.language.text(Key::TreeReadFailed)
                ));
                cx.notify();
                None
            })
    }
}
const SIZE_WIDTH: f32 = 100.;
const MODE_WIDTH: f32 = 130.;

impl Gui {
    pub(super) fn tree(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let l = self.state.language;
        if let Some(view) = &self.file_view {
            return self.gallery_view(view, cx);
        }
        let count = self.state.browser().visible_count();
        let selected = self.state.browser().selection_totals();
        let theme = cx.theme();
        let header = h_flex()
            .flex_row_dir(cx)
            .h(px(32.))
            .flex_shrink_0()
            .px_4()
            .bg(theme.table_head)
            .border_b_1()
            .border_color(theme.border)
            .text_color(theme.muted_foreground)
            .text_xs()
            .child(
                div()
                    .flex_1()
                    .ps(px(28.), cx)
                    .child(format!("{}  ({count})", l.text(Key::TreeName))),
            )
            .child(
                Button::new("gallery")
                    .xsmall()
                    .outline()
                    .label(l.text(Key::Gallery))
                    .disabled(self.locked() || count == 0)
                    .on_click(cx.listener(|g, _, w, cx| {
                        w.blur(cx);
                        g.gallery_page(0, false, true, cx);
                    })),
            )
            .child(div().w(px(76.)).text_right().child(l.text(Key::TreeCount)))
            .child(
                div()
                    .w(px(SIZE_WIDTH))
                    .text_right()
                    .child(l.text(Key::TreeSize)),
            )
            .child(
                div()
                    .w(px(MODE_WIDTH))
                    .text_right()
                    .child(l.text(Key::TreeMode)),
            );
        let footer = h_flex()
            .flex_row_dir(cx)
            .h(px(34.))
            .flex_shrink_0()
            .px_3()
            .border_t_1()
            .border_color(theme.border)
            .gap_3()
            .text_color(theme.muted_foreground)
            .text_xs()
            .when_some(self.state.browser().selection_error, |bar, key| {
                bar.child(l.text(key))
            })
            .child(format!(
                "{}  {}",
                l.text(Key::BrowserSelected),
                selected.paths
            ))
            .when(
                self.state.browser().selected_count() > 0
                    || self.state.browser().selection_error.is_some(),
                |bar| {
                    bar.child(
                        selected
                            .bytes
                            .map_or_else(|| "—".into(), crate::operations::size),
                    )
                    .child(
                        Button::new("clear-selection")
                            .small()
                            .ghost()
                            .label(l.text(Key::BrowserClear))
                            .disabled(self.state.busy())
                            .on_click(
                                cx.listener(|this, _, _, cx| this.tree_action(Action::Clear, cx)),
                            ),
                    )
                },
            );
        let body = uniform_list(
            "image-tree",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|pos| this.tree_row(pos, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.tree_scroll)
        .size_full();
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .vertical_scrollbar(&self.tree_scroll),
            )
            .child(footer)
    }

    pub(super) fn tree_action(&mut self, action: Action, cx: &mut Context<Self>) {
        if !self.state.busy() {
            let selection = matches!(
                action,
                Action::Select(_) | Action::Clear | Action::All | Action::Invert
            );
            self.state.update_browser(action);
            // The cached tree and the extraction form/preview have separate owners.
            self.notify_browser(cx);
            if selection && self.state.page == crate::state::Page::Extract {
                cx.notify();
            }
        }
    }

    fn tree_row(&self, pos: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let row = match self.state.browser().row(pos) {
            Ok(row) => row?,
            Err(error) => {
                let label = self.state.language.text(Key::TreeReadFailed);
                return Some(
                    div()
                        .h(px(30.))
                        .px_4()
                        .truncate()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(format!("{label} ({error})"))
                        .into_any_element(),
                );
            }
        };
        let index = row.index;
        let theme = cx.theme();
        let hover = theme.list_hover;
        let name = row.name.escape_debug().to_string();
        let action = if row.foldable {
            Action::Expand(index)
        } else {
            Action::Select(index)
        };
        let icon = if !row.directory {
            IconName::FileText
        } else if row.expanded {
            IconName::FolderOpen
        } else {
            IconName::Folder
        };
        let twisty = if row.expanded {
            IconName::ChevronDown
        } else if LayoutDirection::global(cx).is_rtl() {
            IconName::ChevronLeft
        } else {
            IconName::ChevronRight
        };
        let check = Checkbox::new(("file-check", index))
            .checked(row.selected)
            .accessibility_label(name.clone())
            .disabled(self.state.busy() || !row.selectable)
            .on_change(
                cx.listener(move |this, _, _, cx| this.tree_action(Action::Select(index), cx)),
            );
        let line = h_flex()
            .flex_row_dir(cx)
            .id(("file-name", index))
            .flex_1()
            .min_w_0()
            .h_full()
            .when(
                !self.state.busy() && (row.foldable || row.selectable),
                |line| {
                    line.cursor_pointer().on_click(
                        cx.listener(move |this, _, _, cx| this.tree_action(action.clone(), cx)),
                    )
                },
            )
            .child(div().flex_shrink_0().w(px((row.depth.min(12) * 15) as f32)))
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .w(px(18.))
                    .flex_shrink_0()
                    .when(row.foldable, |item| {
                        item.child(Icon::new(twisty).small().text_color(theme.muted_foreground))
                    }),
            )
            .child(Icon::new(icon).small().text_color(if row.directory {
                theme.primary
            } else {
                theme.muted_foreground
            }))
            .child(
                div()
                    .flex_1()
                    .ps(px(8.), cx)
                    .min_w_0()
                    .truncate()
                    .child(name),
            )
            .child(
                div()
                    .w(px(76.))
                    .text_right()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if row.directory {
                        row.files.to_string()
                    } else {
                        String::new()
                    }),
            )
            .child(
                div()
                    .w(px(SIZE_WIDTH))
                    .text_right()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        row.size
                            .map(crate::operations::size)
                            .unwrap_or_else(|| "—".into()),
                    ),
            )
            .child(
                div()
                    .w(px(MODE_WIDTH))
                    .text_right()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.muted_foreground)
                    .child(row.mode.as_deref().unwrap_or("—").to_owned()),
            );
        let owner = cx.weak_entity();
        // Indices are stable only within the listing that opened this menu.
        let revision = self.tree_revision;
        let current =
            move |gui: &Gui| gui.tree_revision == revision && gui.in_tree() && !gui.locked();
        let l = self.state.language;
        let busy = self.locked();
        let preview = row.previewable;
        let selectable = row.selectable;
        Some(
            h_flex()
                .flex_row_dir(cx)
                .id(("file-menu", index))
                .w_full()
                .px_4()
                .gap_2()
                .h(px(30.))
                .text_sm()
                .when(row.selected, |r| r.bg(theme.list_active))
                .hover(move |s| s.bg(hover))
                .child(check)
                .child(line)
                .context_menu(move |menu, _, _| {
                    let show = |key, preview| {
                        let owner = owner.clone();
                        PopupMenuItem::new(l.text(key)).disabled(busy).on_click(
                            move |_, window, cx| {
                                window.blur(cx);
                                let _ = owner.update(cx, |gui, cx| {
                                    if current(gui) {
                                        gui.view_file(pos, index, preview, cx)
                                    }
                                });
                            },
                        )
                    };
                    let copy = owner.clone();
                    let select = owner.clone();
                    menu.when(preview, |menu| menu.item(show(Key::FilePreview, true)))
                        .item(show(Key::FileProperties, false))
                        .item(PopupMenuItem::new(l.text(Key::FileCopyPath)).on_click(
                            move |_, _, cx| {
                                let _ = copy.update(cx, |gui, cx| {
                                    if current(gui)
                                        && let Some(entry) = gui.file_properties(index, cx)
                                    {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            entry.path.to_owned(),
                                        ));
                                    }
                                });
                            },
                        ))
                        .when(selectable, |menu| {
                            menu.item(
                                PopupMenuItem::new(l.text(Key::FileToggleSelection))
                                    .disabled(busy)
                                    .on_click(move |_, _, cx| {
                                        let _ = select.update(cx, |gui, cx| {
                                            if current(gui) {
                                                gui.tree_action(Action::Select(index), cx)
                                            }
                                        });
                                    }),
                            )
                        })
                })
                .into_any_element(),
        )
    }
}
