use super::*;
use cosmic::Application;

fn app() -> App {
    let (mut app, _) = App::init(Core::default(), ());
    app.state = State::new(None);
    app
}

#[test]
fn filter_is_case_insensitive_and_preserves_original_paths() {
    let mut app = app();
    app.state.output = "a/b.txt\nПапка/ФАЙЛ.txt\nÄnderung".into();
    let _ = app.update(Msg::Filter("файл".into()));
    assert_eq!(app.filtered(), "Папка/ФАЙЛ.txt");
    let _ = app.update(Msg::Filter("änder".into()));
    assert_eq!(app.filtered(), "Änderung");
    assert_eq!(app.state.output.lines().count(), 3);
}

#[test]
fn dismissing_attribute_confirmation_never_launches_a_process() {
    let mut app = app();
    let _ = app.update(Msg::Confirm(Edit::Remove));
    let _ = app.update(Msg::Input(Field::Attribute, "user.other".into()));
    assert_eq!(app.state.field(Field::Attribute), "");
    let _ = app.on_escape();
    let _ = app.update(Msg::Apply);
    assert!(!app.state.busy());
    assert_eq!(app.state.status, Status::Ready);
}

#[test]
fn switching_language_keeps_form_data_and_page() {
    let mut app = app();
    app.state.page = Page::Extract;
    *app.state.field_mut(Field::Image) = "файл.dwarfs".into();
    for (i, l) in Language::ALL.into_iter().enumerate() {
        let _ = app.update(Msg::Language(i));
        assert_eq!(app.state.language, l);
        assert_eq!(app.state.page, Page::Extract);
        assert_eq!(app.state.field(Field::Image), "файл.dwarfs");
        for page in Page::ALL {
            assert!(!labels::heading(page, l).is_empty());
            assert!(!labels::hint(page, l).is_empty());
            if l != Language::Russian {
                for &f in page.fields() {
                    assert!(!f.label_in(l).contains(|c: char| ('А'..='я').contains(&c)));
                }
                for &a in page.actions() {
                    assert!(!a.label_in(l).contains(|c: char| ('А'..='я').contains(&c)));
                }
            }
        }
    }
}

#[test]
fn all_pages_construct_in_each_language_and_search_preserves_output() {
    let mut app = app();
    for i in 0..Language::ALL.len() {
        let _ = app.update(Msg::Language(i));
        for page in Page::ALL {
            app.state.page = page;
            app.state.output = "a\nb\nc".into();
            drop(app.view());
            let _ = app.on_search();
            assert!(app.expanded);
            let _ = app.update(Msg::Filter("b".into()));
            drop(app.view());
            let _ = app.on_escape();
            assert!(!app.expanded);
            assert_eq!(app.filtered(), "a\nb\nc");
        }
    }
}
