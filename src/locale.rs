include!(concat!(env!("OUT_DIR"), "/keys.rs"));

use fluent_bundle::{FluentArgs, FluentResource, concurrent::FluentBundle};
use fluent_syntax::ast::PatternElement;
use std::{cell::Cell, path::Path, sync::OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    German,
    Russian,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::German, Self::Russian];

    fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
            Self::Russian => "ru",
        }
    }

    pub(crate) fn text(self, key: Key) -> &'static str {
        CATALOG.text(self, key.id())
    }
}

static CATALOG: Catalog = Catalog::new([
    include_str!("../locales/en/messages.ftl"),
    include_str!("../locales/de/messages.ftl"),
    include_str!("../locales/ru/messages.ftl"),
]);

type Bundle = FluentBundle<FluentResource>;

/// Embedded Fluent resources in Language::ALL order. Each locale is loaded on first use.
struct Catalog {
    files: [&'static str; 3],
    messages: [OnceLock<Option<Bundle>>; 3],
}
impl Catalog {
    const fn new(files: [&'static str; 3]) -> Self {
        Self {
            files,
            messages: [const { OnceLock::new() }; 3],
        }
    }

    fn load(&self, lang: Language) -> Option<&Bundle> {
        let i = lang as usize;
        self.messages[i]
            .get_or_init(|| {
                let resource = FluentResource::try_new(self.files[i].to_owned()).ok()?;
                let mut bundle = Bundle::new_concurrent(vec![lang.code().parse().ok()?]);
                bundle.add_resource(resource).ok()?;
                Some(bundle)
            })
            .as_ref()
    }

    // Labels are plain Fluent text. Borrow them directly from the parsed resource.
    fn label(&self, lang: Language, key: &str) -> Option<&str> {
        let message = self.load(lang)?.get_message(key)?;
        match message.value()?.elements.as_slice() {
            [PatternElement::TextElement { value }] => Some(value),
            _ => None,
        }
    }

    fn text(&'static self, lang: Language, key: &'static str) -> &'static str {
        self.label(lang, key)
            .or_else(|| self.label(Language::English, key))
            .unwrap_or(key)
    }

    fn format(&self, lang: Language, key: &str, args: &FluentArgs<'_>) -> Option<String> {
        let bundle = self.load(lang)?;
        let message = bundle.get_message(key)?;
        let mut errors = Vec::new();
        let value = bundle.format_pattern(message.value()?, Some(args), &mut errors);
        errors.is_empty().then(|| value.into_owned())
    }
}

impl Language {
    pub(crate) fn count(self, key: CountKey, count: usize) -> String {
        let mut args = FluentArgs::new();
        args.set("count", count);
        CATALOG
            .format(self, key.id(), &args)
            .or_else(|| CATALOG.format(Self::English, key.id(), &args))
            .unwrap_or_else(|| count.to_string())
    }
}

// Each command has a fresh dedicated thread. Never translate paths or tool output.
thread_local! {
    static LANGUAGE: Cell<Language> = const { Cell::new(Language::English) };
}

pub(crate) fn set_worker_language(language: Language) {
    LANGUAGE.set(language);
}

pub(crate) fn message(key: Key) -> &'static str {
    LANGUAGE.get().text(key)
}

pub(crate) fn with_path(key: PathKey, path: &Path) -> String {
    let mut args = FluentArgs::new();
    let key = key.id();
    args.set("path", path.to_string_lossy());
    CATALOG
        .format(LANGUAGE.get(), key, &args)
        .or_else(|| CATALOG.format(Language::English, key, &args))
        .unwrap_or_else(|| format!("{key}: {}", path.display()))
}

#[cfg(test)]
mod tests;
