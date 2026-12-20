use super::*;

#[test]
fn filter_is_case_insensitive_and_preserves_original_paths() {
    let output = "a/b.txt\nПапка/ФАЙЛ.txt\nÄnderung";
    assert_eq!(log::filtered(output, "файл").as_str(), "Папка/ФАЙЛ.txt");
    assert_eq!(log::filtered(output, "änder").as_str(), "Änderung");
    assert_eq!(log::filtered(output, "").as_str(), output);
    assert_eq!(log::filtered("ΟΣ\nStraße", "Σ").as_str(), "ΟΣ");
    assert_eq!(log::filtered("ΟΣ\nStraße", "STRASSE").as_str(), "Straße");
}

#[test]
fn page_fields_and_actions_are_localized_without_changing_their_identity() {
    for l in Language::ALL {
        for page in Page::ALL {
            assert!(!labels::heading(page, l).is_empty());
            assert!(!labels::hint(page, l).is_empty());
            for &field in page.fields() {
                assert_eq!(FIELDS[field as usize], field);
                assert!(!field.label_in(l).is_empty());
            }
            for &action in page.actions() {
                let name = action.label_in(l);
                assert!(!name.is_empty());
                if matches!(l, Language::English | Language::German) {
                    assert!(!name.contains(|c: char| ('А'..='я').contains(&c)));
                }
            }
        }
    }
}

#[test]
fn extracting_without_a_filter_is_explicit_in_every_language() {
    let mut state = State::new(Some("/image.dwarfs".into()));
    for language in Language::ALL {
        state.language = language;
        state.set_field(Field::Pattern, "*.txt".into());
        let filtered = labels::operation_label(&state, Action::Extract);
        state.set_field(Field::Pattern, String::new());
        assert_ne!(labels::operation_label(&state, Action::Extract), filtered);
    }
}
#[test]
fn changing_language_and_previewing_never_launches_an_operation() {
    let mut state = State::new(Some("/tmp/файл.dwarfs".into()));
    for l in Language::ALL {
        state.language = l;
        assert!(
            state
                .preview(Action::Pack)
                .unwrap()
                .contains("--no-history")
        );
        assert_eq!(state.field(Field::Image), "/tmp/файл.dwarfs");
        assert_eq!(state.page, Page::Inspect);
        assert!(!state.busy());
    }
}
