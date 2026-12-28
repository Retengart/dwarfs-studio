use super::*;
use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern};
use std::collections::{BTreeMap, BTreeSet};

fn variables(pattern: &Pattern<&str>, vars: &mut BTreeSet<String>) {
    for element in &pattern.elements {
        match element {
            PatternElement::TextElement { .. } => {}
            PatternElement::Placeable {
                expression: Expression::Inline(InlineExpression::VariableReference { id }),
            } => {
                vars.insert(id.name.to_owned());
            }
            PatternElement::Placeable {
                expression:
                    Expression::Select {
                        selector: InlineExpression::VariableReference { id },
                        variants,
                    },
            } => {
                assert_eq!(id.name, "count");
                assert_eq!(variants.iter().filter(|v| v.default).count(), 1);
                vars.insert(id.name.to_owned());
                for variant in variants {
                    variables(&variant.value, vars);
                }
            }
            _ => panic!("unsupported Fluent pattern {element:?}"),
        }
    }
}

impl Catalog {
    fn validate(&self) {
        let schema = |lang: Language| {
            let code = lang.code();
            let resource = FluentResource::try_new(self.files[lang as usize].to_owned())
                .unwrap_or_else(|(_, errors)| panic!("invalid {code} catalog: {errors:?}"));
            let mut keys = BTreeMap::new();
            for entry in resource.entries() {
                let Entry::Message(m) = entry else {
                    assert!(!matches!(entry, Entry::Term(_)));
                    continue;
                };
                let id = m.id.name;
                assert!(
                    m.attributes.is_empty(),
                    "unsupported attributes for {code}/{id}"
                );
                let mut vars = BTreeSet::new();
                variables(m.value.as_ref().expect("missing message value"), &mut vars);
                if vars.is_empty() {
                    assert!(
                        self.label(lang, id).is_some_and(|s| !s.trim().is_empty()),
                        "invalid label {code}/{id}"
                    );
                } else {
                    let mut args = FluentArgs::new();
                    args.set("path", "/example");
                    args.set("count", 42);
                    let rendered = self
                        .format(lang, id, &args)
                        .expect("invalid Fluent arguments");
                    assert!(!rendered.is_empty());
                    if vars.contains("path") {
                        assert!(rendered.contains("/example"), "lost path in {code}/{id}");
                    }
                }
                assert!(
                    keys.insert(id.to_owned(), vars).is_none(),
                    "duplicate {code}/{id}"
                );
            }
            keys
        };
        let english = schema(Language::English);
        for lang in Language::ALL.into_iter().skip(1) {
            assert_eq!(schema(lang), english, "invalid {} catalog", lang.code());
        }
    }
}

#[test]
fn matching_lines_use_locale_plural_rules() {
    for (lang, n, suffix) in [
        (Language::Russian, 1, "строка"),
        (Language::Russian, 2, "строки"),
        (Language::Russian, 5, "строк"),
        (Language::Russian, 11, "строк"),
        (Language::Russian, 21, "строка"),
        (Language::Russian, 22, "строки"),
        (Language::German, 1, "Zeile"),
        (Language::German, 2, "Zeilen"),
        (Language::English, 1, "line"),
        (Language::English, 2, "lines"),
    ] {
        let text = lang.count(CountKey::MatchingLines, n);
        assert!(
            text.contains(&n.to_string()) && text.ends_with(suffix),
            "{text}"
        );
    }
}

#[test]
fn every_locale_keeps_counts_visible_without_fallback() {
    for lang in Language::ALL {
        let mut args = FluentArgs::new();
        for n in [0, 1, 2, 3, 5, 11, 21, 22, 100, 101, 102, 111] {
            args.set("count", n);
            let text = CATALOG
                .format(lang, CountKey::MatchingLines.id(), &args)
                .unwrap_or_else(|| panic!("missing count for {} ({n})", lang.code()));
            assert!(text.contains(&n.to_string()), "{}: {text}", lang.code());
        }
    }
}

#[test]
fn translated_help_preserves_user_input_syntax() {
    let mut names = BTreeSet::new();
    for lang in Language::ALL {
        assert!(names.insert(lang.text(Key::LanguageName).to_lowercase()));
        for (key, tokens) in [
            (
                Key::TreeQuery,
                "ext:png min:1MiB max:10MiB type:dir sort:size type:file sort:name",
            ),
            (Key::AdvFileHash, "none"),
            (Key::AdvResolutionError, "1s"),
            (Key::AdvPreloadError, "hotness"),
            (Key::HintAttributes, "user.*"),
            (Key::UserOnly, "user.*"),
            (Key::SandboxMissing, "/usr/bin/bwrap bubblewrap"),
            (Key::SandboxCheck, "bwrap dwarfsck"),
            (Key::ExtractVerify, "SHA-256"),
            (Key::ExtractCompared, "SHA-256"),
            (Key::UnsupportedSelection, "path_hex"),
        ] {
            let text = lang.text(key);
            for token in tokens.split_ascii_whitespace() {
                assert!(text.contains(token), "{} {key:?} lost {token}", lang.code());
            }
        }
        // The recursive example itself ends in "*.txt". Check the two examples separately.
        let hint = lang.text(Key::ExtractPatternHint);
        assert!(hint.contains("**/*.txt"), "{}", lang.code());
        assert!(
            hint.replace("**/*.txt", "").contains("*.txt"),
            "{}",
            lang.code()
        );
    }
}

#[test]
fn translations_preserve_keys_and_paths() {
    CATALOG.validate();
    for lang in Language::ALL {
        set_worker_language(lang);
        let path = Path::new("x { $name } 日本語");
        let text = with_path(PathKey::Saved, path);
        assert!(text.contains(path.to_str().unwrap()));
        assert!(!text.starts_with("saved:"));
    }
}

#[test]
fn broken_or_incomplete_translation_falls_back_to_english() {
    static EXAMPLE: Catalog<3> = Catalog::new(["hello = Hello", "hello = {", "different = Foo"]);
    assert_eq!(EXAMPLE.text(Language::German, "hello"), "Hello");
    assert_eq!(EXAMPLE.text(Language::Russian, "hello"), "Hello");
}

#[test]
#[should_panic(expected = "invalid de catalog")]
fn a_missing_path_is_rejected_even_when_the_keys_match() {
    let mut files = ["test = { $path }"; Language::ALL.len()];
    files[Language::German as usize] = "test = Datei";
    let catalog = Catalog::new(files);
    catalog.validate();
}
