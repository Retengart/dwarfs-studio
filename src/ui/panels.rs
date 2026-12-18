use super::*;
use crate::operations::DetailSection;
pub(super) const ROW_BATCH: usize = 100;
use gpui_kit::{ClipboardItem, component::progress::Progress};

impl Panel {
    fn title(self) -> Key {
        match self {
            Self::Advanced => Key::SettingsMore,
            Self::Profiles => Key::ProfileManager,
            Self::Queue => Key::Queue,
            Self::Export => Key::SaveReport,
            Self::Preview => Key::PreviewCommand,
            Self::About => Key::AboutStudio,
        }
    }
}

pub(super) fn filtered(output: &str, query: &str) -> SharedString {
    if query.is_empty() {
        return output.to_owned().into();
    }
    let needle = unicase::UniCase::new(query).to_folded_case();
    output
        .lines()
        .filter(|s| unicase::UniCase::new(s).to_folded_case().contains(&needle))
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}

impl Gui {
    pub(super) fn sync_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = filtered(&self.state.output, &self.filter.read(cx).value());
        if shown != self.displayed {
            self.displayed = shown.clone();
            self.detail_rows = ROW_BATCH;
            let text = if matches!(self.state.details, None | Some(DetailSection::Json)) {
                shown
            } else {
                SharedString::default()
            };
            self.output
                .update(cx, |out, cx| out.set_value(text, window, cx));
        }
        cx.notify();
    }
    pub(super) fn panel_view(
        &self,
        panel: Panel,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + 'static {
        let l = self.state.language;
        let s = &self.state;
        let dim = cx.theme().muted_foreground;
        let mut body = v_flex().p_4().gap_3().w_full().min_w_0();
        match panel {
            Panel::Advanced => body = body.child(self.advanced_panel(cx)),
            Panel::Profiles => body = body.child(self.profile_panel(cx)),
            Panel::Queue => {
                if matches!(s.page, Page::Pack | Page::Inspect | Page::Extract) {
                    body = body.child(l.text(Key::QueueAdd));
                    for (i, &action) in s.page.actions().iter().enumerate() {
                        body = body.child(
                            Button::new(("enqueue", i))
                                .outline()
                                .icon(IconName::Plus)
                                .disabled(
                                    self.locked()
                                        || !s.can_run(action)
                                        || (s.page != Page::Pack && self.image_draft(cx)),
                                )
                                .label(action.label_in(l))
                                .on_click(cx.listener(move |g, _, w, cx| {
                                    g.read_settings(w, cx);
                                    if let Err(e) = g.state.enqueue(action) {
                                        g.state.fail(e);
                                        g.log = true;
                                        g.sync_output(w, cx);
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                }
                let count = s.queued().count();
                if count == 0 {
                    body = body.child(div().text_color(dim).child(l.text(Key::EmptyQueue)));
                } else {
                    body = body.child(
                        Button::new("run-queue")
                            .primary()
                            .label(format!("{} ({count})", l.text(Key::QueueRun)))
                            .disabled(self.locked())
                            .on_click(cx.listener(|g, _, w, cx| g.start(w, cx, State::next))),
                    );
                    for (i, title) in s.queued().enumerate() {
                        body = body.child(
                            h_flex()
                                .gap_2()
                                .child(div().min_w_0().flex_1().text_xs().child(title.to_owned()))
                                .child(
                                    Button::new(("dequeue", i))
                                        .ghost()
                                        .small()
                                        .disabled(self.locked())
                                        .tooltip(l.text(Key::Remove))
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(move |g, _, w, cx| {
                                            if !g.state.dequeue(i) {
                                                g.log = true;
                                                g.sync_output(w, cx);
                                            }
                                            cx.notify();
                                        })),
                                ),
                        );
                    }
                }
            }
            Panel::Export => {
                for (i, (kind, title)) in [
                    (Export::Files, l.text(Key::FileList)),
                    (Export::Json, "JSON"),
                    (Export::Raw, l.text(Key::RawMetadata)),
                    (Export::Sha256, s.options.checksum.as_str()),
                ]
                .into_iter()
                .enumerate()
                {
                    body = body.child(
                        Button::new(("export-kind", i))
                            .outline()
                            .label(title.to_owned())
                            .icon(IconName::ArrowDown)
                            .disabled(self.locked() || !self.image_ready(cx))
                            .on_click(cx.listener(move |g, _, w, cx| {
                                g.pick(picker::Target::Report(kind.clone()), w, cx)
                            })),
                    );
                }
            }
            Panel::Preview => {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(dim)
                        .child(l.text(Key::PreviewNote)),
                );
                for &action in s.page.actions() {
                    let preview = s.preview(action).unwrap_or_else(|e| e);
                    body = body
                        .child(
                            div()
                                .text_color(cx.theme().primary)
                                .child(action.label_in(l)),
                        )
                        .child(div().font_family("monospace").text_xs().child(preview));
                }
            }
            Panel::About => {
                body = body
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("DwarFS Studio {}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child("MIT © 2026 Retengart")
                    .child("GPUI Kit 1.0 / GPUI Fast (Apache-2.0)")
                    .when(cfg!(feature = "bundled"), |p| {
                        p.child("DwarFS Universal 0.15.10 (MIT, GPL-3.0)")
                    })
                    .child(
                        div()
                            .text_color(dim)
                            .text_xs()
                            .child("share/doc/dwarfs-studio/THIRD_PARTY_NOTICES.md"),
                    );
            }
        }
        v_flex()
            .w(px(332.))
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .px_4()
                    .h(px(42.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(l.text(panel.title())),
                    )
                    .child(
                        Button::new("close-panel")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip(l.text(Key::ClosePanel))
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.panel = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().overflow_y_scrollbar().child(body))
    }

    pub(super) fn confirm_view(
        &self,
        edit: Edit,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + 'static {
        let l = self.state.language;
        v_flex()
            .w(px(520.))
            .rounded(cx.theme().radius)
            .p_6()
            .gap_4()
            .bg(cx.theme().sidebar)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(l.text(if edit == Edit::Set {
                        Key::ConfirmWrite
                    } else {
                        Key::ConfirmDelete
                    })),
            )
            .child(self.state.field(Field::LocalPath).to_owned())
            .child(self.state.field(Field::Attribute).to_owned())
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("dismiss")
                            .outline()
                            .label(l.text(Key::Cancel))
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.confirm = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("apply")
                            .danger()
                            .label(l.text(Key::Confirm))
                            .on_click(cx.listener(|g, _, w, cx| {
                                if let Some(edit) = g.confirm.take() {
                                    let value = (edit == Edit::Set)
                                        .then(|| g.value.read(cx).value().to_string());
                                    g.start(w, cx, |s| s.edit_attribute(value));
                                }
                            })),
                    ),
            )
    }

    pub(super) fn log_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + 'static {
        let l = self.state.language;
        let h = if self.expanded {
            window.viewport_size().height - px(76.)
        } else {
            px(184.)
        };
        let details = self.state.details.is_some();
        let body_h = h - px(if details { 92. } else { 54. });
        let body = if details && self.state.details != Some(DetailSection::Json) {
            let mut rows = v_flex().w_full();
            for (index, line) in self.displayed.lines().enumerate() {
                if index == self.detail_rows {
                    rows = rows.child(
                        Button::new("more-detail-rows")
                            .small()
                            .outline()
                            .label(l.text(Key::DetailMore))
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.detail_rows += ROW_BATCH;
                                cx.notify();
                            })),
                    );
                    break;
                }
                let (key, value) = line.split_once('\t').unwrap_or(("", line));
                rows = rows.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .py_2()
                        .px_3()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .w(px(250.))
                                .flex_shrink_0()
                                .text_color(cx.theme().muted_foreground)
                                .child(key.to_owned()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .child(value.to_owned()),
                        ),
                );
            }
            if self.displayed.is_empty() {
                rows = rows.child(div().p_3().child(l.text(Key::DetailEmpty)));
            }
            div()
                .h(body_h)
                .bg(cx.theme().background)
                .overflow_y_scrollbar()
                .child(rows)
                .into_any_element()
        } else {
            Textarea::new(&self.output)
                .readonly(true)
                .aria_label(l.text(Key::Output))
                .h(body_h)
                .into_any_element()
        };
        v_flex()
            .h(h)
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .border_t_1()
            .border_color(cx.theme().border)
            .px_3()
            .pb_2()
            .child(
                h_flex()
                    .h(px(42.))
                    .gap_2()
                    .child(
                        Icon::new(if details {
                            IconName::HardDrive
                        } else {
                            IconName::SquareTerminal
                        })
                        .small(),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(if details {
                        l.text(Key::ActionInfo)
                    } else {
                        l.text(Key::Output)
                    }))
                    .child(
                        div().w(px(180.)).child(
                            Input::new(&self.filter)
                                .small()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small())
                                .aria_label(l.text(Key::Filter)),
                        ),
                    )
                    .child(
                        Button::new("copy")
                            .small()
                            .ghost()
                            .icon(IconName::Copy)
                            .tooltip(l.text(Key::Copy))
                            .disabled(self.displayed.is_empty())
                            .on_click(cx.listener(|g, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    g.displayed.to_string(),
                                ))
                            })),
                    )
                    .child(
                        Button::new("clear")
                            .small()
                            .ghost()
                            .icon(IconName::Delete)
                            .tooltip(l.text(Key::Clear))
                            .disabled(self.locked())
                            .on_click(cx.listener(|g, _, w, cx| {
                                g.state.output.clear();
                                g.state.details = None;
                                if g.state.packing.is_none() {
                                    g.state.status = Status::Ready;
                                }
                                g.filter.update(cx, |s, cx| s.set_value("", w, cx));
                                g.sync_output(w, cx);
                            })),
                    )
                    .child(
                        Button::new("expand")
                            .small()
                            .ghost()
                            .icon(if self.expanded {
                                IconName::Minimize
                            } else {
                                IconName::Maximize
                            })
                            .tooltip(l.text(Key::Expand))
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.expanded = !g.expanded;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("close-log")
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .tooltip(l.text(Key::ClosePanel))
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.log = false;
                                g.expanded = false;
                                cx.notify();
                            })),
                    ),
            )
            .when_some(self.state.details, |panel, active| {
                let mut tabs = h_flex()
                    .id("detail-tabs")
                    .overflow_x_scroll()
                    .flex_none()
                    .h(px(38.))
                    .gap_1();
                for (section, title) in [
                    (DetailSection::Overview, l.text(Key::DetailOverview)),
                    (DetailSection::Compression, l.text(Key::DetailCompression)),
                    (DetailSection::Metadata, l.text(Key::DetailMemory)),
                    (DetailSection::Sections, l.text(Key::DetailSections)),
                    (DetailSection::History, l.text(Key::DetailHistory)),
                    (DetailSection::Json, "JSON"),
                ] {
                    tabs = tabs.child(
                        Button::new(("detail-section", section as usize))
                            .small()
                            .label(title)
                            .map(|b| {
                                if active == section {
                                    b.primary()
                                } else {
                                    b.ghost()
                                }
                            })
                            .when(
                                matches!(section, DetailSection::Json | DetailSection::History),
                                |b| b.tooltip(l.text(Key::DetailSensitive)),
                            )
                            .disabled(self.locked())
                            .on_click(cx.listener(move |g, _, w, cx| {
                                if active != section {
                                    g.start(w, cx, |s| s.show_details(section));
                                    g.expanded = true;
                                }
                            })),
                    );
                }
                panel.child(tabs)
            })
            .child(body)
    }

    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let s = &self.state;
        let color = match s.status {
            Status::Failed => cx.theme().danger,
            Status::Done => cx.theme().success,
            _ => cx.theme().muted_foreground,
        };
        h_flex()
            .h(px(33.))
            .px_3()
            .flex_shrink_0()
            .gap_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .text_xs()
            .child(
                Icon::new(if s.status == Status::Failed {
                    IconName::CircleAlert
                } else {
                    IconName::CircleCheck
                })
                .small()
                .text_color(color),
            )
            .child(div().text_color(color).child(if self.picking {
                l.text(Key::RunningPicker)
            } else {
                s.status.label_in(l)
            }))
            .when(s.busy() && (s.packing.is_none() || self.expanded), |row| {
                row.child(
                    div().w(px(120.)).child(
                        Progress::new("progress")
                            .loading(s.percent.is_none())
                            .value(s.percent.unwrap_or_default() as f32),
                    ),
                )
                .when_some(s.percent, |r, n| r.child(format!("{n}%")))
                .when(s.cancellable(), |r| {
                    r.child(
                        Button::new("cancel")
                            .small()
                            .ghost()
                            .label(l.text(Key::Cancel))
                            .disabled(s.status == Status::Cancelling)
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.state.cancel();
                                cx.notify();
                            })),
                    )
                })
            })
            .child(div().flex_1())
            .child(div().text_color(cx.theme().muted_foreground).child(l.text(
                if cfg!(feature = "bundled") {
                    Key::EditionBundled
                } else {
                    Key::EditionSystem
                },
            )))
            .child(
                Button::new("log")
                    .small()
                    .ghost()
                    .icon(IconName::PanelBottom)
                    .label(l.text(Key::LogTab))
                    .disabled(self.confirm.is_some())
                    .on_click(cx.listener(|g, _, _, cx| {
                        g.log = !g.log;
                        g.expanded = false;
                        cx.notify();
                    })),
            )
    }
}
