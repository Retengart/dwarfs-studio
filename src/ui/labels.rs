use crate::locale::Key;
use crate::locale::Language;
use crate::operations::Inspect;
use crate::state::{Action, Field, Page, State, Status};

pub fn system_language() -> Language {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    language_for_locale(&locale)
}

fn language_for_locale(locale: &str) -> Language {
    let mut tag = locale
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .replace('_', "-")
        .to_ascii_lowercase();
    let bare_language = !tag.contains('-');
    loop {
        if let Some(lang) = Language::ALL.into_iter().find(|lang| lang.code() == tag) {
            return lang;
        }
        // Never map an explicit Traditional Chinese locale to Simplified Chinese.
        let alias = match tag.as_str() {
            "pt" => Some("pt-br"),
            "zh-hans" | "zh-sg" => Some("zh-cn"),
            "zh" if bare_language => Some("zh-cn"),
            _ => None,
        };
        if let Some(code) = alias
            && let Some(lang) = Language::ALL.into_iter().find(|lang| lang.code() == code)
        {
            return lang;
        }
        let Some(end) = tag.rfind('-') else {
            return Language::English;
        };
        tag.truncate(end);
    }
}

pub trait Label {
    fn label_in(self, l: Language) -> &'static str;
}
impl Label for Page {
    fn label_in(self, l: Language) -> &'static str {
        match self {
            Self::Pack => l.text(Key::NavCreate),
            Self::Inspect => l.text(Key::NavInspect),
            Self::Extract => l.text(Key::NavExtract),
            Self::Mount => l.text(Key::NavMount),
            Self::Attributes => l.text(Key::NavAttributes),
        }
    }
}
pub fn heading(p: Page, l: Language) -> &'static str {
    match p {
        Page::Pack => l.text(Key::TitleCreate),
        Page::Inspect => l.text(Key::TitleInspect),
        Page::Extract => l.text(Key::TitleExtract),
        Page::Mount => l.text(Key::TitleMount),
        Page::Attributes => l.text(Key::TitleAttributes),
    }
}
pub fn hint(p: Page, l: Language) -> &'static str {
    match p {
        Page::Pack => l.text(Key::HintCreate),
        Page::Inspect => l.text(Key::HintInspect),
        Page::Extract => l.text(Key::HintExtract),
        Page::Mount => l.text(Key::HintMount),
        Page::Attributes => l.text(Key::HintAttributes),
    }
}
impl Label for Field {
    fn label_in(self, l: Language) -> &'static str {
        l.text(match self {
            Self::Source => Key::FieldSource,
            Self::Archive => Key::FieldArchive,
            Self::Level => Key::FieldLevel,
            Self::Image => Key::FieldImage,
            Self::Destination => Key::FieldDestination,
            Self::Pattern => Key::FieldPattern,
            Self::Mountpoint => Key::FieldMountpoint,
            Self::LocalPath => Key::FieldLocalPath,
            Self::Attribute => Key::FieldAttribute,
        })
    }
}
pub(super) fn operation_label(state: &State, action: Action) -> &'static str {
    let l = state.language;
    match action {
        Action::Pack if state.options().recompress => l.text(Key::SaveCopy),
        Action::Extract
            if state.options().archive.is_empty() && state.options().directories_only =>
        {
            l.text(Key::ExtractDirectoriesOnly)
        }
        Action::Extract if state.browser().selected_count() > 0 => l.text(Key::TreeExtract),
        Action::Extract if state.field(Field::Pattern).is_empty() => l.text(Key::ExtractAll),
        _ => action.label_in(l),
    }
}
impl Label for Action {
    fn label_in(self, l: Language) -> &'static str {
        l.text(match self {
            Self::Pack => Key::ActionPack,
            Self::Inspect(Inspect::Summary) => Key::ActionInfo,
            Self::Inspect(Inspect::List) => Key::ActionList,
            Self::Inspect(Inspect::Json) => return "JSON",
            Self::Inspect(Inspect::Sha256) => Key::Checksums,
            Self::Inspect(Inspect::Raw) => Key::RawMetadata,
            Self::Inspect(Inspect::Verify) => Key::ActionVerify,
            Self::Extract => Key::ActionExtract,
            Self::Mount => Key::ActionMount,
            Self::Unmount => Key::ActionUnmount,
            Self::ListAttributes => Key::ActionListAttributes,
            Self::ReadAttribute => Key::ActionReadAttribute,
        })
    }
}
impl Label for Status {
    fn label_in(self, l: Language) -> &'static str {
        match self {
            Self::Ready => l.text(Key::StatusReady),
            Self::Running(label) => l.text(label),
            Self::Cancelling => l.text(Key::StatusCancelling),
            Self::Cancelled => l.text(Key::StatusCancelled),
            Self::NoMatches => l.text(Key::NoMatches),
            Self::Partial => l.text(Key::StatusPartial),
            Self::Done => l.text(Key::StatusDone),
            Self::Warnings => l.text(Key::StatusWarnings),
            Self::RecoveryRequired(_) => l.text(Key::ImageIntegrityError),
            Self::Failed => l.text(Key::StatusFailed),
        }
    }
}

#[test]
fn regional_locales_and_posix_fallback() {
    for (locale, expected) in [
        ("de_AT.UTF-8", Language::German),
        ("RU-ru", Language::Russian),
        ("ru@cyrillic", Language::Russian),
        ("C", Language::English),
        ("unknown_ZZ", Language::English),
    ] {
        assert_eq!(language_for_locale(locale), expected);
    }
}

#[test]
fn every_embedded_language_can_be_selected_by_its_system_locale() {
    for lang in Language::ALL {
        let locale = format!("{}.UTF-8", lang.code().replace('-', "_"));
        assert_eq!(language_for_locale(&locale), lang);
        assert!(!lang.text(Key::LanguageName).trim().is_empty());
    }
}

#[test]
fn regional_catalogs_match_system_language_and_script() {
    assert_ne!(language_for_locale("zh-Hant-TW").code(), "zh-cn");
    for (locale, expected) in [
        ("pt_BR.UTF-8", "pt-br"),
        ("pt", "pt-br"),
        ("zh", "zh-cn"),
        ("zh.UTF-8", "zh-cn"),
        ("zh_SG.UTF-8", "zh-cn"),
        ("zh-Hans-CN", "zh-cn"),
        ("es_MX.UTF-8", "es"),
        ("ar_EG.UTF-8", "ar"),
        ("hi_IN.UTF-8", "hi"),
        ("uk_UA.UTF-8", "uk"),
    ] {
        assert_eq!(language_for_locale(locale).code(), expected, "{locale}");
    }
}
