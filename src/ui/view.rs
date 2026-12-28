use super::*;
use gpui_kit::StyleRefinement;
use gpui_kit::{ExternalPaths, component::switch::Switch};

impl Gui {
    pub(super) fn field(&self, f: Field, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let label = match f {
            Field::Source if self.state.options().recompress => l.text(Key::FieldImage),
            Field::Destination if !self.state.options().archive.is_empty() => {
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
        let selected = f == Field::Pattern && self.state.browser().selected_count() > 0;
        let disabled = self.locked() || selected;
        let input = Input::new(&self.fields[f as usize])
            .prefix(
                Icon::new(icon)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .aria_label(label)
            .cleanable(!selected)
            .disabled(disabled);
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .flex_row_dir(cx)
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
                    .flex_row_dir(cx)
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
            .when(f == Field::Pattern && !selected, |column| {
                column.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(l.text(
                            if self.state.options().archive.is_empty()
                                && self.state.options().directories_only
                            {
                                Key::ExtractDirectorySelection
                            } else {
                                Key::ExtractPatternHint
                            },
                        )),
                )
            })
    }

    fn compression(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let mut row = h_flex().flex_row_dir(cx).gap_1().w_full();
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
                        gui.state.set_field(Field::Level, n.to_string());
                        cx.notify();
                    })),
            );
        }
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .flex_row_dir(cx)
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
                    )
                    .when(!self.state.options().recompress, |r| {
                        r.child(
                            Button::new("auto-level")
                                .small()
                                .outline()
                                .label(l.text(Key::AutoLevel))
                                .tooltip(l.text(Key::AutoHint))
                                .disabled(
                                    self.locked() || self.state.field(Field::Source).is_empty(),
                                )
                                .on_click(
                                    cx.listener(|g, _, w, cx| g.start(w, cx, State::auto_level)),
                                ),
                        )
                    }),
            )
            .child(row)
            .child(
                h_flex()
                    .flex_row_dir(cx)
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
                            .checked(self.state.options().privacy)
                            .disabled(self.locked())
                            .on_change(cx.listener(|g, v: &bool, _, cx| {
                                g.state.edit_options(|o| o.privacy = *v);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(l.text(Key::VerifyPack)),
                    )
                    .child(
                        Switch::new("verify-pack")
                            .checked(self.state.options().verify_pack)
                            .disabled(self.locked())
                            .on_change(cx.listener(|g, v: &bool, _, cx| {
                                g.state.edit_options(|o| o.verify_pack = *v);
                                cx.notify();
                            })),
                    ),
            )
    }

    pub(super) fn run_button(
        &self,
        a: Action,
        primary: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + 'static {
        Button::new(format!("run-{a:?}"))
            .label(labels::operation_label(&self.state, a))
            .map(|b| {
                if primary {
                    b.primary().icon(sidebar::symbol(self.state.page))
                } else {
                    b.outline()
                }
            })
            .when(a == Action::Inspect(Inspect::Sha256), |b| {
                b.tooltip(self.state.options().checksum.to_uppercase())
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
        let mut row = h_flex().flex_row_dir(cx).flex_wrap().gap_2().pt_1();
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
                        .outline()
                        .label(l.text(Key::SpaceCheck))
                        .disabled(self.locked() || (page == Page::Extract && !self.image_ready(cx)))
                        .on_click(cx.listener(|g, _, w, cx| g.start(w, cx, State::check_space))),
                );
                if page == Page::Pack && !self.state.options().recompress {
                    row = row.child(
                        Button::new("analyze-source")
                            .outline()
                            .label(l.text(Key::ScanSource))
                            .disabled(self.locked() || self.state.field(Field::Source).is_empty())
                            .on_click(
                                cx.listener(|g, _, w, cx| g.start(w, cx, State::analyze_source)),
                            ),
                    );
                }
                if page == Page::Pack
                    && !self.state.options().recompress
                    && !self.state.options().filters.trim().is_empty()
                {
                    row = row.child(
                        Button::new("preview-filters")
                            .outline()
                            .label(l.text(Key::FilterPreview))
                            .disabled(self.locked() || self.state.field(Field::Source).is_empty())
                            .on_click(cx.listener(|g, _, w, cx| {
                                g.start(w, cx, |s| s.preview_filters(None))
                            })),
                    );
                }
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
        let options = s.options();
        let rewrite = p == Page::Pack && options.recompress;
        let cleanup = rewrite
            && options.privacy
            && options.remove_header
            && !options.rebuild_metadata
            && options.recompress_mode == "metadata";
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
                        h_flex()
                            .flex_row_dir(cx)
                            .flex_wrap()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(if compact { 19. } else { 23. }))
                                    .child(if rewrite {
                                        l.text(Key::Optimize)
                                    } else {
                                        labels::heading(p, l)
                                    }),
                            )
                            .when(p == Page::Pack, |r| {
                                r.child(
                                    Button::new("switch-pack-mode")
                                        .small()
                                        .outline()
                                        .label(l.text(if rewrite {
                                            Key::FieldSource
                                        } else {
                                            Key::Optimize
                                        }))
                                        .disabled(self.locked())
                                        .on_click(cx.listener(move |g, _, w, cx| {
                                            g.state.edit_options(|o| o.recompress = !rewrite);
                                            g.sync_settings(w, cx);
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(div().text_color(dim).child(if cleanup {
                        l.text(Key::CleanHint)
                    } else if rewrite {
                        l.text(Key::RewriteHint)
                    } else {
                        labels::hint(p, l)
                    }))
                    .when(matches!(p, Page::Pack | Page::Extract), |v| {
                        v.child(div().text_xs().child(l.text(Key::MetadataWarning)))
                    })
                    .when(rewrite, |v| {
                        v.child(div().text_color(cx.theme().primary).child(format!(
                            "{}: {}",
                            l.text(Key::AdvMode),
                            l.text(match options.recompress_mode.as_str() {
                                "block" => Key::AdvModeBlock,
                                "none" => Key::AdvModeNone,
                                "metadata" => Key::AdvModeMetadata,
                                _ => Key::AdvModeAll,
                            })
                        )))
                    }),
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
        if p == Page::Extract && !options.archive.is_empty() && s.browser().selected_count() > 0 {
            form = form.child(div().text_xs().child(l.text(Key::ExtractArchiveWarning)));
        }
        if p == Page::Extract && s.browser().selected_count() > 0 {
            let selected = s.browser().selection_totals();
            form = form.child(div().text_color(cx.theme().primary).child(format!(
                "{}: {}, {}. {}",
                l.text(Key::BrowserSelected),
                selected.paths,
                selected.bytes.map_or_else(|| "—".into(), crate::operations::size),
                l.text(if options.archive.is_empty() && options.directories_only {
                    Key::ExtractDirectorySelection
                } else {
                    Key::TreePriority
                })
            )));
        }
        form = form.child(self.actions(cx));
        if p == Page::Pack {
            form = form
                .child(
                    h_flex()
                        .flex_row_dir(cx)
                        .flex_wrap()
                        .gap_2()
                        .when(!self.state.options().recompress, |r| {
                            r.child(
                                Button::new("compression-lab")
                                    .small()
                                    .map(|b| {
                                        if self.lab_open {
                                            b.primary()
                                        } else {
                                            b.outline()
                                        }
                                    })
                                    .label(l.text(Key::AutoTitle))
                                    .disabled(self.locked())
                                    .on_click(cx.listener(|g, _, _, cx| {
                                        g.lab_open = !g.lab_open;
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            Button::new("measure-image")
                                .small()
                                .outline()
                                .label(l.text(Key::TrialBuild))
                                .tooltip(l.text(Key::TrialHint))
                                .disabled(self.locked() || !self.state.can_run(Action::Pack))
                                .on_click(cx.listener(|g, _, w, cx| {
                                    g.start(w, cx, |s| s.trial_pack(false))
                                })),
                        )
                        .when(!self.state.options().recompress, |r| {
                            r.child(
                                Button::new("verify-source")
                                    .small()
                                    .outline()
                                    .label(format!("{} + SHA-256", l.text(Key::TrialBuild)))
                                    .tooltip(l.text(Key::TrialHint))
                                    .disabled(
                                        self.locked()
                                            || !self.state.can_run(Action::Pack)
                                            || !self.state.options().input_list.is_empty(),
                                    )
                                    .on_click(cx.listener(|g, _, w, cx| {
                                        g.start(w, cx, |s| s.trial_pack(true))
                                    })),
                            )
                        }),
                )
                .when(self.lab_open && !self.state.options().recompress, |r| {
                    r.child(self.compression_lab(cx))
                });
        }
        if p == Page::Mount {
            form = form.child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_2()
                    .flex_wrap()
                    .child(format!("{} ({})", l.text(Key::MountedList), s.mounts.len()))
                    .child(
                        Switch::new("tray")
                            .small()
                            .label(l.text(Key::TrayIcon))
                            .checked(self.tray.is_some())
                            .on_change(cx.listener(|g, on: &bool, w, cx| g.set_tray(*on, w, cx))),
                    )
                    .when(!s.selected_mounts.is_empty(), |r| {
                        r.child(
                            Button::new("mount-activity")
                                .small()
                                .outline()
                                .disabled(self.locked())
                                .label(l.text(Key::OpenDescriptors))
                                .on_click(
                                    cx.listener(|g, _, w, cx| {
                                        g.start(w, cx, State::mount_activity)
                                    }),
                                ),
                        )
                        .child(
                            Button::new("unmount-selected")
                                .small()
                                .danger()
                                .disabled(self.locked())
                                .label(l.text(Key::UnmountSelected))
                                .on_click(cx.listener(|g, _, _, cx| {
                                    g.confirm = Some(Edit::Unmount);
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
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
                let selected = path.clone();
                form = form.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .gap_1()
                        .child(
                            Switch::new(("choose-mount", i))
                                .small()
                                .checked(s.selected_mounts.contains_key(path))
                                .disabled(self.locked())
                                .on_change(cx.listener(move |g, on: &bool, _, cx| {
                                    g.state.select_mount(selected.clone(), *on);
                                    cx.notify();
                                })),
                        )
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

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let advanced = self.state.page != Page::Attributes;
        h_flex()
            .flex_row_dir(cx)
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

// These views depend on workspace changes, not each packing update.
pub(super) enum Bar {
    Sidebar(gpui_kit::WeakEntity<Gui>),
    Tabs(gpui_kit::WeakEntity<Gui>),
    Status(gpui_kit::WeakEntity<Gui>),
}
impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Self::Sidebar(owner) | Self::Tabs(owner) | Self::Status(owner)) = &*self;
        owner
            .update(cx, |gui, cx| match self {
                Self::Sidebar(_) => gui.sidebar(cx).into_any_element(),
                Self::Status(_) => gui.status_bar(cx).into_any_element(),
                Self::Tabs(_) => {
                    let width = window.viewport_size().width;
                    let available = if gui.show_sidebar(width) {
                        width - gui.sidebar_width
                    } else {
                        width
                    };
                    let mut bar = v_flex().flex_none().w_full().child(gui.tabs(available, cx));
                    if gui.show_image_tabs() {
                        bar = bar.child(gui.image_tabs(cx));
                    }
                    bar.into_any_element()
                }
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}
impl Gui {
    fn show_image_tabs(&self) -> bool {
        !self.expanded && (self.state.images().count() > 1 || self.state.has_image())
    }
    fn show_sidebar(&self, width: gpui_kit::Pixels) -> bool {
        self.sidebar_open && (self.panel.is_none() || width >= px(865.) + self.sidebar_width)
    }
}
impl Render for Gui {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_sidebar = self.show_sidebar(window.viewport_size().width);
        let mut center = v_flex().flex_1().min_w_0().h_full().child(
            self.tab_view
                .clone()
                .cached(
                    StyleRefinement::default()
                        .w_full()
                        .flex_none()
                        .h(px(TAB_HEIGHT
                            + if self.show_image_tabs() {
                                IMAGE_TAB_HEIGHT
                            } else {
                                0.
                            })),
                ),
        );
        if !self.expanded {
            let mut work = v_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(self.toolbar(cx));
            let log_height = if self.log {
                log::height(window, false)
            } else {
                px(0.)
            };
            let compact = window.viewport_size().height - log_height < px(645.);
            // The work area has definite bounds. Dynamic content can be laid out
            // inside it without changing the enclosing navigation layout.
            let slot = StyleRefinement::default().flex_1().min_h_0().w_full();
            if self.state.packing.is_some() {
                work = work.child(self.pack_panel.clone().cached(slot));
            } else if self.state.page == Page::Inspect || self.in_tree() {
                work = work.child(self.image_browser.clone().cached(slot));
            } else {
                work = work.child(self.form(compact, cx));
            }
            let mut split = h_flex()
                .flex_row_dir(cx)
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
            center = center.child(
                self.output_panel.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(log::height(window, self.expanded))
                        .flex_none(),
                ),
            );
        }
        let mut main = h_flex()
            .flex_row_dir(cx)
            .flex_1()
            .min_h_0()
            .when(show_sidebar, |row| {
                row.child(
                    self.sidebar_view.clone().cached(
                        StyleRefinement::default()
                            .flex_none()
                            .h_full()
                            .w(self.sidebar_width),
                    ),
                )
            })
            .child(center);
        if self.photo_fullscreen() {
            main = h_flex().size_full().child(
                self.image_browser
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            );
        }
        if let Some(edit) = self.confirm {
            main = h_flex()
                .flex_row_dir(cx)
                .flex_1()
                .justify_center()
                .child(self.confirm_view(edit, cx));
        }
        v_flex()
            .id("workspace")
            .text_start(cx)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(14.))
            .child(main)
            .when_some(self.notice.clone(), |root, message| {
                root.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .px_3()
                        .py_1()
                        .gap_2()
                        .bg(cx.theme().sidebar)
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .small()
                                .text_color(cx.theme().danger),
                        )
                        .child(div().flex_1().text_sm().child(message))
                        .child(
                            Button::new("dismiss-error")
                                .small()
                                .ghost()
                                .icon(IconName::Close)
                                .on_click(cx.listener(|g, _, _, cx| {
                                    g.notice = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                self.status_view.clone().cached(
                    StyleRefinement::default()
                        .flex_none()
                        .h(px(STATUS_HEIGHT))
                        .w_full(),
                ),
            )
            .on_drop(cx.listener(|g, paths: &ExternalPaths, w, cx| {
                if g.locked() || g.photo_fullscreen() {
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
                        g.state.edit_options(|o| o.recompress = false);
                        g.go(Page::Pack, cx);
                        g.set_field(Field::Source, name.into(), w, cx);
                    } else if g.state.page == Page::Pack && g.state.options().recompress {
                        g.set_field(Field::Source, name.into(), w, cx);
                    } else {
                        g.open_image(name.into(), w, cx);
                    }
                }
            }))
    }
}
