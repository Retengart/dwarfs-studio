use super::*;

// The listing and its selection have one owner in State. This weak reference
// gives the browser a separate render boundary without copying the tree.
pub(super) struct ImageBrowser {
    pub(super) owner: gpui_kit::WeakEntity<Gui>,
}

impl Render for ImageBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.owner
            .update(cx, |gui, cx| {
                gui.explorer_body(window, cx).into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl Gui {
    pub(super) fn notify_browser(&self, cx: &mut App) {
        cx.notify(self.image_browser.entity_id());
    }

    fn explorer_body(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        if self.photo_fullscreen() {
            return v_flex().size_full().child(self.tree(cx));
        }
        let l = self.state.language;
        let extract = self.state.page == Page::Extract;
        let mut area = v_flex().size_full().min_h_0().min_w_0();
        let top = h_flex()
            .flex_row_dir(cx)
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
            .when(self.state.browser().disk_backed(), |top| {
                top.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(l.text(Key::TreeDisk)),
                )
            })
            .child(
                div().w(px(215.)).child(
                    Input::new(&self.search)
                        .small()
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small())
                        .aria_label(l.text(Key::BrowserSearch))
                        .disabled(self.state.browser().over_limit || self.state.loading_tree()),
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
        let loaded = self.state.browser().is_loaded();
        if loaded {
            area = area.child(top);
            if self.file_view.is_some() {
                return area.child(self.tree(cx));
            }
            if self.state.browser().over_limit {
                area = area.child(div().flex_1().p_3().child(l.text(Key::TreeLimit)));
            } else {
                let mut tools = h_flex().px_3().gap_1().h(px(32.));
                for (id, key, instruction) in [
                    ("by-name", Key::TreeByName, "sort:name"),
                    ("by-size", Key::TreeBySize, "sort:size"),
                    (
                        "largest-files",
                        Key::TreeLargestFiles,
                        "type:file sort:size",
                    ),
                    (
                        "largest-dirs",
                        Key::TreeLargestFolders,
                        "type:dir sort:size",
                    ),
                ] {
                    tools = tools.child(
                        Button::new(id)
                            .xsmall()
                            .ghost()
                            .disabled(self.state.loading_tree())
                            .label(l.text(key))
                            .tooltip(l.text(Key::TreeQuery))
                            .on_click(cx.listener(move |g, _, w, cx| {
                                let query = browser::toolbar_query(
                                    g.search.read(cx).value().as_str(),
                                    instruction,
                                );
                                g.search
                                    .update(cx, |field, cx| field.set_value(query.clone(), w, cx));
                                g.search_tree(query, w, cx);
                            })),
                    );
                }
                for (id, key, action) in [
                    ("select-all", Key::TreeAll, browser::Action::All),
                    ("invert", Key::TreeInvert, browser::Action::Invert),
                ] {
                    tools = tools.child(
                        Button::new(id)
                            .xsmall()
                            .outline()
                            .label(l.text(key))
                            .disabled(
                                self.locked()
                                    || self.state.browser().search_failed
                                    || self.search.read(cx).value().as_str()
                                        != self.state.browser().query(),
                            )
                            .on_click(
                                cx.listener(move |g, _, _, cx| g.tree_action(action.clone(), cx)),
                            ),
                    );
                }
                area = area
                    .child(scrolling_row("tree-tools", tools, cx))
                    .when(self.state.browser().expansion_failed, |area| {
                        area.child(
                            div()
                                .px_3()
                                .text_sm()
                                .text_color(cx.theme().danger)
                                .child(l.text(Key::TreeLimit)),
                        )
                    })
                    .when(self.state.browser().search_failed, |area| {
                        area.child(
                            div()
                                .px_3()
                                .text_sm()
                                .text_color(cx.theme().danger)
                                .child(l.text(Key::TreeSearchFailed)),
                        )
                    })
                    .child(self.tree(cx));
            }
        } else {
            area = area
                .child(div().p_3().child(self.field(Field::Image, cx)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .when(
                            self.log && window.viewport_size().height < px(645.),
                            |hint| hint.invisible(),
                        )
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
        let mut bottom = h_flex()
            .flex_row_dir(cx)
            .flex_wrap()
            .p_3()
            .gap_2()
            .flex_shrink_0();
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
                    Button::new("usage")
                        .outline()
                        .label(l.text(Key::UsageTitle))
                        .disabled(
                            self.locked()
                                || !self.state.browser().is_loaded()
                                || self.state.browser().over_limit,
                        )
                        .on_click(cx.listener(|g, _, w, cx| g.start(w, cx, State::usage))),
                )
                .child(
                    Button::new("duplicates")
                        .outline()
                        .label(l.text(Key::Duplicates))
                        .disabled(self.locked() || !self.image_ready(cx))
                        .on_click(cx.listener(|g, _, w, cx| g.start(w, cx, State::duplicates))),
                )
                .child(
                    Button::new("compare-folder")
                        .outline()
                        .label(l.text(Key::ContentFolder))
                        .tooltip(l.text(Key::ContentScope))
                        .disabled(self.locked() || !self.image_ready(cx))
                        .on_click(
                            cx.listener(|g, _, w, cx| g.pick(picker::Target::CompareFolder, w, cx)),
                        ),
                )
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
                        .label(l.text(if self.state.browser().selected_count() > 0 {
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
}
