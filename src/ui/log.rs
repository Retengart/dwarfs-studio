use super::*;
use crate::operations::{DetailSection, ReportView};
use gpui_kit::{ClipboardItem, component::progress::Progress};

pub(super) fn filtered(output: &str, query: &str) -> SharedString {
    if query.is_empty() {
        return output.to_owned().into();
    }
    let needle = unicase::UniCase::new(query).to_folded_case();
    let mut matched = String::new();
    for line in output
        .lines()
        .filter(|s| unicase::UniCase::new(s).to_folded_case().contains(&needle))
    {
        if !matched.is_empty() {
            matched.push('\n');
        }
        matched.push_str(line);
    }
    matched.into()
}

const PAGE_BYTES: usize = 32 * 1024;
fn pages(text: &str, json: bool) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let end = if json {
            let max = text.floor_char_boundary((start + PAGE_BYTES).min(text.len()));
            if max == text.len() {
                max
            } else {
                text[start..max].rfind('\n').map_or(max, |i| start + i + 1)
            }
        } else {
            text[start..]
                .match_indices('\n')
                .nth(99)
                .map_or(text.len(), |(i, _)| start + i + 1)
        };
        ranges.push(start..end);
        start = end;
    }
    ranges
}

pub(super) struct OutputPanel {
    owner: gpui_kit::WeakEntity<Gui>,
    filter: Entity<InputState>,
    details: Option<ReportView>,
    _subscription: Subscription,
    query: String,
    output: Entity<TextareaState>,
    displayed: SharedString,
    report_source: SharedString,
    report_filter: Option<gpui_kit::Task<()>>,
    folded_paths: std::collections::BTreeSet<String>,
    report_page: usize,
    report_ranges: Vec<std::ops::Range<usize>>,
}

impl Gui {
    pub(super) fn sync_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_output(window, cx);
        cx.notify();
    }

    // Keep the command log in the model. Only materialize its visible representation on demand.
    pub(super) fn update_output(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.log {
            return;
        }
        let panel = self.output_panel.read(cx);
        if panel.report_source.as_str() == self.state.output
            && panel.details == self.state.details
            && panel.query == self.filter.read(cx).value().as_str()
        {
            return;
        }
        self.output_panel.update(cx, |panel, cx| {
            panel.details = self.state.details;
            panel.report_source = self.state.output.clone().into();
            panel.filter_output(window, cx);
        });
    }
}
impl OutputPanel {
    pub(super) fn new(
        owner: gpui_kit::WeakEntity<Gui>,
        filter: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let output = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(false));
        let subscription = cx.subscribe_in(&filter, window, |panel, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                panel.filter_output(window, cx);
            }
        });
        Self {
            owner,
            filter,
            details: None,
            _subscription: subscription,
            query: String::new(),
            output,
            displayed: SharedString::default(),
            report_source: SharedString::default(),
            report_filter: None,
            folded_paths: Default::default(),
            report_page: 0,
            report_ranges: Vec::new(),
        }
    }
    pub(super) fn filter_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.report_filter = None;
        let query = self.filter.read(cx).value().to_string();
        self.folded_paths.clear();
        self.query.clone_from(&query);
        let source = self.report_source.clone();
        let json = self.details == Some(ReportView::Image(DetailSection::Json));
        if source.len() <= PAGE_BYTES {
            let shown = if query.is_empty() {
                source
            } else {
                filtered(&source, &query)
            };
            self.set_report(shown, vec![], window, cx);
            return;
        }
        self.set_report(SharedString::default(), vec![], window, cx);
        let executor = cx.background_executor().clone();
        self.report_filter = Some(cx.spawn_in(window, async move |weak, cx| {
            if !query.is_empty() {
                executor.timer(Duration::from_millis(130)).await;
            }
            let (shown, ranges) = executor
                .spawn(async move {
                    let shown = if query.is_empty() {
                        source
                    } else {
                        filtered(&source, &query)
                    };
                    let ranges = pages(&shown, json);
                    (shown, ranges)
                })
                .await;
            let _ = weak.update_in(cx, |gui, w, cx| gui.set_report(shown, ranges, w, cx));
        }));
    }

    fn set_report(
        &mut self,
        shown: SharedString,
        ranges: Vec<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.report_ranges = if ranges.is_empty() && self.details.is_some() {
            pages(
                &shown,
                self.details == Some(ReportView::Image(DetailSection::Json)),
            )
        } else {
            ranges
        };
        self.displayed = shown;
        self.report_page = 0;
        self.refresh_page(window, cx);
    }

    fn report_text(&self) -> &str {
        match self.report_ranges.get(self.report_page) {
            Some(range) => &self.displayed[range.clone()],
            None => &self.displayed,
        }
    }

    fn refresh_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = if matches!(
            self.details,
            None | Some(ReportView::Image(DetailSection::Json))
        ) {
            self.report_text().to_owned()
        } else {
            String::new()
        };
        self.output
            .update(cx, |out, cx| out.set_value(text, window, cx));
        cx.notify();
    }
}
pub(super) fn height(window: &Window, expanded: bool) -> gpui_kit::Pixels {
    if expanded {
        window.viewport_size().height - px(TAB_HEIGHT + STATUS_HEIGHT + 1.)
    } else {
        px(184.)
    }
}
impl Render for OutputPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let gui = owner.read(cx);
        let l = gui.state.language;
        let h = height(window, gui.expanded);
        let details = self.details.is_some();
        let section = match self.details {
            Some(ReportView::Image(section)) => Some(section),
            _ => None,
        };
        let comparison = matches!(self.details, Some(ReportView::Comparison { .. }))
            && gui.state.has_comparison();
        let body_h = h - px(if section.is_some() || comparison {
            92.
        } else {
            54.
        });
        let body = if details && self.details != Some(ReportView::Image(DetailSection::Json)) {
            let mut rows = v_flex().w_full();
            let mut last_parent = "";
            for (position, line) in self.report_text().lines().enumerate() {
                let (key, value) = line.split_once('\t').unwrap_or(("", line));
                // Keep full paths in the searchable and copyable report. Only group
                // the visible page, so every page can be understood independently.
                let value = if self.details == Some(ReportView::Filters)
                    && value.starts_with("./")
                    && let Some((parent, name)) = value.rsplit_once('/')
                {
                    let folded = self.folded_paths.contains(parent);
                    if last_parent != parent {
                        last_parent = parent;
                        let path = parent.to_owned();
                        let group = if parent == "." {
                            l.text(Key::FieldSource).to_owned()
                        } else {
                            format!("{parent}/")
                        };
                        rows = rows.child(
                            div().px_3().py_1().bg(cx.theme().sidebar).child(
                                Button::new(("filter-folder", position))
                                    .small()
                                    .ghost()
                                    .label(format!("{} {group}", if folded { "▸" } else { "▾" }))
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        if !panel.folded_paths.remove(&path) {
                                            panel.folded_paths.insert(path.clone());
                                        }
                                        cx.notify();
                                    })),
                            ),
                        );
                    }
                    if folded {
                        continue;
                    }
                    name
                } else {
                    last_parent = "";
                    value
                };
                let emphasis = match self.details {
                    Some(ReportView::Comparison { .. }) => {
                        key == l.text(Key::DiffResult) || key == l.text(Key::DiffStatus)
                    }
                    Some(ReportView::Trials) => key == l.text(Key::AutoSelected),
                    _ => false,
                };
                rows = rows.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .when(emphasis, |r| r.bg(cx.theme().sidebar))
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
                                .font_weight(if emphasis {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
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
                .w_full()
                .readonly(true)
                .aria_label(l.text(Key::Output))
                .h(body_h)
                .into_any_element()
        };
        v_flex()
            .w_full()
            .h(h)
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .border_t_1()
            .border_color(cx.theme().border)
            .px_3()
            .pb_2()
            .child(
                h_flex().flex_row_dir(cx)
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(l.text(match self.details {
                                Some(ReportView::Folder) => Key::ScanSource,
                                Some(ReportView::Diagnostics) => Key::Diagnostics,
                                Some(ReportView::Queue) => Key::Queue,
                                Some(ReportView::Duplicates) => Key::Duplicates,
                                Some(ReportView::Filters) => Key::FilterPreview,
                                Some(ReportView::Comparison{..}) => Key::DiffTitle,
                                Some(ReportView::Trials) => Key::AutoTitle,
                                Some(ReportView::Space) => Key::SpaceTitle,
                                Some(ReportView::Image(_)) => Key::ActionInfo,
                                None => Key::Output,
                            })),
                    )
                    .when(self.report_ranges.len() > 1, |r| {
                        r.child(
                            Button::new("report-prev")
                                .xsmall()
                                .ghost()
                                .label("‹")
                                .tooltip(l.text(Key::DetailPrevious))
                                .disabled(self.report_page == 0)
                                .on_click(cx.listener(|g, _, w, cx| {
                                    g.report_page = g.report_page.saturating_sub(1);
                                    g.refresh_page(w, cx);
                                })),
                        )
                        .child(div().text_xs().child(format!(
                            "{}/{}",
                            self.report_page + 1,
                            self.report_ranges.len()
                        )))
                        .child(
                            Button::new("report-next")
                                .xsmall()
                                .ghost()
                                .label("›")
                                .tooltip(l.text(Key::DetailNext))
                                .disabled(self.report_page + 1 >= self.report_ranges.len())
                                .on_click(cx.listener(|g, _, w, cx| {
                                    if g.report_page + 1 < g.report_ranges.len() {
                                        g.report_page += 1;
                                        g.refresh_page(w, cx);
                                    }
                                })),
                        )
                    })
                    .child(
                        div().w(px(180.)).child(
                            Input::new(&self.filter)
                                .small()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small())
                                .aria_label(l.text(Key::Filter)),
                        ),
                    )
                    .when(self.details == Some(ReportView::Filters), |r| {
                        r.child(
                            Button::new("filter-export")
                                .small()
                                .ghost()
                                .icon(IconName::ArrowDown)
                                .tooltip(l.text(Key::FilterExport))
                                .disabled(gui.locked())
                                .on_click(window.listener_for(&owner, |g, _, w, cx| {
                                    g.pick(picker::Target::FilterReport, w, cx)
                                })),
                        )
                    })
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
                            .disabled(gui.locked())
                            .on_click(window.listener_for(&owner, |g, _, w, cx| {
                                g.state.clear_report();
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
                            .icon(if gui.expanded {
                                IconName::Minimize
                            } else {
                                IconName::Maximize
                            })
                            .tooltip(l.text(Key::Expand))
                            .on_click(window.listener_for(&owner, |g, _, _, cx| {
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
                            .on_click(window.listener_for(&owner, |g, _, _, cx| {
                                g.log = false;
                                g.expanded = false;
                                cx.notify();
                            })),
                    ),
            )
            .when(comparison, |panel| {
                let mut actions = h_flex().flex_row_dir(cx)
                    .id("comparison-actions")
                    .overflow_x_scroll()
                    .flex_none()
                    .h(px(38.))
                    .gap_1();
                for (id, key, filter) in [
                    ("diff-all", Key::DiffChanges, None),
                    ("diff-right", Key::DiffRight, Some(0)),
                    ("diff-left", Key::DiffLeft, Some(1)),
                    ("diff-changed", Key::DiffModified, Some(2)),
                    ("diff-same", Key::DiffSame, Some(3)),
                ] {
                    let active = matches!(self.details, Some(ReportView::Comparison { filter: current, .. }) if current == filter);
                    actions = actions.child(
                        Button::new(id)
                            .xsmall()
                            .map(|b| if active { b.primary() } else { b.ghost() })
                            .aria_selected(active)
                            .label(l.text(key))
                            .disabled(gui.locked())
                            .on_click(window.listener_for(&owner, move |g, _, w, cx| {
                                g.start(w, cx, |s| s.filter_comparison(filter, None))
                            })),
                    );
                }
                for (id, json) in [("CSV", false), ("JSON", true)] {
                    actions = actions.child(
                        Button::new(id)
                            .xsmall()
                            .outline()
                            .label(id)
                            .disabled(gui.locked())
                            .on_click(window.listener_for(&owner, move |g, _, w, cx| {
                                g.pick(picker::Target::CompareExport(json), w, cx)
                            })),
                    );
                }
                for (id, key, right) in [
                    ("diff-select-first", Key::DiffSelectLeft, false),
                    ("diff-select-second", Key::DiffSelectRight, true),
                ] {
                    if gui.state.can_select_changes(right) {
                        actions = actions.child(
                            Button::new(id)
                                .xsmall()
                                .outline()
                                .label(l.text(key))
                                .tooltip(l.text(Key::DiffSelectHelp))
                                .disabled(gui.locked())
                                .on_click(window.listener_for(&owner, move |g, _, w, cx| {
                                    g.start(w, cx, |s| s.select_changes(right));
                                })),
                        );
                    }
                }
                panel.child(actions)
            })
            .when_some(section, |panel, active| {
                let mut tabs = h_flex().flex_row_dir(cx)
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
                    (DetailSection::Privacy, l.text(Key::PrivacyAudit)),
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
                            .disabled(gui.locked())
                            .on_click(window.listener_for(&owner, move |g, _, w, cx| {
                                if active != section {
                                    g.start(w, cx, |s| s.show_details(section));
                                    g.expanded = true;
                                }
                            })),
                    );
                }
                if active == DetailSection::Privacy {
                    tabs = tabs.child(
                        Button::new("clean-copy")
                            .small()
                            .outline()
                            .label(l.text(Key::PrivacyCopy))
                            .tooltip(l.text(if gui.state.options().offset.is_empty() { Key::PrivacyHint } else { Key::AuditOffset }))
                            .disabled(gui.locked() || !gui.image_ready(cx) || !gui.state.options().offset.is_empty())
                            .on_click(window.listener_for(&owner, |g, _, w, cx| {
                                if g.locked() || !g.image_ready(cx) || !g.state.options().offset.is_empty() {
                                    return;
                                }
                                let path = g.state.field(Field::Image).to_owned();
                                g.go(Page::Pack, cx);
                                g.state.edit_options(|o| o.clean_metadata());
                                g.sync_settings(w, cx);
                                g.set_field(Field::Source, path, w, cx);
                                g.set_field(Field::Archive, String::new(), w, cx);
                            })),
                    );
                }
                panel.child(tabs)
            })
            .child(body)
            .into_any_element()
    }
}
impl Gui {
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let l = self.state.language;
        let s = &self.state;
        let color = match s.status {
            Status::Failed => cx.theme().danger,
            Status::Done => cx.theme().success,
            _ => cx.theme().muted_foreground,
        };
        h_flex()
            .flex_row_dir(cx)
            .w_full()
            .h(px(STATUS_HEIGHT))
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
            .when_some(s.queue_progress(), |row, progress| row.child(progress))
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
                    .on_click(cx.listener(|g, _, window, cx| {
                        g.log = !g.log;
                        g.update_output(window, cx);
                        g.expanded = false;
                        cx.notify();
                    })),
            )
    }
}

#[test]
fn report_pages_preserve_all_rows_and_long_unicode_values() {
    let rows = "name\tvalue\n".repeat(201);
    let groups = pages(&rows, false);
    assert_eq!(groups.len(), 3);
    assert_eq!(rows[groups[0].clone()].lines().count(), 100);
    let json = format!("{{\"name\":\"{}\"}}", "長".repeat(PAGE_BYTES));
    let chunks = pages(&json, true);
    assert!(chunks.len() > 1);
    assert!(chunks.iter().all(|r| r.len() <= PAGE_BYTES));
    assert_eq!(
        chunks.into_iter().map(|r| &json[r]).collect::<String>(),
        json
    );
}
