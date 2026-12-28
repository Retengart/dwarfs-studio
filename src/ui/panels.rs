use super::*;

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

impl Gui {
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
                                .label(labels::operation_label(s, action))
                                .on_click(cx.listener(move |g, _, w, cx| {
                                    g.edit_queue(w, cx, |s| s.enqueue_async(action));
                                })),
                        );
                    }
                }
                for (id, label, pack) in [
                    ("batch-pack", Key::BatchPack, true),
                    ("batch-verify", Key::BatchVerify, false),
                ] {
                    body = body.child(
                        Button::new(id)
                            .outline()
                            .disabled(self.locked() || (pack && s.options().recompress))
                            .label(l.text(label))
                            .tooltip(l.text(label))
                            .on_click(cx.listener(move |g, _, w, cx| g.pick_batch(pack, w, cx))),
                    );
                }
                body = body.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_sm()
                                .child(l.text(Key::QueueNotify)),
                        )
                        .child(
                            gpui_kit::component::switch::Switch::new("queue-notify")
                                .checked(self.queue_notify)
                                .on_change(cx.listener(|g, v: &bool, _, cx| {
                                    g.queue_notify = *v;
                                    cx.notify();
                                })),
                        ),
                );
                if let Some(summary) = s.queue_summary() {
                    body = body.child(div().text_sm().child(summary));
                }
                body = body.child(
                    Button::new("reload-queue")
                        .outline()
                        .disabled(self.locked())
                        .label(l.text(Key::RefreshList))
                        .on_click(
                            cx.listener(|g, _, w, cx| g.edit_queue(w, cx, State::reload_queue)),
                        ),
                );
                if let Some(title) = s.unfinished_job()
                    && !s.busy()
                {
                    body = body
                        .child(l.text(Key::QueueUnfinished))
                        .child(div().text_xs().child(title.to_owned()));
                    for (id, label, retry) in [
                        ("retry-job", Key::QueueRetry, true),
                        ("forget-job", Key::Remove, false),
                    ] {
                        body = body.child(
                            Button::new(id)
                                .outline()
                                .disabled(self.locked())
                                .label(l.text(label))
                                .on_click(cx.listener(move |g, _, w, cx| {
                                    g.edit_queue(w, cx, |state| state.resolve_unfinished(retry));
                                })),
                        );
                    }
                }
                if s.queue_needs_reduction() {
                    body = body.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().danger)
                            .child(l.text(Key::QueueReduce)),
                    );
                }
                let count = s.queued().count();
                if count == 0 && s.unfinished_job().is_none() {
                    body = body.child(div().text_color(dim).child(l.text(Key::EmptyQueue)));
                } else if count > 0 {
                    body = body.child(
                        Button::new("run-queue")
                            .primary()
                            .label(format!("{} ({count})", l.text(Key::QueueRun)))
                            .disabled(
                                self.locked()
                                    || s.unfinished_job().is_some()
                                    || s.queue_needs_reduction(),
                            )
                            .on_click(cx.listener(|g, _, w, cx| g.start(w, cx, State::next))),
                    );
                    for (i, title) in s.queued().enumerate() {
                        body = body.child(
                            h_flex()
                                .flex_row_dir(cx)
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
                                            g.edit_queue(w, cx, |s| s.dequeue_async(i));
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
                    (Export::Sha256, s.options().checksum.as_str()),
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
                body = body.child(
                    Button::new("verify-manifest")
                        .outline()
                        .label(l.text(Key::VerifyManifest))
                        .disabled(self.locked())
                        .on_click(
                            cx.listener(|g, _, w, cx| g.pick(picker::Target::Manifest, w, cx)),
                        ),
                );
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
                                .child(labels::operation_label(s, action)),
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
                    .child(
                        Button::new("diagnostics")
                            .outline()
                            .label(l.text(Key::Diagnostics))
                            .disabled(self.locked())
                            .on_click(cx.listener(|g, _, w, cx| {
                                let gpu = w.gpu_specs().map(|s| {
                                    (
                                        if s.driver_name.is_empty() {
                                            s.device_name
                                        } else {
                                            format!("{} / {}", s.device_name, s.driver_name)
                                        },
                                        s.is_software_emulated,
                                    )
                                });
                                g.panel = None;
                                g.start(w, cx, |state| state.diagnostics(gpu));
                            })),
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
            .border_s(px(1.), cx)
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_row_dir(cx)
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

    pub(super) fn dismiss_confirmation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm.take() == Some(Edit::Recover) {
            self.state.cancel();
            self.sync_output(window, cx);
        }
        cx.notify();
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
                    .child(l.text(match edit {
                        Edit::Unmount => Key::UnmountSelected,
                        Edit::Set => Key::ConfirmWrite,
                        Edit::Remove => Key::ConfirmDelete,
                        Edit::Recover => Key::ImageIntegrityError,
                    })),
            )
            .when(edit == Edit::Unmount, |r| {
                r.child(
                    div().max_h(px(240.)).overflow_y_scrollbar().child(
                        self.state
                            .selected_mounts
                            .keys()
                            .map(|p| format!("{p:?}"))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                )
            })
            .when(edit == Edit::Recover, |r| {
                let paths = [
                    (Key::FieldImage, Field::Image),
                    (Key::ConfirmPath, Field::Destination),
                ];
                r.child(l.text(Key::RecoveryWarning)).child(
                    div()
                        .max_h(px(128.))
                        .overflow_y_scrollbar()
                        .child(v_flex().gap_2().children(paths.map(|(label, field)| {
                            v_flex()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(l.text(label)),
                                )
                                .child(self.state.field(field).escape_debug().to_string())
                        }))),
                )
            })
            .when(matches!(edit, Edit::Set | Edit::Remove), |r| {
                r.child(self.state.field(Field::LocalPath).to_owned())
                    .child(self.state.field(Field::Attribute).to_owned())
            })
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("dismiss")
                            .outline()
                            .label(l.text(Key::Cancel))
                            .on_click(cx.listener(|g, _, w, cx| g.dismiss_confirmation(w, cx))),
                    )
                    .child(
                        Button::new("apply")
                            .danger()
                            .label(l.text(if edit == Edit::Recover {
                                Key::ExtractAnyway
                            } else {
                                Key::Confirm
                            }))
                            .on_click(cx.listener(|g, _, w, cx| match g.confirm.take() {
                                Some(Edit::Recover) => g.start(w, cx, State::recover),
                                Some(Edit::Unmount) => g.start(w, cx, State::unmount_selected),
                                Some(edit @ (Edit::Set | Edit::Remove)) => {
                                    let value = (edit == Edit::Set)
                                        .then(|| g.value.read(cx).value().to_string());
                                    g.start(w, cx, |s| s.edit_attribute(value));
                                }
                                None => {}
                            })),
                    ),
            )
    }
}
