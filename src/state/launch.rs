use super::*;

pub enum Startup {
    Analyze,
    Profile,
    Compare,
    Verify,
    Summary,
}

impl State {
    pub fn from_args() -> (Self, Option<Startup>) {
        let args = std::env::args_os()
            .skip(1)
            .take(4)
            .map(|p| p.into_string().unwrap_or_default())
            .collect();
        Self::parse_launch(args)
    }

    pub fn apply_last_profile(&mut self, lib: &crate::library::Library) -> bool {
        let Some((level, options)) = lib
            .last_profile
            .as_ref()
            .and_then(|name| lib.profiles.get(name))
        else {
            return false;
        };
        if self.busy() || options.recompress {
            return false;
        }
        self.set_field(Field::Level, level.clone());
        self.edit_options(|o| *o = options.profile());
        true
    }

    fn parse_launch(args: Vec<String>) -> (Self, Option<Startup>) {
        let invalid = || {
            let mut s = Self::new(None);
            s.fail("dwarfs-studio [--create|--profile|--analyze|--extract|--extract-folder|--mount|--optimize|--verify|--summary|--] PATH | --compare IMAGE IMAGE".into());
            (s, None)
        };
        if args.iter().any(String::is_empty) {
            return invalid();
        }
        match args.as_slice() {
            [] => (Self::new(None), None),
            [path] if !path.starts_with("--") => (Self::new(Some(path.clone())), None),
            [flag, path] if flag == "--" => (Self::new(Some(path.clone())), None),
            [flag, first, second]
                if flag == "--compare"
                    && first != second
                    && first.starts_with('/')
                    && second.starts_with('/') =>
            {
                let mut s = Self::new(Some(first.clone()));
                s.open_image(second.clone());
                s.switch_image(0);
                (s, Some(Startup::Compare))
            }
            [flag, path] if path.starts_with('/') => {
                let mut s = Self::new(Some(path.clone()));
                let mut action = None;
                match flag.as_str() {
                    "--create" | "--profile" | "--analyze" | "--optimize" => {
                        s = Self::new(None);
                        s.options.recompress = flag == "--optimize";
                        s.set_field(Field::Source, path.clone());
                        s.apply_archive_suggestion();
                        if flag == "--analyze" {
                            action = Some(Startup::Analyze);
                        } else if flag == "--profile" {
                            action = Some(Startup::Profile);
                        }
                    }
                    "--extract" | "--extract-folder" => {
                        s.page = Page::Extract;
                        if flag == "--extract-folder" {
                            let dest = path
                                .strip_suffix(".dwarfs")
                                .map_or_else(|| format!("{path}.out"), str::to_owned);
                            s.set_field(Field::Destination, dest);
                        }
                    }
                    "--mount" => s.page = Page::Mount,
                    "--verify" => action = Some(Startup::Verify),
                    "--summary" => action = Some(Startup::Summary),
                    _ => return invalid(),
                }
                (s, action)
            }
            _ => invalid(),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn launch(args: &[&str]) -> (State, Option<Startup>) {
        State::parse_launch(args.iter().map(|s| s.to_string()).collect())
    }
    #[test]
    fn desktop_launch_only_prepares_writes() {
        let (s, action) = launch(&["--create", "/tmp/Мои файлы"]);
        assert_eq!(s.field(Field::Archive), "/tmp/Мои файлы.dwarfs");
        assert!(action.is_none() && !s.busy());
        let (s, action) = launch(&["--extract", "/tmp/one.dwarfs"]);
        assert_eq!(s.page, Page::Extract);
        assert!(action.is_none() && s.field(Field::Destination).is_empty());
        for args in [
            &["--compare", "/a"][..],
            &["--compare", "/a", "/a"],
            &["--mount", "--verify"],
            &["--verify", "/a", "/b"],
        ] {
            assert_eq!(launch(args).0.status, Status::Failed);
        }
    }
    #[test]
    fn compare_keeps_order_and_treats_options_as_data_after_separator() {
        let (s, action) = launch(&["--compare", "/a", "/b"]);
        assert_eq!(
            s.images().collect::<Vec<_>>(),
            vec![("/a", true), ("/b", false)]
        );
        assert!(matches!(action, Some(Startup::Compare)));
        assert_eq!(launch(&["--", "--mount"]).0.field(Field::Image), "--mount");
    }
}

#[test]
fn desktop_shortcuts_do_not_reuse_paths_or_start_jobs() {
    let mut lib = crate::library::Library::default();
    let options = crate::advanced::Options {
        header: "/tmp/other".into(),
        ..Default::default()
    };
    lib.profiles.insert("backup".into(), ("4".into(), options));
    lib.last_profile = Some("backup".into());
    let (mut s, action) = State::parse_launch(vec!["--profile".into(), "/tmp/photos".into()]);
    assert!(matches!(action, Some(Startup::Profile)));
    s.apply_last_profile(&lib);
    assert_eq!(s.field(Field::Level), "4");
    assert!(s.options().header.is_empty() && !s.busy());
    let (s, action) =
        State::parse_launch(vec!["--extract-folder".into(), "/tmp/a.b.dwarfs".into()]);
    assert!(action.is_none());
    assert_eq!(s.field(Field::Destination), "/tmp/a.b");
}
