//! Asynchronous system prompts. A cancellation must never start a job.
use super::*;
use gpui_kit::PathPromptOptions;

#[derive(Clone)]
pub(super) enum Target {
    Field(Field),
    Report(Export),
    Setting(fn(&mut crate::advanced::Options) -> &mut String),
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
            Target::Field(f) => Some(*f),
            Target::Report(_) | Target::Setting(_) => None,
        };
        let suggested = match &target {
            Target::Report(Export::Files) => "files.txt",
            Target::Report(Export::Json) => "metadata.json",
            Target::Report(Export::Raw) => "raw-metadata.json",
            Target::Report(Export::Sha256) => "checksums.txt",
            Target::Field(f) => self.state.field(*f),
            Target::Setting(_) => "",
        };
        let initial = PathBuf::from(suggested);
        let save = matches!(
            target,
            Target::Report(_) | Target::Field(Field::Archive | Field::Destination)
        );
        let folder = matches!(field, Some(Field::Mountpoint))
            || (field == Some(Field::Source) && !self.state.options.recompress);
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
            cx.spawn(async move |_, _| {
                rx.await
                    .ok()
                    .and_then(Result::ok)
                    .map(|paths| paths.and_then(|mut v| v.pop()))
            })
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
                        Target::Report(kind) => gui.start(window, cx, |s| s.export(kind, path)),
                        Target::Field(Field::Image) if gui.state.page == Page::Inspect => {
                            gui.open_image(path, window, cx)
                        }
                        Target::Field(Field::Image) => {
                            gui.state.open_image(path);
                            gui.sync_image(window, cx);
                        }
                        Target::Setting(value) => {
                            *value(&mut gui.state.options) = path;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_absolute_utf8_paths_reach_the_form() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let l = Language::English;
        assert!(local("relative".into(), l).is_err());
        assert!(local(OsString::from_vec(vec![b'/', 255]).into(), l).is_err());
        assert_eq!(local("/tmp/путь".into(), l).unwrap(), "/tmp/путь");
    }
}
