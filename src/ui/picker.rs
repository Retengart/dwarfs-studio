//! Asynchronous system prompts. A cancellation must never start a job.
use super::*;
use gpui_kit::PathPromptOptions;

#[derive(Clone)]
pub(super) enum Target {
    Preview(usize, String),
    OpenImage,
    CompareFolder,
    Manifest,
    ManifestFolder(String),
    CompareHtml,
    CompareExport(bool),
    Field(Field),
    Report(Export),
    PackReport,
    FilterReport,
    Setting(fn(&mut crate::advanced::Options) -> &mut String),
}

fn chosen(paths: Option<Vec<PathBuf>>) -> Option<Option<PathBuf>> {
    match paths {
        None => Some(None), // Explicit cancellation.
        Some(mut paths) => paths.pop().map(Some),
    }
}

fn local(path: PathBuf, l: Language) -> Result<String, String> {
    if !path.is_absolute() {
        return Err(l.text(Key::PickerError).into());
    }
    path.into_os_string()
        .into_string()
        .map_err(|_| l.text(Key::Utf8).to_string())
}

impl Gui {
    pub(super) fn pick(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        let l = self.state.language;
        let field = match &target {
            Target::OpenImage => Some(Field::Image),
            Target::Field(f) => Some(*f),
            Target::Preview(..)
            | Target::CompareExport(_)
            | Target::CompareHtml
            | Target::FilterReport
            | Target::Report(_)
            | Target::PackReport
            | Target::Setting(_)
            | Target::Manifest
            | Target::ManifestFolder(_)
            | Target::CompareFolder => None,
        };
        let suggested = match &target {
            Target::Preview(_, name) => name,
            Target::PackReport => "packing.json",
            Target::CompareHtml => "comparison.html",
            Target::CompareExport(true) => "comparison.json",
            Target::CompareExport(false) => "comparison.csv",
            Target::FilterReport => "filters.jsonl",
            Target::Report(Export::Files) => "files.txt",
            Target::Report(Export::Json) => "metadata.json",
            Target::Report(Export::Raw) => "raw-metadata.json",
            Target::Report(Export::Sha256) => "checksums.txt",
            Target::OpenImage => self.state.field(Field::Image),
            Target::Field(f) => self.state.field(*f),
            Target::Setting(_)
            | Target::Manifest
            | Target::ManifestFolder(_)
            | Target::CompareFolder => "",
        };
        let initial = PathBuf::from(suggested);
        let save = matches!(
            target,
            Target::Preview(..)
                | Target::CompareExport(_)
                | Target::CompareHtml
                | Target::FilterReport
                | Target::PackReport
                | Target::Report(_)
                | Target::Field(Field::Archive | Field::Destination)
        );
        let folder = matches!(target, Target::CompareFolder | Target::ManifestFolder(_))
            || matches!(field, Some(Field::Mountpoint))
            || (field == Some(Field::Source) && !self.state.options().recompress);
        self.picking = true;
        cx.notify();
        let directory = initial
            .parent()
            .filter(|p| p.is_absolute())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        let receiver = if save {
            let name = initial.file_name().and_then(|v| v.to_str());
            let rx = cx.prompt_for_new_path(&directory, name);
            cx.spawn(async move |_, _| rx.await.ok().and_then(Result::ok))
        } else {
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: !folder,
                directories: folder,
                multiple: false,
                prompt: Some(l.text(Key::Browse).into()),
            });
            cx.spawn(async move |_, _| rx.await.ok().and_then(Result::ok).and_then(chosen))
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = receiver.await;
            let _ = this.update_in(cx, |gui, window, cx| {
                gui.picking = false;
                match result
                    .map(|p| p.map(|p| local(p, l)).transpose())
                    .unwrap_or_else(|| Err(l.text(Key::PickerError).to_owned()))
                {
                    Ok(None) => {}
                    Err(e) => {
                        gui.state.fail(e);
                        gui.log = true;
                        gui.sync_output(window, cx);
                    }
                    Ok(Some(path)) => match target {
                        Target::Preview(index, _) => {
                            gui.start(window, cx, |s| s.export_preview(index, path))
                        }
                        Target::CompareHtml => gui.start(window, cx, |s| {
                            s.comparison_view(ComparisonView::Html(path))
                        }),
                        Target::CompareExport(json) => gui.start(window, cx, |s| {
                            s.filter_comparison(None, Some((path, json)))
                        }),
                        Target::PackReport => gui.start(window, cx, |s| s.export_pack(path)),
                        Target::FilterReport => {
                            gui.start(window, cx, |s| s.preview_filters(Some(path)))
                        }
                        Target::Manifest => gui.pick(Target::ManifestFolder(path), window, cx),
                        Target::ManifestFolder(list) => {
                            gui.start(window, cx, |s| s.verify_manifest(list, path))
                        }
                        Target::CompareFolder => gui.start(window, cx, |s| s.compare_folder(path)),
                        Target::Report(kind) => gui.start(window, cx, |s| s.export(kind, path)),
                        Target::OpenImage => gui.open_image(path, window, cx),
                        Target::Field(Field::Image) => gui.commit_image(path, window, cx),
                        Target::Setting(value) => {
                            gui.state.edit_options(|o| *value(o) = path);
                            gui.sync_settings(window, cx);
                        }
                        Target::Field(Field::Archive) => {
                            gui.set_field(Field::Archive, State::archive_name(&path), window, cx)
                        }
                        Target::Field(f) => gui.set_field(f, path, window, cx),
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Gui {
    pub(super) fn pick_batch(&mut self, pack: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        let l = self.state.language;
        let sources = cx.prompt_for_paths(PathPromptOptions {
            files: !pack,
            directories: pack,
            multiple: true,
            prompt: Some(
                l.text(if pack {
                    Key::BatchPack
                } else {
                    Key::BatchVerify
                })
                .into(),
            ),
        });
        self.picking = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let selected = sources.await.ok().and_then(Result::ok);
            let result = match selected {
                Some(Some(paths)) if pack && !paths.is_empty() => {
                    let Ok(folder) = this.update_in(cx, |_, _, cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: Some(l.text(Key::BatchDestination).into()),
                        })
                    }) else {
                        return;
                    };
                    folder
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .and_then(chosen)
                        .map(|dir| dir.map(|output| (paths, Some(output))))
                }
                Some(Some(paths)) if !pack && !paths.is_empty() => Some(Some((paths, None))),
                Some(None) => Some(None),
                _ => None,
            };
            let _ = this.update_in(cx, |g, window, cx| {
                g.picking = false;
                match result {
                    Some(Some((paths, destination))) => {
                        g.notice = None;
                        g.edit_queue(window, cx, |state| state.enqueue_batch(paths, destination));
                    }
                    Some(None) => {}
                    None => g.notice = Some(l.text(Key::PickerError).into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_success_is_not_a_cancelled_picker() {
        assert_eq!(chosen(None), Some(None));
        assert_eq!(chosen(Some(Vec::new())), None);
        assert_eq!(
            chosen(Some(vec!["/tmp/image".into()])),
            Some(Some("/tmp/image".into()))
        );
    }
    #[test]
    fn only_absolute_utf8_paths_reach_the_form() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let l = Language::English;
        assert!(local("relative".into(), l).is_err());
        assert!(local(OsString::from_vec(vec![b'/', 255]).into(), l).is_err());
        assert_eq!(local("/tmp/путь".into(), l).unwrap(), "/tmp/путь");
    }
}
