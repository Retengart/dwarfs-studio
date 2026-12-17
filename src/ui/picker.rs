//! XDG file selection runs on the COSMIC executor, outside the command worker.
use super::{App, Msg, labels::Label};
use crate::{
    locale::{Key, Language},
    operations::Export,
    state::Field,
};
use cosmic::{
    app,
    dialog::{
        ashpd,
        file_chooser::{Error, FileFilter, open, save},
    },
};
use std::path::PathBuf;

pub(super) enum Target {
    Field(Field),
    Report(Export),
}

impl App {
    pub(super) fn choose(&mut self, target: Target) -> app::Task<Msg> {
        let lang = self.state.language;
        let (field, title, initial) = match &target {
            Target::Field(f) => (
                Some(*f),
                f.label_in(lang),
                PathBuf::from(self.state.field(*f)),
            ),
            Target::Report(kind) => (
                None,
                lang.text(Key::SaveReport),
                PathBuf::from(match kind {
                    Export::Files => "files.txt",
                    Export::Sha256 => "checksums.sha256",
                    Export::Json => "metadata.json",
                }),
            ),
        };
        self.picker = Some(target);
        cosmic::task::future(async move {
            Msg::Selected(selection(request(field, title, initial, lang).await, lang))
        })
    }
}

fn selection(
    result: Result<Option<PathBuf>, Error>,
    lang: Language,
) -> Result<Option<String>, String> {
    match result {
        Ok(Some(path)) if path.is_absolute() => path
            .into_os_string()
            .into_string()
            .map(Some)
            .map_err(|_| lang.text(Key::Utf8).into()),
        Ok(None)
        | Err(
            Error::Cancelled
            | Error::Save(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)),
        ) => Ok(None),
        _ => Err(lang.text(Key::PickerError).into()),
    }
}

async fn request(
    field: Option<Field>,
    title: &str,
    initial: PathBuf,
    lang: Language,
) -> Result<Option<PathBuf>, Error> {
    let images = || {
        FileFilter::new(lang.text(Key::Images))
            .glob("*.dwarfs")
            .glob("*.dwfs")
    };
    let all = || FileFilter::new(lang.text(Key::AllFiles)).glob("*");
    if matches!(field, None | Some(Field::Archive | Field::Destination)) {
        let mut dialog = save::Dialog::new().title(title.to_owned());
        if let Some(name) = initial.file_name().and_then(|v| v.to_str()) {
            dialog = dialog.file_name(name.to_owned());
        }
        if let Some(dir) = initial.parent().filter(|d| d.is_absolute()) {
            dialog = dialog.directory(dir.to_owned());
        }
        if field == Some(Field::Archive) {
            dialog = dialog.filter(images()).filter(all());
        }
        let response = dialog.save_file().await?;
        return response
            .url()
            .map(|u| u.to_file_path().map_err(|_| Error::UrlAbsolute))
            .transpose();
    }
    let mut dialog = open::Dialog::new().title(title);
    if field == Some(Field::Image) {
        dialog = dialog.filter(images()).filter(all());
    }
    let response = if matches!(field, Some(Field::Source | Field::Mountpoint)) {
        dialog.open_folder().await?
    } else {
        dialog.open_file().await?
    };
    response
        .url()
        .to_file_path()
        .map(Some)
        .map_err(|_| Error::UrlAbsolute)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_is_not_a_file_error() {
        let lang = Language::English;
        assert_eq!(selection(Err(Error::Cancelled), lang), Ok(None));
        let cancelled = Error::Save(ashpd::Error::Response(
            ashpd::desktop::ResponseError::Cancelled,
        ));
        assert_eq!(selection(Err(cancelled), lang), Ok(None));
    }

    #[test]
    fn only_absolute_local_utf8_paths_reach_the_form() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let lang = Language::English;
        assert!(selection(Ok(Some(PathBuf::from("relative"))), lang).is_err());
        assert!(
            selection(
                Ok(Some(PathBuf::from(OsString::from_vec(vec![b'/', 255])))),
                lang
            )
            .is_err()
        );
        let local = "/tmp/test folder/пример.dwarfs";
        assert_eq!(
            selection(Ok(Some(local.into())), lang),
            Ok(Some(local.into()))
        );
    }
}
