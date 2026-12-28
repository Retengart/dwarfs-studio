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
    let details = Operation::Inspect {
        image: image.clone(),
        mode: Inspect::Summary,
    }
    .run(&tools, &stop, &mut |_| {})?;
    assert_eq!(
        details.details,
        Some(ReportView::Image(DetailSection::Overview))
    );
    assert!(details.output.contains("18 B"));
    assert!(!details.output.contains("mkdwarfs"));
    for (section, expected) in [
        (DetailSection::Compression, "100.00%"),
        (DetailSection::Metadata, "total metadata"),
        (DetailSection::Sections, "offset="),
        (DetailSection::History, message(Key::DetailNoHistory)),
        (DetailSection::Json, "compressed_metadata_size"),
    ] {
        let report = section.load(&tools, &image, &stop)?;
        assert!(
            report.output.contains(expected),
            "{section:?}: {}",
            report.output
        );
    }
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

#[test]
fn restoring_without_the_source_preserves_links_mode_and_modification_time()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::time::{Duration, UNIX_EPOCH};

    let tools = Tools::default();
    let stop = AtomicBool::new(false);
    let root = tempfile::tempdir()?;
    let source = root.path().join("source");
    let image = root.path().join("backup.dwarfs");
    let output = root.path().join("restored");
    fs::create_dir(&source)?;
    // A full restore must recover the directory layout even where no file
    // would cause the extractor to recreate the parent directories.
    fs::create_dir_all(source.join("nested/empty"))?;
    let file = source.join("program");
    fs::write(&file, b"binary\0payload")?;
    fs::hard_link(&file, source.join("alias"))?;
    symlink("program", source.join("shortcut"))?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o750))?;
    let modified = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::File::open(&file)?.set_modified(modified)?;

    Operation::Pack {
        source: source.clone(),
        output: image.clone(),
        level: 0,
    }
    .run(&tools, &stop, &mut |_| {})?;
    fs::remove_dir_all(source)?;
    Operation::Extract {
        image,
        output: output.clone(),
        pattern: String::new(),
    }
    .run(&tools, &stop, &mut |_| {})?;

    let restored = output.join("program");
    assert!(output.join("nested/empty").is_dir());
    let metadata = fs::symlink_metadata(&restored)?;
    let alias = fs::symlink_metadata(output.join("alias"))?;
    assert!(metadata.is_file() && alias.is_file());
    assert_eq!(fs::read(restored)?, b"binary\0payload");
    assert_eq!(metadata.mode() & 0o777, 0o750);
    assert_eq!(metadata.modified()?, modified);
    assert_eq!((metadata.dev(), metadata.ino()), (alias.dev(), alias.ino()));
    assert_eq!(
        fs::read_link(output.join("shortcut"))?,
        Path::new("program")
    );
    Ok(())
}

#[test]
fn cancelled_pack_and_failed_restore_leave_clean_destinations_for_retry()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use std::sync::atomic::Ordering;

    let mut tools = Tools::default();
    tools.options.verify_pack = true;
    let stop = AtomicBool::new(false);
    let source = tempfile::tempdir()?;
    let images = tempfile::tempdir()?;
    let image = images.path().join("backup.dwarfs");
    let payload = vec![b'x'; 2 * 1024 * 1024];
    fs::write(source.path().join("payload"), &payload)?;
    let pack = Operation::Pack {
        source: source.path().to_owned(),
        output: image.clone(),
        level: 0,
    };
    // Cancel after mkdwarfs produced a staged image but before verification and publication.
    let error = pack
        .clone()
        .run(&tools, &stop, &mut |update| {
            if update.pack.is_some_and(|metrics| metrics.verify) {
                stop.store(true, Ordering::Relaxed);
            }
        })
        .unwrap_err();
    assert_eq!(error, message(Key::Cancelled));
    assert!(images.path().read_dir()?.next().is_none());
    assert!(fs::read(source.path().join("payload"))? == payload);
    stop.store(false, Ordering::Relaxed);
    pack.run(&tools, &stop, &mut |_| {})?;
    source.close()?;

    let scratch = std::env::var_os("DWARFS_RECOVERY_TMPFS").map(PathBuf::from);
    let destination = match &scratch {
        Some(dir) => tempfile::tempdir_in(dir)?,
        None => tempfile::tempdir()?,
    };
    let output = destination.path().join("restored");
    let extract = Operation::Extract {
        image: image.clone(),
        output: output.clone(),
        pattern: String::new(),
    };
    if let Some(dir) = &scratch {
        // Prove the filesystem actually hit ENOSPC, then leave room for a partial write.
        let original = fs::read(&image)?;
        assert_eq!(crate::advanced::space(dir).unwrap(), 8 * 1024 * 1024);
        let mut file = tempfile::tempfile_in(dir)?;
        let mut bytes = std::io::Read::take(std::io::repeat(1), 9 * 1024 * 1024);
        let error = std::io::copy(&mut bytes, &mut file).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
        file.set_len(7 * 1024 * 1024)?;
        assert!(
            crate::advanced::space(dir).is_ok_and(|free| free > 0 && free < payload.len() as u64)
        );
        extract.clone().run(&tools, &stop, &mut |_| {}).unwrap_err();
        assert!(destination.path().read_dir()?.next().is_none());
        assert!(fs::read(&image)? == original);
        drop(file);
    }
    extract.run(&tools, &stop, &mut |_| {})?;
    assert!(fs::read(output.join("payload"))? == payload);
    if let Some(dir) = scratch {
        fs::File::create_new(dir.join("recovered"))?;
    }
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
    let raw = Operation::Inspect {
        image: image.clone(),
        mode: Inspect::Raw,
    }
    .run(&tools, &stop, &mut |_| {})?;
    assert!(raw.partial);
    let metadata = root.path().join("raw.json");
    export(&tools, &image, Export::Raw, &metadata, &stop)?;
    assert!(metadata.metadata()?.len() > LIMIT as u64);
    serde_json::from_slice::<serde_json::Value>(&fs::read(metadata)?)?;
    let json = root.path().join("details.json");
    export(&tools, &image, Export::Json, &json, &stop)?;
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(json)?)?;
    let shown = DetailSection::Json.load(&tools, &image, &stop)?;
    assert_eq!(
        saved,
        serde_json::from_str::<serde_json::Value>(&shown.output)?
    );
    assert!(saved["sections"].is_array());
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
    // Privacy removes the command history, so even a complete JSON summary can be below 1 KiB.
    const LIMIT_BYTES: u64 = 256;
    const FORMATS: [(Export, &str); 4] = [
        (Export::Files, "list"),
        (Export::Json, "metadata"),
        (Export::Raw, "raw"),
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
                current: Some(LIMIT_BYTES),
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
        assert!(fs::metadata(full)?.len() > LIMIT_BYTES);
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

#[test]
fn pattern_help_matches_the_engine_and_tree_selection_takes_precedence()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input");
    fs::create_dir_all(source.join("folder/deep"))?;
    fs::write(source.join("root.txt"), [])?;
    fs::write(source.join("folder/deep/nested.txt"), "nested")?;
    fs::write(source.join("folder/other.png"), "selected")?;
    let image = dir.path().join("test.dwarfs");
    let stop = AtomicBool::new(false);
    let mut tools = Tools::default();
    Operation::Pack {
        source,
        output: image.clone(),
        level: 0,
    }
    .run(&tools, &stop, &mut |_| {})?;
    for (name, pattern, selected, root, nested) in [
        ("root", "*.txt", false, true, false),
        ("recursive", "**/*.txt", false, true, true),
        ("selection", "**/*.txt", true, false, false),
    ] {
        let output = dir.path().join(name);
        if selected {
            tools.patterns = vec![":folder/other.png".into()];
        }
        Operation::Extract {
            image: image.clone(),
            output: output.clone(),
            pattern: pattern.into(),
        }
        .run(&tools, &stop, &mut |_| {})?;
        assert_eq!(output.join("root.txt").is_file(), root);
        assert_eq!(output.join("folder/deep/nested.txt").is_file(), nested);
        assert_eq!(output.join("folder/other.png").is_file(), selected);
    }
    Ok(())
}
#[test]
fn unmatched_patterns_never_publish_empty_archives_or_directories()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let image = report_fixture(dir.path())?;
    let mut tools = Tools::default();
    let stop = AtomicBool::new(false);
    for format in ["", "pax", "gnutar", "zip", "7zip"] {
        tools.options.archive = format.into();
        let output = dir.path().join(format!("unmatched-{format}"));
        let report = Operation::Extract {
            image: image.clone(),
            output: output.clone(),
            pattern: "*.missing".into(),
        }
        .run(&tools, &stop, &mut |_| {})?;
        assert!(
            matches!(report.publication, Some(Publication::NoMatches)),
            "{}",
            report.output
        );
        let expected = if format.is_empty() {
            Key::ExtractNoMatches
        } else {
            Key::ExtractNoArchiveMatches
        };
        assert_eq!(report.output, message(expected));
        assert!(!output.try_exists()?);
    }
    tools.options.archive.clear();
    tools.options.directories_only = true;
    let output = dir.path().join("folders");
    let report = Operation::Extract {
        image,
        output: output.clone(),
        pattern: String::new(),
    }
    .run(&tools, &stop, &mut |_| {})?;
    assert!(matches!(report.publication, Some(Publication::NoMatches)));
    assert_eq!(report.output, message(Key::ExtractNoFolders));
    assert!(!output.try_exists()?);
    Ok(())
}

#[test]
fn raw_export_and_archive_formats_produce_real_files()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let image = report_fixture(dir.path())?;
    let mut tools = Tools::default();
    let stop = AtomicBool::new(false);
    assert!(original_size(&tools, &image, &stop)? > 0);
    let raw = dir.path().join("raw.json");
    export(&tools, &image, Export::Raw, &raw, &stop)?;
    let value: serde_json::Value = serde_json::from_slice(&fs::read(raw)?)?;
    assert!(
        value.get("inodes").is_some(),
        "raw export must include inodes"
    );
    for format in ["pax", "gnutar", "zip", "7zip"] {
        tools.options.archive = format.to_owned();
        let output = dir.path().join(format);
        Operation::Extract {
            image: image.clone(),
            output: output.clone(),
            pattern: String::new(),
        }
        .run(&tools, &stop, &mut |_| {})?;
        assert!(output.is_file() && output.metadata()?.len() > 0);
        let bytes = fs::read(output)?;
        match format {
            "zip" => assert!(bytes.starts_with(b"PK")),
            "7zip" => assert!(bytes.starts_with(b"7z")),
            _ => assert_eq!(&bytes[257..262], b"ustar"),
        }
    }
    Ok(())
}

#[test]
fn preview_reads_the_logical_bytes_of_a_sparse_image_file()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input");
    fs::create_dir(&source)?;
    let file = source.join("sample.png");
    let pixels = image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]));
    pixels.save(&file)?;
    let size = 100_001;
    fs::OpenOptions::new()
        .write(true)
        .open(&file)?
        .set_len(size)?;
    let image = dir.path().join("img");
    let tools = Tools::default();
    let stop = AtomicBool::new(false);
    Operation::Pack {
        source,
        output: image.clone(),
        level: 0,
    }
    .run(&tools, &stop, &mut |_| {})?;
    let preview = read_file(&tools, &image, "sample.png", ":sample.png", size, &stop)?;
    assert!(matches!(preview,FilePreview::Image(decoded) if decoded==pixels));
    Ok(())
}
