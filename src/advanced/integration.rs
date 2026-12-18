use crate::operations::{Operation, Tools};
use std::{fs, path::Path, sync::atomic::AtomicBool};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn inspect(tools: &Tools, image: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = tools.command("/usr/bin/dwarfsck")?;
    cmd.args(args).arg("--input").arg(image);
    Ok(crate::operations::checked(
        cmd,
        &AtomicBool::new(false),
        false,
        &mut |_| {},
    )?)
}

#[test]
fn command_paths_never_leak_even_when_rewriting_a_legacy_image() -> Result<()> {
    let mut tools = Tools::default();
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("private-source-path");
    let legacy = dir.path().join("legacy.dwarfs");
    fs::create_dir(&source)?;
    fs::write(source.join("keep.txt"), b"keep")?;
    fs::write(source.join("skip.txt"), b"skip")?;

    // Positive control: this fixture must actually contain the private command.
    let mut cmd = tools.command("/usr/bin/mkdwarfs")?;
    cmd.arg("--input")
        .arg(&source)
        .arg("--output")
        .arg(&legacy)
        .args(["-l", "1"]);
    crate::operations::checked(cmd, &AtomicBool::new(false), false, &mut |_| {})?;
    let detail = ["--detail", "2"];
    let history = inspect(&tools, &legacy, &detail)?;
    assert!(history.contains("args:") && history.contains("private-source-path"));

    tools.options.codec = "lz4".into();
    tools.options.filters = "+ keep.txt; - *".into();
    tools.options.workers = "2".into();
    for privacy in [true, false] {
        for recompress in [false, true] {
            tools.options.privacy = privacy;
            tools.options.verify_pack = true;
            tools.options.recompress = recompress;
            let image = dir
                .path()
                .join(format!("test-{privacy}-{recompress}.dwarfs"));
            let mut checking = false;
            Operation::Pack {
                source: if recompress {
                    legacy.clone()
                } else {
                    source.clone()
                },
                output: image.clone(),
                level: 1,
            }
            .run(&tools, &AtomicBool::new(false), &mut |update| {
                if update
                    .pack
                    .is_some_and(|metrics| metrics.verify && metrics.image_bytes.is_none())
                {
                    assert!(!image.exists());
                    checking = true;
                }
            })?;
            assert!(checking);
            let report = inspect(&tools, &image, &detail)?;
            assert!(!report.contains("args:"));
            assert!(!report.contains("private-source-path"));
            assert_eq!(report.contains("History:"), !privacy && !recompress);
            if privacy {
                assert!(!report.contains("created on:"));
            }
            let listing = inspect(&tools, &image, &["--list", "--quiet"])?;
            assert!(listing.contains("keep.txt"));
            // Filters apply only to new images. Recompression preserves the file set.
            assert_eq!(listing.contains("skip.txt"), recompress);
        }
    }
    Ok(())
}

#[test]
fn listed_files_survive_prefixed_image_and_compressed_export() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source");
    use std::os::unix::fs::MetadataExt;
    let header = dir.path().join("header");
    let list = dir.path().join("list");
    let image = dir.path().join("image");
    let mut tools = Tools::default();
    let stop = AtomicBool::new(false);
    fs::create_dir(&source)?;
    fs::write(source.join("keep a"), b"keep")?;
    fs::write(source.join("secret"), b"omit")?;
    fs::write(&header, b"test")?;
    tools.options.input_list = list.display().to_string();
    tools.options.header = header.display().to_string();
    tools.options.file_hash = "sha256".into();
    tools.options.categories = "binary".into();
    tools.options.order = "path".into();
    tools.options.resolution = "15s".into();
    let pack = || Operation::Pack {
        source: source.clone(),
        output: image.clone(),
        level: 1,
    };
    fs::write(&list, b"../header\n")?;
    assert!(pack().run(&tools, &stop, &mut |_| {}).is_err());
    assert!(!image.exists());
    // Preserve an EOF-terminated record when forwarding the list on stdin.
    fs::write(&list, b"keep a")?;
    pack().run(&tools, &stop, &mut |_| {})?;
    assert!(fs::read(&image)?.starts_with(b"test"));
    assert_eq!(image.metadata()?.mode() & 0o777, 0o600);
    tools.options.offset = "4".into();
    let audit = crate::operations::DetailSection::Privacy.load(&tools, &image, &stop)?;
    assert!(
        audit
            .output
            .contains(crate::locale::message(crate::locale::Key::AuditOffset))
    );
    let automatic =
        crate::operations::DetailSection::Privacy.load(&Tools::default(), &image, &stop)?;
    assert!(
        !automatic
            .output
            .contains(crate::locale::message(crate::locale::Key::AuditOffset))
    );
    tools.options.disk_writers = "2".into();
    let extract = |name: &str| Operation::Extract {
        image: image.clone(),
        output: dir.path().join(name),
        pattern: String::new(),
    };
    extract("files").run(&tools, &stop, &mut |_| {})?;
    assert_eq!(fs::read(dir.path().join("files/keep a"))?, b"keep");
    assert!(!dir.path().join("files/secret").exists());
    tools.options.archive = "pax".into();
    tools.options.archive_filter = "zstd".into();
    tools.options.archive_level = "3".into();
    extract("archive").run(&tools, &stop, &mut |_| {})?;
    assert_eq!(dir.path().join("archive").metadata()?.mode() & 0o777, 0o600);
    assert!(fs::read(dir.path().join("archive"))?.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]));
    tools.options.recompress = true;
    tools.options.remove_header = true;
    let bare = dir.path().join("bare");
    Operation::Pack {
        source: image,
        output: bare.clone(),
        level: 1,
    }
    .run(&tools, &stop, &mut |_| {})?;
    assert_eq!(bare.metadata()?.mode() & 0o777, 0o600);
    assert!(fs::read(bare)?.starts_with(b"DWARFS"));
    Ok(())
}

#[test]
fn rewrites_preserve_source_and_verify_cleanup_before_publication() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source");
    fs::create_dir_all(source.join("empty"))?;
    fs::write(source.join("payload"), b"content")?;
    let header = dir.path().join("header");
    fs::write(&header, b"private header")?;
    let original = dir.path().join("input.dwarfs");
    let mut tools = Tools::default();
    let stop = AtomicBool::new(false);
    let o = &mut tools.options;
    o.scanner_workers = "1".into();
    o.segmenter_workers = "1".into();
    o.niceness = "7".into();
    o.remove_empty = true;
    o.normalize_permissions = true;
    o.metadata_codec = "zstd".into();
    o.pack_metadata = "all".into();
    o.privacy = false;
    o.header = header.display().to_string();
    Operation::Pack {
        source,
        output: original.clone(),
        level: 1,
    }
    .run(&tools, &stop, &mut |_| {})?;
    let before = fs::read(&original)?;
    assert!(before.starts_with(b"private header"));
    let tree: serde_json::Value =
        serde_json::from_str(&inspect(&tools, &original, &["--json", "--detail=4"])?)?;
    let children = tree["root"]["inodes"].as_array().unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0]["name"], "payload");
    assert_eq!(children[0]["mode"].as_u64().unwrap() & 0o777, 0o444);
    tools.options.clean_metadata();
    let clean = dir.path().join("clean.dwarfs");
    let mut verified = false;
    Operation::Pack {
        source: original.clone(),
        output: clean.clone(),
        level: 1,
    }
    .run(&tools, &stop, &mut |u| {
        if u.pack.is_some_and(|m| m.verify && m.image_bytes.is_none()) {
            assert!(!clean.exists());
            verified = true;
        }
    })?;
    assert!(verified);
    assert!(!fs::read(&clean)?.starts_with(b"private header"));
    let details = inspect(&tools, &clean, &["--detail=2"])?;
    assert!(!details.contains("History:"));
    assert!(!details.contains("created on:"));
    assert_eq!(fs::read(&original)?, before);
    for mode in ["none", "block", "all"] {
        tools.options.recompress_mode = mode.into();
        tools.options.privacy = false;
        tools.options.change_block_size = mode == "all";
        tools.options.rebuild_metadata = mode == "all";
        tools.options.bits = "18".into();
        let output = dir.path().join(mode);
        Operation::Pack {
            source: clean.clone(),
            output: output.clone(),
            level: 1,
        }
        .run(&tools, &stop, &mut |_| {})?;
        let report = inspect(&tools, &output, &["--json", "--detail=4"])?;
        let json: serde_json::Value = serde_json::from_str(&report)?;
        assert_eq!(json["root"]["inodes"][0]["name"], "payload");
        if mode == "all" {
            assert_eq!(json["block_size"], 1 << 18);
        }
    }
    Ok(())
}

#[test]
fn hotness_uses_logical_paths_and_can_limit_block_recompression() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input");
    fs::create_dir(&source)?;
    fs::write(source.join("frequent"), b"hot".repeat(8192))?;
    fs::write(source.join("other"), b"cold".repeat(8192))?;
    let hot = dir.path().join("private-paths");
    fs::write(&hot, b"/frequent\n")?;
    let input = dir.path().join("source.dwarfs");
    let mut tools = Tools::default();
    let o = &mut tools.options;
    o.hotness_list = hot.display().to_string();
    o.categories = "binary".into();
    o.schema_codec = "zstd".into();
    o.window_size = "12".into();
    o.window_step = "3".into();
    o.lookback = "1".into();
    o.no_sparse = true;
    o.codec = "null".into();
    let stop = AtomicBool::new(false);
    Operation::Pack {
        source,
        output: input.clone(),
        level: 1,
    }
    .run(&tools, &stop, &mut |_| {})?;
    let baseline: serde_json::Value =
        serde_json::from_str(&inspect(&tools, &input, &["--json", "--detail=3"])?)?;
    let output = dir.path().join("rewritten.dwarfs");
    tools.options.recompress = true;
    tools.options.recompress_categories = "hotness".into();
    tools.options.codec = "zstd".into();
    tools.options.verify_pack = true;
    Operation::Pack {
        source: input,
        output: output.clone(),
        level: 1,
    }
    .run(&tools, &stop, &mut |_| {})?;
    let json: serde_json::Value =
        serde_json::from_str(&inspect(&tools, &output, &["--json", "--detail=3"])?)?;
    let categories = &json["categories"];
    // Segment deduplication can change category sizes before compression.
    let before = &baseline["categories"];
    assert_eq!(
        categories["hotness"]["uncompressed_size"],
        before["hotness"]["uncompressed_size"]
    );
    assert!(
        categories["hotness"]["compressed_size"].as_u64().unwrap()
            < before["hotness"]["compressed_size"].as_u64().unwrap()
    );
    assert!(categories["<default>"]["block_count"].as_u64().unwrap() > 0);
    assert_eq!(categories["<default>"], before["<default>"]);
    Ok(())
}
