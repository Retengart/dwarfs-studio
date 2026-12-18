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
