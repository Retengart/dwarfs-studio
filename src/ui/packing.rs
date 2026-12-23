use super::*;

use gpui_kit::component::progress::Progress;

// A mixed queue has no reliable overall ETA. Estimate only the current compression phase.
fn remaining(elapsed: u64, percent: Option<u8>) -> Option<u64> {
    let n = u64::from(percent?);
    if elapsed < 15 || !(10..=95).contains(&n) {
        return None;
    }
    Some(elapsed.saturating_mul(100 - n) / n)
}
pub(super) struct PackingProgress(pub(super) gpui_kit::WeakEntity<Gui>);

impl Render for PackingProgress {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.0.upgrade() else {
            return div().into_any_element();
        };
        let s = &owner.read(cx).state;
        let Some(run) = &s.packing else {
            return div().into_any_element();
        };
        let compact = window.viewport_size().height < px(645.);
        let l = s.language;
        let m = &run.metrics;
        let dim = cx.theme().muted_foreground;
        let done = m.image_bytes.is_some() && (!s.busy() || s.status == Status::Done);
        let percent = if done {
            Some(100)
        } else if m.verify {
            None
        } else {
            s.percent
        };
        let color = if done {
            cx.theme().success
        } else {
            cx.theme().primary
        };
        let heading = match s.status {
            _ if done && m.is_trial() => l.text(Key::TrialReady),
            _ if done && m.verify => l.text(Key::Verified),
            _ if done => l.text(Key::PackReady),
            Status::Running(Key::PackFinalizing) => l.text(Key::PackFinalizing),
            Status::Running(_) if m.checking_source => l.text(Key::ContentRunning),
            Status::Running(_) if m.verify => l.text(Key::RunningVerify),
            Status::Running(_) if percent == Some(100) => l.text(Key::PackFinalizing),
            status => status.label_in(l),
        };
        let elapsed = run.elapsed.as_secs();
        let duration = format!(
            "{:02}:{:02}:{:02}",
            elapsed / 3600,
            elapsed / 60 % 60,
            elapsed % 60
        );
        let eta = remaining(elapsed, percent)
            .filter(|_| matches!(s.status, Status::Running(_)) && !m.verify);
        let metric = |key, value: String| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .map(|d| if compact { d.text_xs() } else { d.text_sm() })
                        .text_color(dim)
                        .child(l.text(key)),
                )
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(if compact { 16. } else { 18. }))
                        .child(if value.is_empty() {
                            "—".into()
                        } else {
                            value
                        }),
                )
        };
        let blocks = match (m.blocks, m.total_blocks) {
            (Some(done), Some(total)) => format!("{done} / {total}"),
            (Some(done), None) => done.to_string(),
            (None, Some(total)) => format!("— / {total}"),
            (None, None) => String::new(),
        };
        let gap = px(if compact { 6. } else { 16. });
        let mut body = v_flex()
            .w_full()
            .max_w(px(760.))
            .p(px(if compact { 12. } else { 24. }))
            .gap(gap)
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .flex_row_dir(cx)
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(if compact { 19. } else { 23. }))
                                    .child(heading),
                            )
                            .child(
                                div()
                                    .text_color(color)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(if compact { 22. } else { 28. }))
                                    .child(percent.map(|n| format!("{n}%")).unwrap_or_default()),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(dim)
                            .child(run.destination.clone()),
                    ),
            )
            .child(
                Progress::new("pack-progress")
                    .loading(percent.is_none())
                    .value(percent.unwrap_or_default() as f32),
            )
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_3()
                    .child(metric(Key::PackSource, m.original.clone()))
                    .child(match m.image_bytes {
                        Some(n) if done => metric(Key::PackSize, operations::size(n)),
                        _ => metric(Key::PackWritten, m.written.clone()),
                    })
                    .child(metric(Key::PackElapsed, duration)),
            )
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_3()
                    .pt(gap)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(metric(Key::PackBlocks, blocks))
                    .child(metric(
                        Key::PackFiles,
                        m.files.map(|n| n.to_string()).unwrap_or_default(),
                    ))
                    .child(metric(Key::PackMemory, m.ram.clone())),
            );
        // Keep Cancel in place when the first deduplication counters arrive.
        if !done || m.duplicate_files.is_some() {
            body = body.child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_3()
                    .pt(gap)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(metric(
                        Key::PackDuplicates,
                        m.duplicate_files.map(|n| n.to_string()).unwrap_or_default(),
                    ))
                    .child(metric(Key::PackDedupSaved, m.dedup_saved.clone()))
                    .child(metric(Key::PackSegmentSaved, m.segment_saved.clone())),
            );
        }
        if done {
            if let Some((saved, ratio, speed)) = m.estimates() {
                body = body.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .gap_3()
                        .child(if saved < 0. {
                            let extra = (m.image_bytes.unwrap_or_default() as f64 * (1. - ratio))
                                .round() as u64;
                            metric(Key::PackGrowth, format!("≈ {}", operations::size(extra)))
                        } else {
                            metric(Key::PackSavings, format!("≈ {saved:.1}%"))
                        })
                        .child(metric(
                            Key::PackRatio,
                            if ratio < 1. {
                                format!("≈ 1 : {:.2}", 1. / ratio)
                            } else {
                                format!("≈ {ratio:.2} : 1")
                            },
                        ))
                        .child(metric(
                            Key::PackAverage,
                            format!("≈ {}/s", operations::size(speed)),
                        )),
                );
            }
            if let Some(checks) = &m.source_checks {
                let summary = if checks.regular_files == 0 {
                    l.text(Key::DiffEmpty).to_owned()
                } else {
                    format!(
                        "SHA-256 ✓  {} {}. {} ({})  {} {}, UID {}, GID {}, mtime {}",
                        l.text(Key::PackFiles),
                        checks.regular_files,
                        l.text(Key::DiffChanges),
                        l.text(Key::DetailMemory),
                        l.text(Key::TreeMode),
                        checks.mode_differences,
                        checks.uid_differences,
                        checks.gid_differences,
                        checks.mtime_differences
                    )
                };
                body = body.child(div().text_sm().child(summary));
            }
            if m.is_trial() {
                if m.verify {
                    body = body.child(div().text_sm().child(l.text(Key::Verified)));
                }
                body = body.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("accept-trial")
                                .primary()
                                .label(l.text(Key::TrialSave))
                                .on_click(window.listener_for(&owner, |g, _, w, cx| {
                                    g.start(w, cx, State::accept_trial)
                                })),
                        )
                        .child(
                            Button::new("discard-trial")
                                .outline()
                                .label(l.text(Key::TrialDiscard))
                                .on_click(
                                    window.listener_for(&owner, |g, _, _, cx| g.go(Page::Pack, cx)),
                                ),
                        ),
                );
            } else {
                body = body.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("save-pack-report")
                                .outline()
                                .label(l.text(Key::PackExport))
                                .on_click(window.listener_for(&owner, |g, _, w, cx| {
                                    g.pick(picker::Target::PackReport, w, cx)
                                })),
                        )
                        .child(
                            Button::new("inspect-created")
                                .primary()
                                .icon(IconName::FolderOpen)
                                .label(Page::Inspect.label_in(l))
                                .on_click(window.listener_for(&owner, |g, _, w, cx| {
                                    g.navigate(Page::Inspect, w, cx)
                                })),
                        )
                        .child(
                            Button::new("pack-again")
                                .outline()
                                .label(l.text(Key::PackAgain))
                                .on_click(
                                    window.listener_for(&owner, |g, _, _, cx| g.go(Page::Pack, cx)),
                                ),
                        ),
                );
            }
        } else {
            body = body.child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_3()
                    .flex_wrap()
                    .child(
                        Button::new("cancel-pack")
                            .outline()
                            .label(l.text(Key::Cancel))
                            .disabled(!s.cancellable() || s.status == Status::Cancelling)
                            .on_click(window.listener_for(&owner, |g, _, _, cx| {
                                g.state.cancel();
                                cx.notify();
                            })),
                    )
                    .when(!m.scanned.is_empty(), |r| {
                        r.child(div().text_color(dim).child(format!(
                            "{}  {}",
                            l.text(Key::PackScanned),
                            m.scanned
                        )))
                    })
                    .when(!m.speed.is_empty(), |r| {
                        r.child(div().text_color(dim).child(format!(
                            "{}  {}",
                            l.text(Key::PackSpeed),
                            m.speed
                        )))
                    })
                    .when_some(eta, |r, seconds| {
                        r.child(div().text_color(dim).child(format!(
                            "{} ≈ {:02}:{:02}:{:02}",
                            l.text(Key::PackRemaining),
                            seconds / 3600,
                            seconds / 60 % 60,
                            seconds % 60
                        )))
                    }),
            );
        }
        div()
            .size_full()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(v_flex().items_center().child(body))
            .into_any_element()
    }
}

#[test]
fn compression_estimate_omits_startup_and_finalization() {
    assert_eq!(remaining(10, Some(40)), None);
    assert_eq!(remaining(60, Some(5)), None);
    assert_eq!(remaining(60, None), None);
    assert_eq!(remaining(60, Some(25)), Some(180));
    assert_eq!(remaining(60, Some(100)), None);
}

impl Gui {
    pub(super) fn apply_goal(
        &mut self,
        goal: operations::Goal,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked() || self.state.page != Page::Pack || self.state.options().recompress {
            return;
        }
        self.read_settings(w, cx);
        let mut level = 0;
        self.state.edit_options(|o| level = goal.apply(o));
        self.state.set_field(Field::Level, level.to_string());
        self.sync_settings(w, cx);
    }

    pub(super) fn compression_lab(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        use gpui_kit::component::switch::Switch;
        let l = self.state.language;
        let mut panel = v_flex()
            .gap_2()
            .p_2()
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(l.text(Key::LabHint)),
            );
        for (i, goal) in operations::Goal::ALL.into_iter().enumerate() {
            let mut options = self.state.options().clone();
            let level = goal.apply(&mut options);
            let block = operations::size(1 << options.bits.parse::<u32>().unwrap_or_default());
            let mut description = format!(
                "{} {level}, {}, {block}",
                l.text(Key::FieldLevel),
                options.codec
            );
            if goal == operations::Goal::LowMemory {
                description.push_str(&format!(", {} MiB, 1×", options.memory));
            }
            panel = panel.child(
                h_flex()
                    .flex_wrap()
                    .flex_row_dir(cx)
                    .gap_2()
                    .child(
                        Switch::new(("lab-choice", i))
                            .checked(self.lab_goals[i])
                            .disabled(self.locked())
                            .on_change(cx.listener(move |g, v: &bool, _, cx| {
                                g.lab_goals[i] = *v;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(("apply-goal", i))
                            .outline()
                            .small()
                            .label(l.text(goal.key()))
                            .disabled(self.locked())
                            .on_click(cx.listener(move |g, _, w, cx| {
                                g.apply_goal(goal, w, cx);
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(description),
                    ),
            );
        }
        let selected = self.lab_goals;
        panel.child(
            Button::new("run-lab")
                .primary()
                .small()
                .label(l.text(Key::LabRun))
                .disabled(
                    self.locked()
                        || self.state.field(Field::Source).is_empty()
                        || !selected.contains(&true),
                )
                .on_click(
                    cx.listener(move |g, _, w, cx| g.start(w, cx, |s| s.benchmark(selected))),
                ),
        )
    }
}
