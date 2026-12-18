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
