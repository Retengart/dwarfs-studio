use super::*;
use crate::state::PackRun;
use gpui_kit::component::progress::Progress;

impl Gui {
    pub(super) fn pack_view(
        &self,
        run: &PackRun,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + 'static {
        let s = &self.state;
        let l = s.language;
        let m = &run.metrics;
        let dim = cx.theme().muted_foreground;
        let done = s.status == Status::Done;
        let percent = if done { Some(100) } else { s.percent };
        let color = if done {
            cx.theme().success
        } else {
            cx.theme().primary
        };
        let heading = match s.status {
            Status::Done => l.text(Key::PackReady),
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
        let metric = |key, value: String| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().text_color(dim).child(l.text(key)))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(18.))
                        .child(if value.is_empty() {
                            "—".into()
                        } else {
                            value
                        }),
                )
        };
        let blocks = if m.total_blocks > 0 {
            format!("{} / {}", m.blocks, m.total_blocks)
        } else {
            m.blocks.to_string()
        };
        let mut body = v_flex()
            .w_full()
            .max_w(px(760.))
            .p_6()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(23.))
                                    .child(heading),
                            )
                            .child(
                                div()
                                    .text_color(color)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(28.))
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
                    .gap_3()
                    .py_4()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(metric(Key::PackBlocks, blocks))
                    .child(metric(
                        Key::PackFiles,
                        m.files.map(|n| n.to_string()).unwrap_or_default(),
                    ))
                    .child(metric(Key::PackMemory, m.ram.clone())),
            );
        if done {
            body = body.child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("inspect-created")
                            .primary()
                            .icon(IconName::FolderOpen)
                            .label(Page::Inspect.label_in(l))
                            .on_click(cx.listener(|g, _, w, cx| g.navigate(Page::Inspect, w, cx))),
                    )
                    .child(
                        Button::new("pack-again")
                            .outline()
                            .label(l.text(Key::PackAgain))
                            .on_click(cx.listener(|g, _, _, cx| g.go(Page::Pack, cx))),
                    ),
            );
        } else {
            body = body.child(
                h_flex()
                    .gap_3()
                    .child(
                        Button::new("cancel-pack")
                            .outline()
                            .label(l.text(Key::Cancel))
                            .disabled(!s.cancellable() || s.status == Status::Cancelling)
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.state.cancel();
                                cx.notify();
                            })),
                    )
                    .when(!m.speed.is_empty(), |r| {
                        r.child(div().text_color(dim).child(format!(
                            "{}  {}",
                            l.text(Key::PackSpeed),
                            m.speed
                        )))
                    }),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(v_flex().items_center().child(body))
    }
}
