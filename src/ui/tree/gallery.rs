//! Paging shares the tree's result order. At most one thumbnail decoder is
//! active per page, and the next page replaces the previous GPU textures.
use super::*;
use crate::{operations::FilePreview, ui::picker::Target};
use gpui_kit::{Div, Focusable, RenderImage, SharedString, Window, img};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const PAGE: usize = 6;
struct Tile {
    position: usize,
    index: usize,
    name: String,
    image: Option<Arc<RenderImage>>,
    error: Option<String>,
}

#[derive(Default)]
pub(in crate::ui) struct FileView {
    stop: Arc<AtomicBool>,
    position: usize,
    index: usize,
    path: String,
    bytes: Option<u64>,
    text: SharedString,
    image: Option<Arc<RenderImage>>,
    preview: bool,
    photos_only: bool,
    grid: Option<Vec<Tile>>,
    loading: bool,
    zoom: Option<u16>,
    fullscreen: Option<bool>,
    edge: Option<bool>,
}
impl FileView {
    fn next_file(&self) -> Self {
        let mut next = Self::default();
        next.photos_only = self.browsing_photos();
        next.fullscreen = self.fullscreen;
        next
    }

    fn browsing_photos(&self) -> bool {
        self.photos_only || self.grid.is_some() || self.image.is_some()
    }

    fn leave_fullscreen(&mut self, window_fullscreen: bool) -> bool {
        self.fullscreen.take() == Some(true) && window_fullscreen
    }
}

#[test]
fn failed_photo_does_not_switch_gallery_to_text_files() {
    let mut previous = FileView::default();
    previous.grid = Some(Vec::new());
    let failed = previous.next_file();
    assert!(failed.browsing_photos());
    assert!(!FileView::default().browsing_photos());
}

#[test]
fn leaving_gallery_only_restores_fullscreen_entered_by_the_viewer() {
    let mut view = FileView::default();
    for (entered, fullscreen, restore) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        view.fullscreen = Some(entered);
        assert_eq!(view.leave_fullscreen(fullscreen), restore);
        assert!(view.fullscreen.is_none());
    }
}

impl Drop for FileView {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn texture(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    // GPUI's texture atlas expects BGRA.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

// Constrain the image independently of its intrinsic aspect ratio so it
// cannot grow the thumbnail row or overlap controls in short windows.
fn fitted_image(image: &Arc<RenderImage>) -> gpui_kit::AnyElement {
    img(image.clone())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .max_w_full()
        .max_h_full()
        .into_any_element()
}

impl Gui {
    pub(in crate::ui) fn close_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.photo_fullscreen() {
            self.toggle_photo(window, cx);
        }
        self.clear_file(cx);
    }

    pub(in crate::ui) fn clear_file(&mut self, cx: &mut Context<Self>) {
        if let Some(mut view) = self.file_view.take() {
            if let Some(image) = view.image.take() {
                cx.drop_image(image, None);
            }
            for tile in view.grid.take().unwrap_or_default() {
                if let Some(image) = tile.image {
                    cx.drop_image(image, None);
                }
            }
            self.notify_browser(cx);
            cx.notify();
        }
    }

    pub(in crate::ui) fn photo_fullscreen(&self) -> bool {
        self.file_view
            .as_ref()
            .is_some_and(|v| v.fullscreen.is_some())
    }

    pub(in crate::ui) fn toggle_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = &mut self.file_view else {
            return;
        };
        if view.fullscreen.is_some() {
            if view.leave_fullscreen(window.is_fullscreen()) {
                window.toggle_fullscreen();
            }
        } else if view.image.is_some() {
            let enter = !window.is_fullscreen();
            view.fullscreen = Some(enter);
            if enter {
                window.toggle_fullscreen();
            }
        }
        cx.notify();
        self.notify_browser(cx);
    }

    pub(in crate::ui) fn gallery_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.in_tree() || self.file_view.is_none() || self.expanded {
            return false;
        }
        if key == "escape" {
            if self.photo_fullscreen() {
                self.toggle_photo(window, cx);
            } else {
                self.clear_file(cx);
            }
            return true;
        }
        if !self.photo_fullscreen()
            && (self.locked()
                || self.panel.is_some()
                || self.log
                || self
                    .search
                    .read(cx)
                    .focus_handle(cx)
                    .contains_focused(window, cx))
        {
            return false;
        }
        if self.photo_fullscreen() || !self.locked() {
            match key {
                "left" | "right" => self.step_photo(key == "left", cx),
                "f11" => self.toggle_photo(window, cx),
                _ => return self.photo_fullscreen(),
            }
            return true;
        }
        false
    }

    pub(super) fn view_file(
        &mut self,
        pos: usize,
        index: usize,
        preview: bool,
        cx: &mut Context<Self>,
    ) {
        if self.locked() {
            return;
        }
        let Some(entry) = self.file_properties(index, cx) else {
            return;
        };
        let l = self.state.language;
        let read = if preview {
            match self.state.file_preview(index) {
                Ok(Some(read)) => Some(read),
                Ok(None) => return,
                Err(error) => {
                    self.state
                        .fail(format!("{} ({error})", l.text(Key::TreeReadFailed)));
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        let text = if preview {
            l.text(Key::RunningInspect).to_owned()
        } else {
            let bytes = entry
                .size
                .map(|n| format!("{n} B"))
                .unwrap_or_else(|| "—".into());
            let inode = entry
                .inode
                .map(|n| n.to_string())
                .unwrap_or_else(|| "—".into());
            format!(
                "{}  {}\n{}  {}\ninode  {}",
                l.text(Key::TreeSize),
                bytes,
                l.text(Key::TreeMode),
                entry.mode.as_deref().unwrap_or("—"),
                inode
            )
        };
        let mut view = self
            .file_view
            .as_ref()
            .map(FileView::next_file)
            .unwrap_or_default();
        self.clear_file(cx);
        view.position = pos;
        view.index = index;
        view.path = entry.path;
        view.bytes = entry.size;
        view.preview = preview;
        view.loading = preview;
        view.text = text.into();
        let stop = view.stop.clone();
        self.file_view = Some(view);
        self.notify_browser(cx);
        if let Some(read) = read {
            let task = cx.background_executor().spawn(async move {
                let result = read(&stop).map(|preview| match preview {
                    FilePreview::Text(value) => (value, None),
                    FilePreview::Image(pixels) => (String::new(), Some(texture(pixels))),
                });
                (stop, result)
            });
            cx.spawn(async move |weak, cx| {
                let (stop, result) = task.await;
                let _ = weak.update(cx, |gui, cx| {
                    if let Some(view) = &mut gui.file_view
                        && Arc::ptr_eq(&view.stop, &stop)
                    {
                        let (text, image) = result.unwrap_or_else(|e| (e, None));
                        view.text = text.into();
                        view.image = image;
                        view.loading = false;
                        gui.notify_browser(cx);
                        if gui.photo_fullscreen() {
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        }
    }

    fn step_photo(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(view) = &self.file_view else {
            return;
        };
        if view.loading || view.edge == Some(back) || (!view.preview && view.grid.is_none()) {
            return;
        }
        let pos = if let Some(grid) = &view.grid {
            let Some(tile) = (if back { grid.first() } else { grid.last() }) else {
                return;
            };
            tile.position
        } else {
            view.position
        };
        self.gallery_page(pos + usize::from(!back), back, view.grid.is_some(), cx);
    }

    pub(super) fn gallery_page(
        &mut self,
        start: usize,
        back: bool,
        grid: bool,
        cx: &mut Context<Self>,
    ) {
        if self.locked() {
            return;
        }
        let view = self.file_view.get_or_insert_with(FileView::default);
        let photos = grid || view.browsing_photos();
        let limit = if grid { PAGE } else { 1 };
        let scan = self.state.browser().gallery_job(start, back, limit, photos);
        view.loading = true;
        if !view.preview && view.grid.is_none() {
            view.grid = Some(Vec::new());
        }
        let stop = view.stop.clone();
        self.notify_browser(cx);
        let task = cx
            .background_executor()
            .spawn(async move { (scan(&stop), stop) });
        cx.spawn(async move |weak, cx| {
            let (page, stop) = task.await;
            let _ = weak.update(cx, |gui, cx| {
                let Some(view) = &mut gui.file_view else {
                    return;
                };
                if !Arc::ptr_eq(&view.stop, &stop) {
                    return;
                }
                view.loading = false;
                gui.notify_browser(cx);
                cx.notify();
                match page {
                    Err(e) => gui.state.fail(e),
                    Ok(entries) if entries.is_empty() => {
                        if let Some(view) = &mut gui.file_view {
                            view.edge = Some(back);
                        }
                    }
                    Ok(entries) if grid => gui.load_tiles(entries, cx),
                    Ok(entries) => gui.view_file(entries[0].0, entries[0].1, true, cx),
                }
            });
        })
        .detach();
    }

    fn load_tiles(&mut self, entries: Vec<(usize, usize)>, cx: &mut Context<Self>) {
        let mut tiles = Vec::new();
        let mut jobs = Vec::new();
        for (position, index) in entries {
            let Some(entry) = self.file_properties(index, cx) else {
                return;
            };
            let name = entry
                .path
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .escape_debug()
                .to_string();
            tiles.push(Tile {
                position,
                index,
                name,
                image: None,
                error: None,
            });
            jobs.push(self.state.file_preview(index));
        }
        self.clear_file(cx);
        let mut view = FileView::default();
        view.grid = Some(tiles);
        view.loading = true;
        let stop = view.stop.clone();
        self.file_view = Some(view);
        self.notify_browser(cx);
        let executor = cx.background_executor().clone();
        let unsupported = self.state.language.text(Key::FileUnsupported);
        cx.spawn(async move |weak, cx| {
            for (slot, job) in jobs.into_iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let cancel = stop.clone();
                let result = executor
                    .spawn(async move {
                        let read = job?.ok_or_else(|| unsupported.to_string())?;
                        match read(&cancel)? {
                            FilePreview::Image(image) => Ok(texture(
                                image::DynamicImage::ImageRgba8(image)
                                    .thumbnail(240, 160)
                                    .into_rgba8(),
                            )),
                            FilePreview::Text(_) => Err(unsupported.to_string()),
                        }
                    })
                    .await;
                let _ = weak.update(cx, |gui, cx| {
                    if let Some(view) = &mut gui.file_view
                        && Arc::ptr_eq(&view.stop, &stop)
                        && let Some(tiles) = &mut view.grid
                    {
                        match result {
                            Ok(image) => tiles[slot].image = Some(image),
                            Err(error) => tiles[slot].error = Some(error),
                        }
                        view.loading = slot + 1 < tiles.len();
                        gui.notify_browser(cx);
                        if gui.photo_fullscreen() {
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn zoom_photo(&mut self, step: i32, cx: &mut Context<Self>) {
        if let Some(view) = &mut self.file_view {
            view.zoom = match step {
                0 => None,
                100 => Some(100),
                _ => Some((i32::from(view.zoom.unwrap_or(100)) + step).clamp(25, 400) as u16),
            };
            self.notify_browser(cx);
        }
    }

    pub(super) fn gallery_view(&self, view: &FileView, cx: &mut Context<Self>) -> Div {
        let l = self.state.language;
        let mut tools = h_flex()
            .flex_row_dir(cx)
            .flex_wrap()
            .flex_shrink_0()
            .p_1()
            .gap_1();
        if view.preview || view.grid.is_some() {
            for (id, label, back) in [("prev-photo", "←", true), ("next-photo", "→", false)] {
                tools = tools.child(
                    Button::new(id)
                        .small()
                        .outline()
                        .label(label)
                        .disabled(self.locked() || view.loading || view.edge == Some(back))
                        .on_click(cx.listener(move |g, _, _, cx| g.step_photo(back, cx))),
                );
            }
        }
        if view.preview {
            let index = view.index;
            let name = view.path.rsplit('/').next().unwrap_or_default().to_owned();
            let selected = self.state.browser().is_selected(index);
            tools =
                tools
                    .child(
                        Checkbox::new("mark-photo")
                            .checked(selected)
                            .label(l.text(Key::FileToggleSelection))
                            .disabled(self.locked())
                            .on_click(cx.listener(move |g, _, _, cx| {
                                g.tree_action(Action::Select(index), cx)
                            })),
                    )
                    .child(
                        Button::new("extract-photo")
                            .small()
                            .outline()
                            .label(l.text(Key::GalleryExtract))
                            .disabled(self.locked() || view.loading)
                            .on_click(cx.listener(move |g, _, w, cx| {
                                if g.photo_fullscreen() {
                                    g.toggle_photo(w, cx);
                                }
                                g.pick(Target::Preview(index, name.clone()), w, cx);
                            })),
                    );
        }
        if let Some(image) = &view.image {
            let size = image.size(0);
            let pos = view.position;
            tools = tools.child(
                Button::new("back-to-grid")
                    .small()
                    .outline()
                    .label(l.text(Key::Gallery))
                    .disabled(view.loading || self.locked())
                    .on_click(cx.listener(move |g, _, w, cx| {
                        if g.photo_fullscreen() {
                            g.toggle_photo(w, cx);
                        }
                        g.gallery_page(pos, false, true, cx);
                    })),
            );
            for (id, label, step) in [
                ("smaller", "−", -25),
                ("natural", "100%", 100),
                ("larger", "+", 25),
                ("fit", l.text(Key::GalleryFit), 0),
            ] {
                tools = tools.child(
                    Button::new(id)
                        .small()
                        .outline()
                        .label(label)
                        .on_click(cx.listener(move |g, _, _, cx| g.zoom_photo(step, cx))),
                );
            }
            tools = tools
                .child(
                    Button::new("fullscreen")
                        .small()
                        .outline()
                        .label("F11")
                        .on_click(cx.listener(|g, _, w, cx| g.toggle_photo(w, cx))),
                )
                .child(format!(
                    "{} × {} px  {}",
                    size.width.0,
                    size.height.0,
                    view.zoom
                        .map_or_else(String::new, |scale| format!("{scale}%"))
                ));
        }
        let mut title = if view.grid.is_some() {
            l.text(Key::Gallery).to_owned()
        } else {
            view.path.escape_debug().to_string()
        };
        if let Some(size) = view.bytes {
            title.push_str(&format!("   {size} B"));
        }
        let header = h_flex()
            .flex_row_dir(cx)
            .p_1()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(view.loading, |h| h.child(l.text(Key::RunningInspect)))
            .child(
                Button::new("close-file")
                    .small()
                    .label(l.text(Key::ClosePanel))
                    .on_click(cx.listener(|g, _, w, cx| g.close_file(w, cx))),
            );
        let body = if let Some(tiles) = &view.grid {
            let mut rows = v_flex().gap_2().p_2();
            if tiles.is_empty() && !view.loading {
                rows = rows.child(l.text(Key::GalleryEmpty));
            }
            for group in tiles.chunks(3) {
                let mut row = h_flex().w_full().gap_2();
                for tile in group {
                    let index = tile.index;
                    let position = tile.position;
                    let picture = if let Some(image) = &tile.image {
                        fitted_image(image)
                    } else {
                        div()
                            .text_xs()
                            .overflow_hidden()
                            .child(
                                tile.error
                                    .clone()
                                    .unwrap_or_else(|| l.text(Key::RunningInspect).to_owned()),
                            )
                            .into_any_element()
                    };
                    row = row.child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .id(("thumb", index))
                                    .relative()
                                    .overflow_hidden()
                                    .h(px(135.))
                                    .w_full()
                                    .cursor_pointer()
                                    .child(picture)
                                    .on_click(cx.listener(move |g, _, _, cx| {
                                        g.view_file(position, index, true, cx)
                                    })),
                            )
                            .child(
                                h_flex()
                                    .p_1()
                                    .gap_1()
                                    .child(
                                        Checkbox::new(("mark-thumb", index))
                                            .checked(self.state.browser().is_selected(index))
                                            .disabled(self.locked())
                                            .on_click(cx.listener(move |g, _, _, cx| {
                                                g.tree_action(Action::Select(index), cx)
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .child(tile.name.clone()),
                                    ),
                            ),
                    );
                }
                for _ in group.len()..3 {
                    row = row.child(div().flex_1().min_w_0());
                }
                rows = rows.child(row);
            }
            div()
                .size_full()
                .overflow_y_scrollbar()
                .child(rows)
                .into_any_element()
        } else if let Some(image) = &view.image {
            let picture = if let Some(scale) = view.zoom {
                let scale = f32::from(scale) / 100.;
                let size = image.size(0);
                div()
                    .size_full()
                    .overflow_scrollbar()
                    .child(
                        img(image.clone())
                            .flex_none()
                            .w(px(size.width.0 as f32 * scale))
                            .h(px(size.height.0 as f32 * scale)),
                    )
                    .into_any_element()
            } else {
                fitted_image(image)
            };
            div()
                .relative()
                .overflow_hidden()
                .size_full()
                .child(picture)
                .on_scroll(cx.listener(|g, event: &gpui_kit::ScrollEvent, _, cx| {
                    let delta = event.delta.pixel_delta(px(16.)).y;
                    if event.modifiers.control && delta != px(0.) {
                        g.zoom_photo(if delta > px(0.) { 25 } else { -25 }, cx);
                        cx.stop_propagation();
                    }
                }))
                .into_any_element()
        } else {
            div()
                .size_full()
                .overflow_y_scrollbar()
                .child(
                    div()
                        .p_3()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_sm()
                        .child(view.text.clone()),
                )
                .into_any_element()
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(header)
            .child(tools)
            .child(div().flex_1().min_h_0().child(body))
    }
}
