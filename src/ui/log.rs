use super::*;
use crate::operations::{DetailSection, ReportView};
use gpui_kit::{ClipboardItem, component::progress::Progress};

#[cfg(test)]
pub(super) fn filtered(output: &str, query: &str) -> SharedString {
    filter_rows(output, query, false)
}

fn filter_rows(output: &str, query: &str, usage: bool) -> SharedString {
    if query.is_empty() {
        return output.to_owned().into();
    }
    let needle = unicase::UniCase::new(query).to_folded_case();
    let mut matched = String::new();
    // Usage headings distinguish extension, directory and filename search actions.
    let mut heading = None;
    for line in output.lines() {
        if usage && line.ends_with('\t') {
            heading = Some(line);
        }
        if !unicase::UniCase::new(line)
            .to_folded_case()
            .contains(&needle)
        {
            continue;
        }
        if !matched.is_empty() {
            matched.push('\n');
        }
        if let Some(header) = heading.take()
            && header != line
        {
            matched.push_str(header);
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
    technical: bool,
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
        let changed = panel.details != self.state.details
            || panel.report_source.as_str() != self.state.output;
        if !changed && panel.query == self.filter.read(cx).value().as_str() {
            return;
        }
        self.output_panel.update(cx, |panel, cx| {
            if changed {
                panel.technical = false;
            }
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
            technical: false,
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
        // Filter, paginate and copy the same projection. A search in the summary
        // must not reveal a hidden queue diagnostic.
        let source = match self.details {
            Some(ReportView::Queue {
                log_start: Some(end),
            }) if !self.technical => self.report_source[..end].to_owned().into(),
            _ => self.report_source.clone(),
        };
        let json = self.details == Some(ReportView::Image(DetailSection::Json));
        let usage = self.details == Some(ReportView::Usage);
        if source.len() <= PAGE_BYTES {
            let shown = if query.is_empty() {
                source
            } else {
                filter_rows(&source, &query, usage)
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
                        filter_rows(&source, &query, usage)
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
            None | Some(ReportView::Image(DetailSection::Json) | ReportView::ReadError { .. })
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
        let problem = match self.details {
            Some(ReportView::ReadError { title, advice }) => Some((l.text(title), l.text(advice))),
            _ => None,
        };
        let queue_log = matches!(self.details, Some(ReportView::Queue { log_start: Some(_) }));
        let has_diagnostic = problem.is_some() || queue_log;
        let expanded = self.technical || (problem.is_some() && !self.query.is_empty());
        let summary = problem.filter(|_| !expanded);
        let details = self.details.is_some() && problem.is_none();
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
        let body = if let Some((title, advice)) = summary {
            div()
                .h(body_h)
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .p_3()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().child(advice)),
                )
                .into_any_element()
        } else if details && self.details != Some(ReportView::Image(DetailSection::Json)) {
            let mut rows = v_flex().w_full();
            if self.details == Some(ReportView::Usage)
                && self.query.is_empty()
                && self.report_page == 0
            {
                rows = rows.child(treemap::chart(self.report_text(), &owner, window, cx));
            }
            if let Some(ReportView::Comparison { counts, .. }) = self.details {
                let total = counts.iter().sum::<u64>().max(1) as f32;
                let mut summary = h_flex().flex_wrap().gap_3().p_3();
                for (i, key) in [
                    Key::DiffRight,
                    Key::DiffLeft,
                    Key::DiffModified,
                    Key::DiffSame,
                ]
                .into_iter()
                .enumerate()
                {
                    summary = summary.child(
                        v_flex()
                            .gap_1()
                            .min_w(px(120.))
                            .flex_1()
                            .child(format!("{}  {}", l.text(key), counts[i]))
                            .child(
                                Progress::new(("diff-bar", i))
                                    .value(100. * counts[i] as f32 / total),
                            ),
                    );
                }
                rows = rows.child(summary);
            }
            let mut last_parent = "";
            let mut group = "";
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
                if comparison
                    && self.query.is_empty()
                    && [
                        Key::DiffRight,
                        Key::DiffLeft,
                        Key::DiffModified,
                        Key::DiffSame,
                    ]
                    .into_iter()
                    .any(|k| key == l.text(k))
                    && value.parse::<u64>().is_ok()
                {
                    continue;
                }
                let changed = if comparison && key == l.text(Key::DiffModified) {
                    value
                        .rsplit_once("  [")
                        .filter(|(name, _)| gui.state.comparison_text(name))
                        .map(|(name, _)| name.to_string())
                } else {
                    None
                };
                if value.is_empty() {
                    group = key;
                }
                let entry = if self.details == Some(ReportView::Usage) && key.ends_with('%') {
                    serde_json::from_str::<String>(value)
                        .ok()
                        .filter(|v| !v.is_empty() && v != "/")
                        .map(|name| {
                            if group == l.text(Key::UsageType) {
                                format!("ext:{name}")
                            } else if group == l.text(Key::TreeLargestFolders) {
                                browser::literal_query(&format!("{name}/"))
                            } else {
                                browser::literal_query(&name)
                            }
                        })
                } else {
                    None
                };
                let emphasis = match self.details {
                    Some(ReportView::Comparison { .. }) => {
                        key == l.text(Key::DiffResult) || key == l.text(Key::DiffStatus)
                    }
                    Some(ReportView::Trials | ReportView::Lab { .. }) => {
                        key == l.text(Key::AutoSelected)
                            || key == l.text(Key::LabPick)
                            || operations::Goal::ALL
                                .iter()
                                .any(|goal| key == l.text(goal.key()))
                    }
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
                        )
                        .when_some(changed, |r, name| {
                            r.child(
                                Button::new(("diff-text", position))
                                    .xsmall()
                                    .label(l.text(Key::DiffText))
                                    .disabled(gui.locked())
                                    .on_click(window.listener_for(&owner, move |g, _, w, cx| {
                                        g.start(w, cx, |s| {
                                            s.comparison_view(ComparisonView::Text(name.clone()))
                                        })
                                    })),
                            )
                        })
                        .when_some(entry, |r, name| {
                            r.child(
                                Button::new(("usage-path", position))
                                    .xsmall()
                                    .icon(IconName::Search)
                                    .disabled(gui.locked())
                                    .on_click(window.listener_for(&owner, move |g, _, w, cx| {
                                        g.show_usage_path(name.clone(), w, cx)
                                    })),
                            )
                        }),
                );
            }
            if self.displayed.is_empty() {
                rows = rows.child(div().p_3().child(l.text(Key::DetailEmpty)));
            }
            div()
                .map(|r| {
                    if comparison {
                        r.flex_1().min_h_0()
                    } else {
                        r.h(body_h)
                    }
                })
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
                    .when(has_diagnostic, |row| {
                        row.child(h_flex().flex_row_dir(cx).flex_1().min_w_0()
                            .when(queue_log, |r| r.child(div().mr_2().child(l.text(Key::Queue))))
                            .child(
                            Button::new("technical-details")
                                .small()
                                .ghost()
                                .icon(if expanded {
                                    IconName::ChevronDown
                                } else if LayoutDirection::global(cx).is_rtl() {
                                    IconName::ChevronLeft
                                } else {
                                    IconName::ChevronRight
                                })
                                .label(l.text(Key::TechnicalDetails))
                                .aria_expanded(expanded)
                                .on_click(cx.listener(move |panel, _, w, cx| {
                                    panel.technical = !expanded;
                                    if !panel.query.is_empty() {
                                        panel.filter.update(cx, |s, cx| s.set_value("", w, cx));
                                    }
                                    panel.filter_output(w, cx);
                                    cx.notify();
                                })),
                        ))
                    })
                    .when(!has_diagnostic, |row| row.child(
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
                                Some(ReportView::Queue { .. }) => Key::Queue,
                                Some(ReportView::Duplicates) => Key::Duplicates,
                                Some(ReportView::Usage) => Key::UsageTitle,
                                Some(ReportView::Filters) => Key::FilterPreview,
                                Some(ReportView::Comparison{..}) => Key::DiffTitle,
                                Some(ReportView::Trials | ReportView::Lab { .. }) => Key::AutoTitle,
                                Some(ReportView::Space) => Key::SpaceTitle,
                                Some(ReportView::Image(_)) => Key::ActionInfo,
                                None | Some(ReportView::ReadError { .. }) => Key::Output,
                            })),
                    ))
                    .when_some(match gui.state.details {
                        Some(ReportView::Lab { recommended }) if gui.state.page == Page::Pack
                            && !gui.state.options().recompress && gui.state.details == self.details => recommended,
                        _ => None,
                    }, |r, goal| r.child(
                        Button::new("apply-recommended")
                            .small()
                            .primary()
                            .disabled(gui.locked())
                            .label(l.text(Key::LabApply))
                            .tooltip(l.text(goal.key()))
                            .on_click(window.listener_for(&owner, move |g, _, w, cx| {
                                if g.state.details != Some(ReportView::Lab { recommended: Some(goal) }) {
                                    return;
                                }
                                g.apply_goal(goal, w, cx);
                                g.expanded = false;
                                g.log = false;
                                cx.notify();
                            }))
                    ))
                    .when(self.report_ranges.len() > 1, |r| {
                        r.child(
                            Button::new("report-prev")
                                .xsmall()
                                .ghost()
                                .label(if LayoutDirection::global(cx).is_rtl() { "›" } else { "‹" })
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
                                .label(if LayoutDirection::global(cx).is_rtl() { "‹" } else { "›" })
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
                            .on_click(cx.listener(move |g, _, _, cx| {
                                let text = match summary {
                                    Some((title, advice)) => format!("{title}\n{advice}"),
                                    None => g.displayed.to_string(),
                                };
                                cx.write_to_clipboard(ClipboardItem::new_string(text))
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
                let mut actions = h_flex()
                    .flex_row_dir(cx)
                    .w_full()
                    .flex_wrap()
                    .flex_shrink_0()
                    .py_2()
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
                if gui.state.comparison_content() {
                    actions = actions.child(
                        Button::new("renames")
                            .xsmall()
                            .outline()
                            .label(l.text(Key::DiffRenames))
                            .disabled(gui.locked())
                            .on_click(window.listener_for(&owner, |g, _, w, cx| {
                                g.start(w, cx, |s| s.comparison_view(ComparisonView::Renames))
                            })),
                    );
                }
                actions = actions.child(
                    Button::new("html")
                        .xsmall()
                        .outline()
                        .label("HTML")
                        .disabled(gui.locked())
                        .on_click(window.listener_for(&owner, |g, _, w, cx| {
                            g.pick(picker::Target::CompareHtml, w, cx)
                        })),
                );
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
                let mut tabs = h_flex()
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
                panel.child(scrolling_row("detail-tabs", tabs, cx))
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
            Status::Failed | Status::RecoveryRequired(_) => cx.theme().danger,
            Status::Warnings => cx.theme().warning,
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
                Icon::new(match s.status {
                    Status::Failed | Status::Warnings | Status::RecoveryRequired(_) => {
                        IconName::CircleAlert
                    }
                    Status::NoMatches => IconName::Info,
                    _ => IconName::CircleCheck,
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
fn filtering_usage_retains_the_search_kind_for_each_matching_row() {
    let expected =
        "Types\t\n2 B  66%\t\"jpg\"\nFiles\t\n2 B  66%\t\"photo.jpg\"\n1 B  33%\t\"jpg_notes.txt\"";
    let rows = format!("Folders\t\n3 B  100%\t\"/\"\n{expected}");
    assert_eq!(filter_rows(&rows, "jpg", true).as_str(), expected);
    assert_eq!(filter_rows(&rows, "Types", true).as_str(), "Types\t");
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
