use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[test]
fn tiles_partition_the_view_in_proportion_to_bytes() {
    let mut out = vec![];
    split(
        &[6, 3, 1],
        Rect {
            x: 0.,
            y: 0.,
            w: 1.,
            h: 1.,
        },
        &mut out,
    );
    assert_eq!(out.len(), 3);
    for (r, area) in out.iter().zip([0.6, 0.3, 0.1]) {
        assert!((r.w * r.h - area).abs() < 0.0001);
        assert!(r.x + r.w <= 1.0001 && r.y + r.h <= 1.0001);
    }
}

fn split(weights: &[u64], r: Rect, out: &mut Vec<Rect>) {
    if weights.len() < 2 {
        if !weights.is_empty() {
            out.push(r);
        }
        return;
    }
    let total = weights.iter().map(|&v| u128::from(v)).sum::<u128>();
    let mut left = u128::from(weights[0]);
    let mut cut = 1;
    while cut + 1 < weights.len() && left * 2 < total {
        left += u128::from(weights[cut]);
        cut += 1;
    }
    let ratio = left as f32 / total as f32;
    let (a, b) = if r.w * 3. >= r.h {
        let w = r.w * ratio;
        (
            Rect { w, ..r },
            Rect {
                x: r.x + w,
                w: r.w - w,
                ..r
            },
        )
    } else {
        let h = r.h * ratio;
        (
            Rect { h, ..r },
            Rect {
                y: r.y + h,
                h: r.h - h,
                ..r
            },
        )
    };
    split(&weights[..cut], a, out);
    split(&weights[cut..], b, out);
}

pub(super) fn chart(
    text: &str,
    owner: &Entity<Gui>,
    window: &mut Window,
    cx: &App,
) -> gpui_kit::Div {
    use gpui_kit::relative;
    let mut items = Vec::new();
    for line in text
        .lines()
        .skip(2)
        .take_while(|line| !line.ends_with('\t'))
    {
        let Some((key, value)) = line.split_once('\t') else {
            continue;
        };
        if let Some(size) = key
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            && size > 0
            && let Ok(name) = serde_json::from_str::<String>(value)
        {
            items.push((name, size));
        }
    }
    let mut tiles = Vec::new();
    split(
        &items.iter().map(|i| i.1).collect::<Vec<_>>(),
        Rect {
            x: 0.,
            y: 0.,
            w: 1.,
            h: 1.,
        },
        &mut tiles,
    );
    let mut map = div()
        .relative()
        .w_full()
        .h(px(if tiles.is_empty() { 0. } else { 210. }));
    for (i, (r, (name, size))) in tiles.into_iter().zip(items).enumerate() {
        let path = browser::literal_query(&format!("{name}/"));
        map = map.child(
            div()
                .id(("usage-tile", i))
                .absolute()
                .overflow_hidden()
                .left(relative(r.x))
                .top(relative(r.y))
                .w(relative(r.w))
                .h(relative(r.h))
                .border_1()
                .border_color(cx.theme().background)
                .bg(cx.theme().primary.opacity(0.13 + 0.07 * (i % 4) as f32))
                .when(r.w >= 0.12 && r.h >= 0.25, |tile| {
                    tile.p_2()
                        .child(div().truncate().child(name.clone()))
                        .child(div().text_xs().truncate().child(operations::size(size)))
                })
                .when(name != "/", |tile| {
                    tile.cursor_pointer().on_click(window.listener_for(
                        owner,
                        move |g, _, w, cx| {
                            g.show_usage_path(path.clone(), w, cx);
                        },
                    ))
                }),
        );
    }
    map
}
impl Gui {
    pub(super) fn show_usage_path(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        self.go(Page::Inspect, cx);
        self.search
            .update(cx, |field, cx| field.set_value(path.clone(), w, cx));
        self.search_tree(path, w, cx);
    }
}
