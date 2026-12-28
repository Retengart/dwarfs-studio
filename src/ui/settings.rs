//! GPUI controls for the same typed settings used by the command builders.
use super::*;
use crate::{
    advanced::{CHECKSUMS, CODECS, FORMATS, MLOCK, Options, PACK_METADATA, RECOMPRESS_MODES, TIDY},
    locale::Key,
    state::{Field, Page},
};
use gpui_kit::{
    AppContext, Subscription,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        switch::Switch,
        v_flex,
    },
};

struct Editor {
    key: Key,
    input: Entity<InputState>,
    value: fn(&mut Options) -> &mut String,
    _listener: Subscription,
}

pub(super) struct Settings {
    fields: Vec<Editor>,
    name: Entity<InputState>,
}

impl Settings {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Gui>) -> Self {
        let mut editor = |key, hint: &'static str, value: fn(&mut Options) -> &mut String| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let listener = cx.subscribe_in(&input, window, move |gui, field, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = field.read(cx).value().to_string();
                    if key == Key::AdvOffset {
                        gui.update_offset(text, window, cx);
                    } else {
                        gui.state.edit_options(|o| *value(o) = text);
                    }
                    cx.notify();
                }
            });
            Editor {
                key,
                input,
                value,
                _listener: listener,
            }
        };
        let fields = vec![
            editor(Key::AdvHotnessList, "/home/user/hot.txt", |o| {
                &mut o.hotness_list
            }),
            editor(Key::AdvRecompressCategories, "hotness,binary/elf", |o| {
                &mut o.recompress_categories
            }),
            editor(Key::AdvInputList, "/home/user/list.txt", |o| {
                &mut o.input_list
            }),
            editor(Key::AdvHeader, "/home/user/header.bin", |o| &mut o.header),
            editor(
                Key::AdvCategories,
                "fits,pcmaudio,binary,incompressible",
                |o| &mut o.categories,
            ),
            editor(Key::AdvFileHash, "none, xxh3-128, sha256, sha512", |o| {
                &mut o.file_hash
            }),
            editor(
                Key::AdvOrder,
                "none, path, revpath, similarity, nilsimsa",
                |o| &mut o.order,
            ),
            editor(Key::AdvResolution, "1s", |o| &mut o.resolution),
            editor(Key::AdvOffset, "auto", |o| &mut o.offset),
            editor(Key::AdvDiskWriters, "0–256", |o| &mut o.disk_writers),
            editor(Key::AdvArchiveFilter, "xz, zstd, lz4", |o| {
                &mut o.archive_filter
            }),
            editor(Key::AdvArchiveLevel, "0–9", |o| &mut o.archive_level),
            editor(Key::AdvWorkers, "auto", |o| &mut o.workers),
            editor(Key::AdvScanners, "1–256", |o| &mut o.scanner_workers),
            editor(Key::AdvSegmenters, "1–256", |o| &mut o.segmenter_workers),
            editor(Key::AdvNiceness, "0–19", |o| &mut o.niceness),
            editor(Key::AdvWindowSize, "0–24", |o| &mut o.window_size),
            editor(Key::AdvWindowStep, "0–8", |o| &mut o.window_step),
            editor(Key::AdvLookback, "0–10", |o| &mut o.lookback),
            editor(Key::AdvPreload, "hotness", |o| &mut o.preload_category),
            editor(Key::AdvImageSize, "—", |o| &mut o.image_size),
            editor(Key::AdvSeqDetector, "0–65536", |o| &mut o.seq_detector),
            editor(Key::AdvTidyInterval, "300", |o| &mut o.tidy_interval),
            editor(Key::AdvTidyMaxAge, "600", |o| &mut o.tidy_max_age),
            editor(Key::AdvMountUid, "—", |o| &mut o.mount_uid),
            editor(Key::AdvMountGid, "—", |o| &mut o.mount_gid),
            editor(Key::AdvMountBlock, "512", |o| &mut o.mount_block),
            editor(Key::AdvMemory, "auto", |o| &mut o.memory),
            editor(Key::AdvCache, "auto", |o| &mut o.cache),
            editor(Key::AdvReadahead, "0", |o| &mut o.readahead),
            editor(Key::AdvFilters, "- .git/; - *.tmp", |o| &mut o.filters),
            editor(Key::AdvBits, "10–30", |o| &mut o.bits),
            editor(Key::AdvTime, "—", |o| &mut o.timestamp),
            editor(Key::AdvOwner, "—", |o| &mut o.owner),
            editor(Key::AdvGroup, "—", |o| &mut o.group),
        ];
        Self {
            fields,
            name: cx.new(|cx| InputState::new(window, cx)),
        }
    }
}

impl Gui {
    fn update_offset(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.set_image_offset(value) {
            self.reset_tree_view(window, cx);
            self.search
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.sync_output(window, cx);
        }
    }

    pub(super) fn read_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.state.edit_options(|o| {
            for field in &self.settings.fields {
                *(field.value)(o) = field.input.read(cx).value().to_string();
            }
        });
        if changed {
            self.reset_tree_view(window, cx);
            self.search
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.sync_output(window, cx);
        }
    }

    pub(super) fn sync_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut options = self.state.options().clone();
        for field in &self.settings.fields {
            let value = (field.value)(&mut options);
            if field.input.read(cx).value().as_str() != value.as_str() {
                field
                    .input
                    .update(cx, |input, cx| input.set_value(value.clone(), window, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn advanced_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let state = &self.state;
        let l = state.language;
        let busy = self.locked();
        let o = state.options();
        let mut panel = v_flex().gap_3().w_full().min_w_0();
        let mut choices = Vec::new();
        let mut switches = Vec::new();
        match state.page {
            Page::Pack => {
                panel = panel.child(
                    Switch::new("recompress")
                        .small()
                        .checked(o.recompress)
                        .label(l.text(Key::AdvRecompress))
                        .disabled(busy)
                        .on_change(cx.listener(|gui, on: &bool, _, cx| {
                            gui.state.edit_options(|o| o.recompress = *on);
                            cx.notify();
                        })),
                );
                if o.recompress {
                    choices.push((Key::AdvMode, RECOMPRESS_MODES, o.recompress_mode.as_str()));
                    switches.push((Key::AdvRemoveHeader, o.remove_header));
                    switches.push((Key::AdvRebuild, o.rebuild_metadata));
                    switches.push((Key::AdvChangeBlock, o.change_block_size));
                    if o.rewrite_conflict() {
                        panel = panel.child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().danger)
                                .child(l.text(Key::AdvModeConflict)),
                        );
                    }
                } else {
                    switches.push((Key::AdvRemoveEmpty, o.remove_empty));
                    switches.push((Key::AdvNoSparse, o.no_sparse));
                }
                if o.writes_blocks() {
                    choices.push((Key::AdvCodec, CODECS, o.codec.as_str()));
                }
                if o.writes_metadata() {
                    choices.push((Key::AdvMetadataCodec, CODECS, o.metadata_codec.as_str()));
                    choices.push((Key::AdvSchemaCodec, CODECS, o.schema_codec.as_str()));
                }
                if o.custom_metadata() {
                    choices.push((
                        Key::AdvPackMetadata,
                        PACK_METADATA,
                        o.pack_metadata.as_str(),
                    ));
                    switches.push((Key::AdvKeep, o.keep_times));
                    switches.push((Key::AdvPermissions, o.normalize_permissions));
                }
            }
            Page::Inspect => choices.push((Key::AdvChecksum, CHECKSUMS, o.checksum.as_str())),
            Page::Extract => {
                switches.push((Key::ExtractVerifyImage, o.verify_before_extract));
                if o.archive.is_empty() {
                    switches.push((Key::ExtractDirectoriesOnly, o.directories_only));
                    if !o.directories_only {
                        switches.push((Key::ExtractVerify, o.verify_extract));
                        switches.push((Key::ExtractPrivate, o.private_extract));
                        switches.push((Key::ExtractResetTimes, o.reset_times));
                    }
                }
                if !o.directories_only || !o.archive.is_empty() {
                    choices.push((
                        Key::AdvFormat,
                        FORMATS,
                        if o.archive.is_empty() {
                            FORMATS[0]
                        } else {
                            &o.archive
                        },
                    ));
                }
            }
            Page::Mount => {
                choices.push((Key::AdvMlock, MLOCK, o.mlock.as_str()));
                choices.push((Key::AdvTidy, TIDY, o.tidy_strategy.as_str()));
                switches.push((Key::AdvIgnoreCase, o.case_insensitive));
                switches.push((Key::AdvNoCacheFiles, o.no_cache_files));
                switches.push((Key::AdvCacheSparse, o.cache_sparse));
            }
            Page::Attributes => {}
        }
        for (key, values, selected) in choices {
            panel = panel
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(l.text(key)),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .children(values.iter().enumerate().map(|(index, &value)| {
                            let label = if key == Key::AdvMode {
                                l.text(
                                    [
                                        Key::AdvModeAll,
                                        Key::AdvModeBlock,
                                        Key::AdvModeMetadata,
                                        Key::AdvModeNone,
                                    ][index],
                                )
                            } else {
                                value
                            };
                            let button = Button::new((l.text(key), index))
                                .label(label)
                                .small()
                                .disabled(busy)
                                .aria_selected(value == selected);
                            let button = if value == selected {
                                button.primary()
                            } else {
                                button.outline()
                            };
                            button.on_click(cx.listener(move |gui, _, _, cx| {
                                gui.state.edit_options(|options| match key {
                                    Key::AdvMode => options.recompress_mode = value.into(),
                                    Key::AdvMlock => options.mlock = value.into(),
                                    Key::AdvTidy => options.tidy_strategy = value.into(),
                                    Key::AdvSchemaCodec => options.schema_codec = value.into(),
                                    Key::AdvMetadataCodec => options.metadata_codec = value.into(),
                                    Key::AdvPackMetadata => options.pack_metadata = value.into(),
                                    Key::AdvCodec => options.codec = value.into(),
                                    Key::AdvChecksum => options.checksum = value.into(),
                                    Key::AdvFormat => {
                                        options.archive = if index == 0 {
                                            String::new()
                                        } else {
                                            value.into()
                                        }
                                    }
                                    _ => unreachable!(),
                                });
                                cx.notify();
                            }))
                        }))
                        .flex_row_dir(cx),
                );
        }
        for (key, checked) in switches {
            panel = panel.child(
                Switch::new(("advanced-switch", key as usize))
                    .small()
                    .checked(checked)
                    .label(l.text(key))
                    .disabled(busy)
                    .on_change(cx.listener(move |gui, on: &bool, _, cx| {
                        gui.state.edit_options(|o| match key {
                            Key::ExtractDirectoriesOnly => o.directories_only = *on,
                            Key::ExtractVerifyImage => o.verify_before_extract = *on,
                            Key::ExtractVerify => o.verify_extract = *on,
                            Key::ExtractPrivate => o.private_extract = *on,
                            Key::ExtractResetTimes => o.reset_times = *on,
                            Key::AdvRemoveHeader => o.remove_header = *on,
                            Key::AdvRebuild => o.rebuild_metadata = *on,
                            Key::AdvChangeBlock => o.change_block_size = *on,
                            Key::AdvNoSparse => o.no_sparse = *on,
                            Key::AdvRemoveEmpty => o.remove_empty = *on,
                            Key::AdvKeep => o.keep_times = *on,
                            Key::AdvPermissions => o.normalize_permissions = *on,
                            Key::AdvIgnoreCase => o.case_insensitive = *on,
                            Key::AdvNoCacheFiles => o.no_cache_files = *on,
                            Key::AdvCacheSparse => o.cache_sparse = *on,
                            _ => unreachable!(),
                        });
                        cx.notify();
                    })),
            );
            if key == Key::ExtractVerifyImage {
                panel = panel.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(l.text(Key::ExtractVerifyImageHint)),
                );
            }
        }
        for field in &self.settings.fields {
            let show = match field.key {
                Key::AdvWorkers => state.page != Page::Attributes,
                Key::AdvMemory | Key::AdvNiceness => state.page == Page::Pack,
                Key::AdvBits => state.page == Page::Pack && (!o.recompress || o.change_block_size),
                Key::AdvTime | Key::AdvResolution | Key::AdvOwner | Key::AdvGroup => {
                    state.page == Page::Pack && o.custom_metadata()
                }
                Key::AdvRecompressCategories => {
                    state.page == Page::Pack
                        && o.recompress
                        && ((o.writes_blocks() && !o.change_block_size)
                            || !o.recompress_categories.is_empty())
                }
                Key::AdvTidyInterval => state.page == Page::Mount && o.tidy_strategy != "none",
                Key::AdvTidyMaxAge => state.page == Page::Mount && o.tidy_strategy == "time",
                Key::AdvPreload
                | Key::AdvImageSize
                | Key::AdvSeqDetector
                | Key::AdvMountUid
                | Key::AdvMountGid
                | Key::AdvMountBlock => state.page == Page::Mount,
                Key::AdvDiskWriters => {
                    state.page == Page::Extract && o.archive.is_empty() && !o.directories_only
                }
                Key::AdvArchiveFilter | Key::AdvArchiveLevel => {
                    state.page == Page::Extract && !o.archive.is_empty()
                }
                Key::AdvOffset | Key::AdvCache => {
                    matches!(state.page, Page::Extract | Page::Inspect | Page::Mount)
                }
                Key::AdvReadahead => state.page == Page::Mount,
                _ => state.page == Page::Pack && !o.recompress,
            };
            if !show {
                continue;
            }
            let label = l.text(field.key);
            let input = Input::new(&field.input)
                .small()
                .aria_label(label)
                .disabled(busy);
            if matches!(
                field.key,
                Key::AdvFilters
                    | Key::AdvPreload
                    | Key::AdvHotnessList
                    | Key::AdvRecompressCategories
                    | Key::AdvInputList
                    | Key::AdvHeader
                    | Key::AdvCategories
                    | Key::AdvOrder
                    | Key::AdvFileHash
                    | Key::AdvArchiveFilter
            ) {
                let mut title = h_flex()
                    .flex_row_dir(cx)
                    .gap_1()
                    .child(div().min_w_0().flex_1().text_sm().child(label));
                if matches!(
                    field.key,
                    Key::AdvHotnessList | Key::AdvInputList | Key::AdvHeader
                ) {
                    let value = field.value;
                    title = title.child(
                        Button::new(("choose-setting", field.key as usize))
                            .small()
                            .outline()
                            .disabled(busy)
                            .label(l.text(Key::Browse))
                            .on_click(cx.listener(move |gui, _, window, cx| {
                                gui.pick(picker::Target::Setting(value), window, cx)
                            })),
                    );
                }
                panel = panel.child(v_flex().gap_1().child(title).child(input));
            } else {
                panel = panel.child(
                    h_flex()
                        .flex_row_dir(cx)
                        .gap_2()
                        .child(div().min_w_0().flex_1().text_sm().child(label))
                        .child(div().w(px(102.)).child(input)),
                );
            }
        }
        panel
    }

    pub(super) fn save_library(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut library::Library) + Send + 'static,
    ) {
        self.schedule_save(window, cx, Box::new(move || library::Library::edit(edit)));
    }

    // One writer per window, so a slow fsync cannot reorder successive preferences.
    pub(super) fn schedule_save(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        save: Save,
    ) {
        if self.saving {
            self.saves.push_back(save);
            return;
        }
        self.saving = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move { save() });
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await;
            let _ = weak.update_in(cx, |gui, window, cx| {
                gui.saving = false;
                match result {
                    Ok(library) => gui.library = library,
                    Err(error) => {
                        gui.notice = Some(error.to_string());
                        gui.close_after_save = false;
                    }
                }
                if let Some(next) = gui.saves.pop_front() {
                    gui.schedule_save(window, cx, next);
                } else if gui.close_after_save {
                    window.remove_window();
                    return;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_profile(
        &mut self,
        name: String,
        level: String,
        options: Options,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings
            .name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        self.state.set_field(Field::Level, level);
        self.update_offset(options.offset.clone(), window, cx);
        self.state.edit_options(|o| *o = options);
        self.sync_settings(window, cx);
    }

    pub(super) fn profile_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + 'static {
        let busy = self.locked();
        let l = self.state.language;
        let mut panel = v_flex()
            .gap_2()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(l.text(Key::Profile)),
            )
            .child(
                Input::new(&self.settings.name)
                    .aria_label(l.text(Key::Profile))
                    .small()
                    .disabled(busy),
            )
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_1()
                    .flex_wrap()
                    .child(
                        Button::new("save-profile")
                            .small()
                            .primary()
                            .disabled(busy)
                            .label(l.text(Key::ProfileSave))
                            .on_click(cx.listener(|gui, _, window, cx| {
                                let name = gui.settings.name.read(cx).value().trim().to_owned();
                                if name.is_empty() {
                                    gui.settings
                                        .name
                                        .update(cx, |input, cx| input.focus(window, cx));
                                    return;
                                }
                                gui.read_settings(window, cx);
                                let profile = (
                                    gui.state.field(Field::Level).into(),
                                    gui.state.options().profile(),
                                );
                                gui.save_library(window, cx, move |lib| {
                                    if !profile.1.recompress {
                                        lib.last_profile = Some(name.clone());
                                    }
                                    lib.profiles.insert(name, profile);
                                });
                            })),
                    )
                    .child(
                        Button::new("reset-profile")
                            .small()
                            .ghost()
                            .disabled(busy)
                            .label(l.text(Key::ProfileReset))
                            .on_click(cx.listener(|gui, _, window, cx| {
                                gui.set_profile(
                                    String::new(),
                                    "7".into(),
                                    Options::default(),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
        for (index, name) in self.library.profiles.keys().enumerate() {
            let load = name.clone();
            let delete = name.clone();
            panel = panel.child(
                h_flex()
                    .flex_row_dir(cx)
                    .gap_1()
                    .child(
                        Button::new(("load-profile", index))
                            .small()
                            .outline()
                            .min_w_0()
                            .flex_1()
                            .disabled(busy)
                            .label(name.clone())
                            .on_click(cx.listener(move |gui, _, window, cx| {
                                if let Some((level, options)) =
                                    gui.library.profiles.get(&load).cloned()
                                {
                                    if !options.recompress {
                                        let name = load.clone();
                                        gui.save_library(window, cx, move |lib| {
                                            lib.last_profile = Some(name)
                                        });
                                    }
                                    gui.set_profile(load.clone(), level, options, window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new(("delete-profile", index))
                            .small()
                            .ghost()
                            .disabled(busy)
                            .label(l.text(Key::Remove))
                            .on_click(cx.listener(move |gui, _, window, cx| {
                                let delete = delete.clone();
                                gui.save_library(window, cx, move |lib| {
                                    lib.profiles.remove(&delete);
                                    if lib.last_profile.as_ref() == Some(&delete) {
                                        lib.last_profile = None;
                                    }
                                });
                            })),
                    ),
            );
        }
        panel = panel.child(
            div()
                .mt_1()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    Switch::new("remember-images")
                        .small()
                        .checked(self.library.remember)
                        .label(l.text(Key::Remember))
                        .disabled(busy)
                        .on_change(cx.listener(|gui, on: &bool, window, cx| {
                            let remember = *on;
                            gui.save_library(window, cx, move |lib| lib.remember = remember);
                        })),
                ),
        );
        for (index, path) in self.library.recent.iter().enumerate() {
            let image = path.clone();
            let name = std::path::Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path);
            panel = panel.child(
                Button::new(("recent-image", index))
                    .small()
                    .ghost()
                    .disabled(busy)
                    .label(name.to_owned())
                    .tooltip(path.clone())
                    .on_click(cx.listener(move |gui, _, window, cx| {
                        gui.open_image(image.clone(), window, cx)
                    })),
            );
        }
        panel
    }
}
