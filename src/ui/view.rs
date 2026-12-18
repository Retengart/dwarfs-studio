use super::*;
use gpui_kit::{ExternalPaths, component::switch::Switch};

impl Gui {
    fn field(&self, f: Field, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let label = match f {
            Field::Source if self.state.options.recompress => l.text(Key::FieldImage),
            Field::Destination if !self.state.options.archive.is_empty() => {
                l.text(Key::ArchiveTarget)
            }
            _ => f.label_in(l),
        };
        let icon = match f {
            Field::Source | Field::Destination | Field::Mountpoint => IconName::Folder,
            Field::Image | Field::Archive => IconName::HardDrive,
            Field::Pattern => IconName::Search,
            _ => IconName::File,
        };
        let disabled = self.locked();
        let input = Input::new(&self.fields[f as usize])
            .prefix(
                Icon::new(icon)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .aria_label(label)
            .cleanable(true)
            .disabled(disabled);
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().font_weight(FontWeight::MEDIUM).child(label))
                    .when(f == Field::Image && self.image_draft(cx), |r| {
                        r.child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(l.text(Key::ImageDraft)),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(input))
                    .when(f.has_picker(), |row| {
                        row.child(
                            Button::new(("browse", f as usize))
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label(l.text(
                                    if f == Field::Image && self.state.page == Page::Inspect {
                                        Key::OpenImage
                                    } else {
                                        Key::Browse
                                    },
                                ))
                                .disabled(disabled)
                                .on_click(cx.listener(move |gui, _, w, cx| {
                                    gui.pick(picker::Target::Field(f), w, cx)
                                })),
                        )
                    }),
            )
    }

    fn compression(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let mut row = h_flex().gap_1().w_full();
        for n in 0..=9usize {
            let selected = self.state.field(Field::Level) == n.to_string();
            row = row.child(
                Button::new(("level", n))
                    .label(n.to_string())
                    .aria_selected(selected)
                    .map(|b| if selected { b.primary() } else { b.outline() })
                    .flex_1()
                    .disabled(self.locked())
                    .on_click(cx.listener(move |gui, _, _, cx| {
                        *gui.state.field_mut(Field::Level) = n.to_string();
                        cx.notify();
                    })),
            );
        }
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_2()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(Field::Level.label_in(l)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(l.text(Key::CompressionHint)),
                    ),
            )
            .child(row)
            .child(
                h_flex()
                    .map(|row| {
                        if compact {
                            row.pt_2()
                        } else {
                            row.mt_3().py_3()
                        }
                    })
                    .gap_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        Icon::new(IconName::EyeOff)
                            .text_color(cx.theme().primary)
                            .with_size(px(18.)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(l.text(Key::Privacy)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(l.text(Key::PrivacyHelp)),
                            ),
                    )
                    .child(
                        Switch::new("privacy")
                            .checked(self.state.options.privacy)
                            .disabled(self.locked())
                            .on_change(cx.listener(|g, v: &bool, _, cx| {
                                g.state.options.privacy = *v;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn run_button(
        &self,
        a: Action,
        primary: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + 'static {
        let l = self.state.language;
        let label = match a {
            Action::Extract if self.state.browser.selected_count() > 0 => {
                l.text(Key::TreeExtract).to_owned()
            }
            _ => a.label_in(l).to_owned(),
        };
        Button::new(format!("run-{a:?}"))
            .label(label)
            .map(|b| {
                if primary {
                    b.primary().icon(sidebar::symbol(self.state.page))
                } else {
                    b.outline()
                }
            })
            .when(a == Action::Inspect(Inspect::Sha256), |b| {
                b.tooltip(self.state.options.checksum.to_uppercase())
            })
            .disabled(
                self.locked()
                    || !self.state.can_run(a)
                    || (matches!(a, Action::Inspect(_) | Action::Mount | Action::Extract)
                        && self.image_draft(cx)),
            )
            .on_click(cx.listener(move |g, _, w, cx| g.start(w, cx, |s| s.run(a))))
    }

    fn actions(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let page = self.state.page;
        let mut row = h_flex().flex_wrap().gap_2().pt_1();
        for (i, &action) in page.actions().iter().enumerate() {
            row = row.child(self.run_button(action, i == 0, cx));
        }
        match page {
            Page::Attributes => {
                let valid = operations::valid_attribute_name(self.state.field(Field::Attribute))
                    && !self.state.field(Field::LocalPath).is_empty();
                for (id, key, edit) in [
                    ("write", Key::Write, Edit::Set),
                    ("remove", Key::Remove, Edit::Remove),
                ] {
                    row = row.child(
                        Button::new(id)
                            .label(l.text(key))
                            .map(|b| {
                                if edit == Edit::Set {
                                    b.outline()
                                } else {
                                    b.danger()
                                }
                            })
                            .disabled(!valid || self.locked())
                            .on_click(cx.listener(move |g, _, _, cx| {
                                if !g.locked() {
                                    g.confirm = Some(edit);
                                    cx.notify();
                                }
                            })),
                    );
                }
            }
            Page::Pack | Page::Extract => {
                row = row.child(
                    Button::new("space")
                        .ghost()
                        .label(l.text(Key::SpaceCheck))
                        .disabled(self.locked() || (page == Page::Extract && !self.image_ready(cx)))
                        .on_click(cx.listener(|g, _, w, cx| g.start(w, cx, State::check_space))),
                );
                if page == Page::Extract {
                    row = row.child(
                        Button::new("load-files")
                            .outline()
                            .label(l.text(Key::TreeLoad))
                            .disabled(self.locked() || !self.image_ready(cx))
                            .on_click(cx.listener(|g, _, w, cx| g.show_tree(w, cx))),
                    );
                }
            }
            Page::Inspect | Page::Mount => {}
        }
        row
    }

    fn form(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let s = &self.state;
        let l = s.language;
        let p = s.page;
        let dim = cx.theme().muted_foreground;
        let mut form = v_flex()
            .w_full()
            .max_w(px(760.))
            .map(|v| {
                if compact {
                    v.px_3().py_2().gap(px(5.))
                } else {
                    v.gap_4().p_6()
                }
            })
            .child(
                v_flex()
                    .gap_1()
                    .when(!compact, |h| h.pb_2())
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(if compact { 19. } else { 23. }))
                            .child(labels::heading(p, l)),
                    )
                    .child(div().text_color(dim).child(labels::hint(p, l))),
            );
        for &f in p.fields() {
            if f == Field::Level {
                form = form.child(self.compression(compact, cx));
            } else {
                form = form.child(self.field(f, cx));
            }
        }
        if p == Page::Attributes {
            form = form.child(
                v_flex()
                    .gap_2()
                    .child(l.text(Key::Value))
                    .child(Input::new(&self.value).disabled(self.locked())),
            );
        }
        if p == Page::Extract && s.browser.selected_count() > 0 {
            form = form.child(div().text_color(cx.theme().primary).child(format!(
                "{}: {}. {}",
                l.text(Key::BrowserSelected),
                s.browser.selected_count(),
                l.text(Key::TreePriority)
            )));
        }
        form = form.child(self.actions(cx));
        if p == Page::Mount {
            form = form.child(
                h_flex().gap_2().child(l.text(Key::MountedList)).child(
                    Button::new("refresh")
                        .ghost()
                        .small()
                        .icon(IconName::RefreshCw)
                        .tooltip(l.text(Key::RefreshList))
                        .disabled(self.locked())
                        .on_click(cx.listener(|g, _, _, cx| {
                            g.state.refresh_mounts();
                            cx.notify();
                        })),
                ),
            );
            if s.mounts.is_empty() {
                form = form.child(div().text_color(dim).child(l.text(Key::NoMounts)));
            }
            for (i, (path, source)) in s.mounts.iter().enumerate() {
                let mount = path.clone();
                let open = path.clone();
                form = form.child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new(("open-mount", i))
                                .ghost()
                                .small()
                                .icon(IconName::FolderOpen)
                                .tooltip(l.text(Key::OpenMount))
                                .disabled(self.locked())
                                .on_click(cx.listener(move |g, _, w, cx| {
                                    g.start(w, cx, |s| s.open_mount(open.clone()));
                                })),
                        )
                        .child(
                            Button::new(("mount", i))
                                .outline()
                                .disabled(self.locked())
                                .label(format!("{source} → {path}"))
                                .on_click(cx.listener(move |g, _, w, cx| {
                                    g.set_field(Field::Mountpoint, mount.clone(), w, cx)
                                })),
                        ),
                );
            }
        }
        div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(v_flex().items_center().child(form))
    }

    fn explorer(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let extract = self.state.page == Page::Extract;
        let mut area = v_flex().flex_1().min_h_0().min_w_0();
        let top = h_flex()
            .gap_2()
            .p_3()
            .flex_shrink_0()
            .child(
                Icon::new(IconName::HardDrive)
                    .small()
                    .text_color(cx.theme().primary),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.state.field(Field::Image).to_owned()),
            )
            .child(
                div().w(px(215.)).child(
                    Input::new(&self.search)
                        .small()
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small())
                        .aria_label(l.text(Key::BrowserSearch))
                        .disabled(self.state.browser.over_limit),
                ),
            )
            .child(
                Button::new("reload")
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip(l.text(Key::RefreshList))
                    .disabled(self.locked())
                    .on_click(cx.listener(|g, _, w, cx| g.load_tree(w, cx))),
            );
        let loaded = self.state.browser.is_loaded();
        if loaded {
            area = area.child(top);
            if self.state.browser.over_limit {
                area = area.child(div().flex_1().p_3().child(l.text(Key::TreeLimit)));
            } else {
                area = area.child(self.tree(cx));
            }
        } else {
            area = area
                .child(div().p_3().child(self.field(Field::Image, cx)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .px_4()
                        .child(
                            Icon::new(IconName::FolderOpen)
                                .with_size(px(32.))
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(div().font_weight(FontWeight::MEDIUM).child(l.text(
                            if self.state.busy() {
                                Key::RunningInspect
                            } else {
                                Key::OpenImage
                            },
                        )))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(l.text(Key::HintInspect)),
                        ),
                );
        }
        let mut bottom = h_flex().flex_wrap().p_3().gap_2().flex_shrink_0();
        if extract {
            bottom = bottom.child(
                Button::new("back-form")
                    .primary()
                    .label(l.text(Key::Back))
                    .on_click(cx.listener(|g, _, _, cx| {
                        g.extract_tree = false;
                        cx.notify();
                    })),
            );
        } else {
            for &action in Page::Inspect.actions() {
                bottom = bottom.child(self.run_button(action, false, cx));
            }
            bottom = bottom
                .child(
                    Button::new("export")
                        .outline()
                        .label(l.text(Key::Report))
                        .disabled(self.locked() || !self.image_ready(cx))
                        .on_click(cx.listener(|g, _, _, cx| g.toggle(Panel::Export, cx))),
                )
                .child(div().flex_1())
                .child(
                    Button::new("extract-selection")
                        .primary()
                        .icon(IconName::ArrowDown)
                        .label(l.text(if self.state.browser.selected_count() > 0 {
                            Key::TreeExtract
                        } else {
                            Key::ActionExtract
                        }))
                        .disabled(self.locked() || !self.image_ready(cx))
                        .on_click(cx.listener(|g, _, _, cx| g.go(Page::Extract, cx))),
                );
        }
        area.child(bottom)
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let advanced = self.state.page != Page::Attributes;
        h_flex()
            .px_4()
            .gap_2()
            .h(px(42.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.state.page.tool()),
            )
            .when(advanced, |row| {
                row.child(
                    Button::new("preview")
                        .ghost()
                        .small()
                        .icon(IconName::SquareTerminal)
                        .label(l.text(Key::Command))
                        .on_click(cx.listener(|g, _, _, cx| g.toggle(Panel::Preview, cx))),
                )
                .child(
                    Button::new("advanced")
                        .small()
                        .icon(IconName::Settings2)
                        .label(l.text(Key::Advanced))
                        .map(|b| {
                            if self.panel == Some(Panel::Advanced) {
                                b.primary()
                            } else {
                                b.ghost()
                            }
                        })
                        .on_click(cx.listener(|g, _, _, cx| g.toggle(Panel::Advanced, cx))),
                )
            })
    }
}

impl Render for Gui {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width >= px(865.) + self.sidebar_width;
        let show_sidebar = self.sidebar_open && (self.panel.is_none() || wide);
        let tab_width = window.viewport_size().width
            - if show_sidebar {
                self.sidebar_width
            } else {
                px(0.)
            };
        let mut center = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.tabs(tab_width, cx));
        if !self.expanded {
            if self.state.images().count() > 1 || !self.state.field(Field::Image).is_empty() {
                center = center.child(self.image_tabs(cx));
            }
            let mut work = v_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(self.toolbar(cx));
            let compact = window.viewport_size().height < px(645.);
            if let Some(pack) = &self.state.packing {
                work = work.child(self.pack_view(pack, compact, cx));
            } else if self.state.page == Page::Inspect || self.in_tree() {
                work = work.child(self.explorer(cx));
            } else {
                work = work.child(self.form(compact, cx));
            }
            let mut split = h_flex()
                .flex_1()
                .min_h_0()
                .items_start()
                .child(work.h_full());
            if let Some(panel) = self.panel {
                split = split.child(self.panel_view(panel, cx));
            }
            center = center.child(split);
        }
        if self.log {
            center = center.child(self.log_view(window, cx));
        }
        let mut main = h_flex()
            .flex_1()
            .min_h_0()
            .when(show_sidebar, |row| row.child(self.sidebar(cx)))
            .child(center);
        if let Some(edit) = self.confirm {
            main = h_flex()
                .flex_1()
                .justify_center()
                .child(self.confirm_view(edit, cx));
        }
        v_flex()
            .id("workspace")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(14.))
            .child(main)
            .child(self.status_bar(cx))
            .on_drop(cx.listener(|g, paths: &ExternalPaths, w, cx| {
                if g.locked() {
                    return;
                }
                if let Some(path) = paths.paths().first() {
                    let Some(name) = path.to_str() else {
                        g.state.fail(g.state.language.text(Key::Utf8).into());
                        g.log = true;
                        g.sync_output(w, cx);
                        return;
                    };
                    if path.is_dir() {
                        g.state.options.recompress = false;
                        g.go(Page::Pack, cx);
                        g.set_field(Field::Source, name.into(), w, cx);
                    } else if g.state.page == Page::Pack && g.state.options.recompress {
                        g.set_field(Field::Source, name.into(), w, cx);
                    } else {
                        g.open_image(name.into(), w, cx);
                    }
                }
            }))
    }
}
