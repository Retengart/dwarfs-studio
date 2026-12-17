//! Exercise the actual toolchain selected for this build.
use super::process::LIMIT;
use super::*;
#[test]
fn tools_round_trip_an_image_without_overwriting_data() -> Result<()> {
    let tools = Tools::default();
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let source = root.path().join("input files");
    let image = root.path().join("image file.dwarfs");
    let output = root.path().join("extracted files");
    let filename = "тест файла.txt";
    fs::create_dir(&source).map_err(|e| e.to_string())?;
    fs::write(source.join(filename), b"DwarFS round trip\n").map_err(|e| e.to_string())?;
    let stop = AtomicBool::new(false);
    Operation::Pack {
        source,
        output: image.clone(),
        level: 0,
    }
    .run(&tools, &stop, &mut |_| {})?;
    let listing = Operation::Inspect {
        image: image.clone(),
        mode: Inspect::List,
    }
    .run(&tools, &stop, &mut |_| {})?;
    assert!(listing.output.contains(filename));
    Operation::Inspect {
        image: image.clone(),
        mode: Inspect::Verify,
    }
    .run(&tools, &stop, &mut |_| {})?;
    let extract = || Operation::Extract {
        image: image.clone(),
        output: output.clone(),
        pattern: String::new(),
    };
    extract().run(&tools, &stop, &mut |_| {})?;
    let file = output.join(filename);
    assert_eq!(
        fs::read(&file).map_err(|e| e.to_string())?,
        b"DwarFS round trip\n"
    );
    fs::write(&file, b"existing data\n").map_err(|e| e.to_string())?;
    assert!(extract().run(&tools, &stop, &mut |_| {}).is_err());
    assert_eq!(
        fs::read(&file).map_err(|e| e.to_string())?,
        b"existing data\n"
    );
    Ok(())
}

fn report_fixture(root: &Path) -> std::result::Result<PathBuf, Box<dyn std::error::Error>> {
    let tools = Tools::default();
    let source = root.join("input");
    fs::create_dir(&source)?;
    for n in 0..400 {
        fs::write(
            source.join(format!(
                "document-with-a-name-long-enough-to-exceed-the-preview-budget-{n}.txt"
            )),
            format!("document {n}"),
        )?;
    }
    let image = root.join("test.dwarfs");
    let stop = AtomicBool::new(false);
    Operation::Pack {
        source,
        output: image.clone(),
        level: 0,
    }
    .run(&tools, &stop, &mut |_| {})?;
    Ok(image)
}

#[test]
fn report_is_complete_even_when_preview_is_bounded()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let tools = Tools::default();
    let root = tempfile::tempdir()?;
    let image = report_fixture(root.path())?;
    let stop = AtomicBool::new(false);
    let preview = Operation::Inspect {
        image: image.clone(),
        mode: Inspect::List,
    }
    .run(&tools, &stop, &mut |_| {})?;
    assert!(preview.output.contains("document-"));
    assert!(preview.partial);
    let listing = root.path().join("all-files.txt");
    export(&tools, &image, Export::Files, &listing, &stop)?;
    assert_eq!(fs::read_to_string(listing)?.lines().count(), 400);
    let path = root.path().join("checksums.txt");
    export(&tools, &image, Export::Sha256, &path, &stop)?;
    let text = fs::read_to_string(&path)?;
    assert!(text.len() > LIMIT);
    assert_eq!(text.lines().count(), 400);
    assert!(
        text.lines()
            .all(|line| line.split_whitespace().next().unwrap().len() == 64)
    );
    assert!(export(&tools, &image, Export::Json, &path, &stop).is_err());
    assert_eq!(fs::read_to_string(&path)?, text);
    fs::write(&image, b"broken")?;
    let bad = root.path().join("bad.json");
    assert!(export(&tools, &image, Export::Json, &bad, &stop).is_err());
    assert!(!bad.exists());
    Ok(())
}

#[test]
fn attribute_edits_reject_symlinks_and_non_user_namespaces()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let tools = Tools::default();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("test");
    fs::write(&file, b"x")?;
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&file, &link)?;
    let edit = |path: PathBuf, name: &str, value: Option<String>| {
        Operation::EditAttribute {
            path,
            name: name.into(),
            value,
        }
        .run(&tools, &AtomicBool::new(false), &mut |_| {})
    };
    assert!(edit(link, "user.comment", Some("x".into())).is_err());
    assert!(edit(file.clone(), "security.test", Some("x".into())).is_err());
    edit(file.clone(), "user.comment", Some("test".into()))?;
    let get = Operation::Attributes {
        path: file.clone(),
        name: Some("user.comment".into()),
    }
    .run(&tools, &AtomicBool::new(false), &mut |_| {})?;
    assert_eq!(get.output, "test");
    edit(file, "user.comment", None)?;
    Ok(())
}

#[test]
fn shared_source_parent_is_rejected_before_packing()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let tools = Tools::default();
    let root = tempfile::tempdir()?;
    let shared = root.path().join("shared");
    let source = shared.join("source");
    fs::create_dir_all(&source)?;
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777))?;
    fs::write(source.join("test"), "test")?;
    let output = root.path().join("result.dwarfs");
    let result = Operation::Pack {
        source,
        output: output.clone(),
        level: 0,
    }
    .run(&tools, &AtomicBool::new(false), &mut |_| {});
    assert!(
        result.is_err() && !output.exists(),
        "a replaceable source must never be published"
    );
    Ok(())
}

#[test]
fn export_does_not_publish_a_short_write() -> std::result::Result<(), Box<dyn std::error::Error>> {
    // Limit only the re-executed test process. Ignoring SIGXFSZ makes write(2)
    // return EFBIG so we can exercise the real publication path without filling a disk.
    const CASE: &str = "DWARFS_STUDIO_LIMITED_EXPORT_TEST";
    const FORMATS: [(Export, &str); 3] = [
        (Export::Files, "list"),
        (Export::Json, "metadata"),
        (Export::Sha256, "checksums"),
    ];
    if let Some(dir) = std::env::var_os(CASE) {
        let tools = Tools::default();
        // Limit the report, not the initial extraction of the bundled executable.
        tools.path(DWARFSCK)?;
        use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
        let original = getrlimit(Resource::Fsize);
        setrlimit(
            Resource::Fsize,
            Rlimit {
                current: Some(1024),
                ..original
            },
        )?;
        let dir = PathBuf::from(dir);
        for (kind, name) in FORMATS {
            let path = dir.join(name);
            let error = export(
                &tools,
                &dir.join("test.dwarfs"),
                kind,
                &path,
                &AtomicBool::new(false),
            )
            .unwrap_err();
            assert!(error.contains(message(Key::WriteReport)), "{error}");
            assert!(!path.exists());
        }
        // Restore the limit before LLVM and the test harness write their reports.
        setrlimit(Resource::Fsize, original)?;
        fs::File::create_new(dir.join("checked"))?;
        return Ok(());
    }

    let tools = Tools::default();
    let dir = tempfile::tempdir()?;
    let image = report_fixture(dir.path())?;
    for (kind, name) in FORMATS {
        let full = dir.path().join(format!("{name}.full"));
        export(&tools, &image, kind, &full, &AtomicBool::new(false))?;
        assert!(fs::metadata(full)?.len() > 1024);
    }
    let status = Command::new("/usr/bin/bash")
        .args([
            "-c",
            r#"set -e; trap '' XFSZ; exec "$@" "#,
            "limited-report",
        ])
        .arg(std::env::current_exe()?)
        .args([
            "--exact",
            "operations::integration::export_does_not_publish_a_short_write",
        ])
        .env(CASE, dir.path())
        .status()?;
    assert!(status.success());
    assert!(
        dir.path().join("checked").exists(),
        "child test did not run"
    );
    for entry in fs::read_dir(dir.path())? {
        assert!(
            !entry?
                .file_name()
                .to_string_lossy()
                .starts_with(".dwarfs-gui-")
        );
    }
    Ok(())
}

#[cfg(feature = "bundled")]
#[test]
fn the_embedded_tool_is_private_reused_and_removed_after_the_last_worker() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tools = Tools::default();
    let worker = tools.clone();
    let path = tools.path(MKDWARFS)?;
    assert_ne!(path, Path::new(MKDWARFS));
    assert_eq!(path, worker.path(DWARFSCK)?);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o500
    );
    assert_eq!(
        fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    drop(tools);
    assert!(path.exists());
    drop(worker);
    assert!(!path.exists());
    Ok(())
}

#[test]
fn listed_attributes_retain_separate_names_without_pxattr() -> Result<()> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join("notes");
    fs::write(&path, b"text").map_err(|e| e.to_string())?;
    let tools = Tools::default();
    let stop = AtomicBool::new(false);
    for name in ["user.first", "user.second"] {
        Operation::EditAttribute {
            path: path.clone(),
            name: name.into(),
            value: Some("value".into()),
        }
        .run(&tools, &stop, &mut |_| {})?;
    }
    let report = Operation::Attributes { path, name: None }.run(&tools, &stop, &mut |_| {})?;
    for name in ["user.first", "user.second"] {
        assert!(report.output.lines().any(|line| line == name));
    }
    Ok(())
}
