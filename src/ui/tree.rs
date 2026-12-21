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

use crate::operations::FilePreview;
use gpui_kit::{
    ClipboardItem, RenderImage, SharedString,
    component::menu::{ContextMenuExt, PopupMenuItem},
    img,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct FileView {
    stop: Arc<AtomicBool>,
    path: String,
    text: SharedString,
    image: Option<Arc<RenderImage>>,
}

impl Drop for FileView {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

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

    fn view_file(&mut self, index: usize, preview: bool, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        let Some(entry) = self.file_properties(index, cx) else {
            return;
        };
        let l = self.state.language;
        let read = if preview {
            match self.state.file_preview(index) {
                Ok(Some(read)) => Some(read),
                Ok(None) => return,
                Err(error) => {
                    self.state
                        .fail(format!("{} ({error})", l.text(Key::TreeReadFailed)));
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        let stop = Arc::new(AtomicBool::new(false));
        let text = if preview {
            l.text(Key::RunningInspect).to_owned()
        } else {
            let bytes = entry
                .size
                .map(|n| format!("{n} B"))
                .unwrap_or_else(|| "—".into());
            let inode = entry
                .inode
                .map(|n| n.to_string())
                .unwrap_or_else(|| "—".into());
            format!(
                "{}  {}\n{}  {}\ninode  {}",
                l.text(Key::TreeSize),
                bytes,
                l.text(Key::TreeMode),
                entry.mode.as_deref().unwrap_or("—"),
                inode
            )
        };
        self.file_view = Some(FileView {
            stop: stop.clone(),
            path: entry.path.escape_debug().to_string(),
            text: text.into(),
            image: None,
        });
        self.notify_browser(cx);
        if let Some(read) = read {
            let task = cx.background_executor().spawn(async move {
                let result = read(&stop).map(|preview| match preview {
                    FilePreview::Text(value) => (value, None),
                    FilePreview::Image(mut pixels) => {
                        // GPUI's texture atlas expects BGRA.
                        for pixel in pixels.pixels_mut() {
                            pixel.0.swap(0, 2);
                        }
                        let image = RenderImage::new([image::Frame::new(pixels)]);
                        (String::new(), Some(Arc::new(image)))
                    }
                });
                (stop, result)
            });
            cx.spawn(async move |weak, cx| {
                let (stop, result) = task.await;
                let _ = weak.update(cx, |gui, cx| {
                    if let Some(view) = &mut gui.file_view
                        && Arc::ptr_eq(&view.stop, &stop)
                    {
                        let (text, image) = result.unwrap_or_else(|e| (e, None));
                        view.text = text.into();
                        view.image = image;
                        gui.notify_browser(cx);
                    }
                });
            })
            .detach();
        }
    }
}
const SIZE_WIDTH: f32 = 100.;
const MODE_WIDTH: f32 = 130.;

impl Gui {
    pub(super) fn tree(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let l = self.state.language;
        if let Some(view) = &self.file_view {
            let header = h_flex()
                .flex_row_dir(cx)
                .p_2()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().child(view.path.clone()))
                .child(
                    Button::new("close-file")
                        .small()
                        .label(l.text(Key::ClosePanel))
                        .on_click(cx.listener(|gui, _, _, cx| {
                            gui.file_view = None;
                            gui.notify_browser(cx);
                        })),
                );
            let body = if let Some(image) = &view.image {
                img(image.clone()).size_full().into_any_element()
            } else {
                div()
                    .size_full()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .p_3()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_sm()
                            .child(view.text.clone()),
                    )
                    .into_any_element()
            };
            return v_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(header)
                .child(div().flex_1().min_h_0().child(body));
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
                selected.paths > 0 || self.state.browser().selection_error.is_some(),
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
                        PopupMenuItem::new(l.text(key))
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |gui, cx| {
                                    if current(gui) {
                                        gui.view_file(index, preview, cx)
                                    }
                                });
                            })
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
