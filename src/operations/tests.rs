use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn exit_status_alone_never_diagnoses_damage_or_a_broken_sandbox() {
    let signature = "dwarfs::runtime_error: [parser.cpp:20] magic not found";
    let integrity = "E 12:34:56.123456 dwarfs::runtime_error: [fs.cpp:8] integrity check error in section: BLOCK";
    for (label, manual, log, expected) in [
        (Key::RunningInspect, false, signature, Key::ImageNotFound),
        (
            Key::RunningInspect,
            true,
            signature,
            Key::ImageOffsetMismatch,
        ),
        (
            Key::RunningVerify,
            false,
            integrity,
            Key::ImageIntegrityError,
        ),
        (
            Key::RunningVerify,
            false,
            "bwrap: creating namespace failed",
            Key::SandboxStartError,
        ),
        (Key::RunningVerify, false, "", Key::ImageVerifyError),
        (
            Key::RunningExtract,
            false,
            "cannot create /output/truncated section data:1",
            Key::ImageExtractError,
        ),
    ] {
        let err = format!("bwrap (exit status: 1)\n{log}");
        assert!(
            matches!(read_error(label, manual, &err),
            Some(ReportView::ReadError { title, .. }) if title == expected),
            "{log}"
        );
        assert_eq!(read_error(Key::RunningPack, manual, &err), None);
    }
    for error in [
        "permission denied",
        "bwrap (exit status: 0)\nmagic not found",
    ] {
        assert_eq!(read_error(Key::RunningVerify, false, error), None);
    }
}

#[test]
fn publishes_tool_progress_before_the_subprocess_can_finish() -> Result<()> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let acknowledge = root.path().join("received-progress");
    let mut cmd = tool("/usr/bin/sh");
    cmd.args([
            "-c",
            "printf '%s\\r' '25%'; i=0; while [ ! -f \"$1\" ] && [ \"$i\" -lt 100 ]; do i=$((i + 1)); sleep 0.02; done; [ -f \"$1\" ] || exit 1; printf '%s\\n' '100%'",
            "progress-test",
        ]).arg(&acknowledge);
    let result = checked(cmd, &AtomicBool::new(false), true, &mut |update| {
        if update.percent == Some(25) {
            fs::write(&acknowledge, []).expect("acknowledge the live update");
        }
    })?;
    assert!(result.contains("100%"));
    Ok(())
}

#[test]
fn publication_preserves_a_directory_created_after_validation() -> Result<()> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = destination(&root.path().join("output"))?;
    let stage = staging(&output)?;
    let staged = stage.path().join("data");
    fs::create_dir(&staged).map_err(|e| e.to_string())?;
    fs::create_dir(&output).map_err(|e| e.to_string())?;
    assert!(publish(&staged, &output, &AtomicBool::new(false)).is_err());
    assert!(staged.is_dir() && output.is_dir());
    Ok(())
}

#[test]
fn publication_rejects_an_ancestor_other_users_can_modify() -> Result<()> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let shared = root.path().join("untrusted");
    fs::create_dir(&shared).map_err(|e| e.to_string())?;
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).map_err(|e| e.to_string())?;
    assert!(destination(&shared.join("output")).is_err());
    Ok(())
}

#[test]
fn attribute_name_validation_matches_the_write_policy() {
    assert!(valid_attribute_name("user.comment"));
    for invalid in [
        "user.",
        "security.selinux",
        "user.bad\nname",
        "user.bad\0name",
        &format!("user.{}", "x".repeat(251)),
    ] {
        assert!(!valid_attribute_name(invalid));
    }
}

#[test]
fn cancellation_before_publication_never_exposes_partial_output() -> Result<()> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = root.path().join("archive.dwarfs");
    {
        let stage = staging(&output)?;
        let file = stage.path().join("incomplete");
        fs::write(&file, b"partial").map_err(|e| e.to_string())?;
        assert!(publish(&file, &output, &AtomicBool::new(true)).is_err());
    }
    assert!(
        fs::read_dir(root.path())
            .map_err(|e| e.to_string())?
            .next()
            .is_none()
    );
    Ok(())
}

#[test]
fn report_write_error_is_not_hidden_by_successful_child_exit() {
    let mut cmd = tool("/usr/bin/printf");
    cmd.arg("valid report");
    let mut full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let err = write_report(cmd, &AtomicBool::new(false), &mut full).unwrap_err();
    assert!(err.contains(message(Key::WriteReport)), "{err}");
}

#[test]
fn preview_stops_at_the_limit_without_waiting_for_more_output() {
    let mut cmd = tool("/usr/bin/yes");
    cmd.arg("item");
    let report = list_preview(cmd, &AtomicBool::new(false)).unwrap();
    assert!(report.partial);
    assert!(report.output.ends_with(message(Key::TruncatedHead)));
    assert!(report.output.len() <= process::LIMIT + message(Key::TruncatedHead).len() + 2);
}

#[test]
fn stderr_is_drained_but_never_mixed_into_an_export() {
    let mut cmd = tool("/usr/bin/sh");
    cmd.args(["-c", "/usr/bin/head -c 262144 /dev/zero >&2; printf report"]);
    let mut output = Vec::new();
    write_report(cmd, &AtomicBool::new(false), &mut output).unwrap();
    assert_eq!(output, b"report");
}

#[test]
fn cancelled_export_does_not_wait_for_a_silent_process() {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let mut cmd = tool("/usr/bin/sleep");
        cmd.arg("10");
        scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let start = std::time::Instant::now();
        let err = write_report(cmd, &stop, &mut Vec::new()).unwrap_err();
        assert_eq!(err, message(Key::Cancelled));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    });
}

#[test]
fn newly_materialized_tool_can_start_after_a_transient_writer_closes() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let executable = root.path().join("helper");
    fs::copy("/usr/bin/true", &executable)?;
    let writer = fs::OpenOptions::new().write(true).open(&executable)?;
    let mut cmd = tool(&executable);
    assert_eq!(
        cmd.spawn().unwrap_err().kind(),
        std::io::ErrorKind::ExecutableFileBusy
    );
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(8));
        drop(writer);
    });
    let result = checked(cmd, &AtomicBool::new(false), false, &mut |_| {});
    release.join().unwrap();
    assert!(result.is_ok(), "{result:?}");
    Ok(())
}

#[test]
fn ascii_frames_are_not_diagnostics_even_when_fragmented() {
    let capture = concat!(
        "\r\x1b[A\x1b[2K\x1b[A\x1b[2K--------\nwriting: name with 99%\x1b[K\n",
        "2 dirs, 0/0 soft/hard links, 3/5 files, 0 other\x1b[K\n",
        "original size: 12 MiB, hashed: 0 B (0 files, 0 B/s)\x1b[K\n",
        "scanned: 8 MiB (2 files, 201 MiB/s)\x1b[K\n",
        "saved by deduplication: 4 MiB (1 files), saved by segmenting: 2.5 MiB\x1b[K\n",
        "filesystem: 10 MiB in 8 blocks (8 chunks, 2 inodes)\x1b[K\n",
        "compressed filesystem: 4 blocks/3 MiB written, using 50 MiB of RAM\x1b[K\n",
        "====  = 64% -\n[compressing] compressed 850 B to 355 B (ratio 41.76%)   17 MiB/s\x1b[K\n",
        "\r\x1b[A\x1b[AI diagnostic\x1b[K\n",
    );
    let mut progress = pack_progress::PackProgress::default();
    let mut log = Vec::new();
    for piece in capture.as_bytes().chunks(3) {
        progress.consume(piece, &mut log);
    }
    assert_eq!(log, b"I diagnostic\n");
    assert_eq!(progress.percent, Some(64));
    let m = progress.metrics;
    assert_eq!(
        (m.files, m.blocks, m.total_blocks),
        (Some(3), Some(4), Some(8))
    );
    assert_eq!(m.written, "3 MiB");
    assert_eq!(m.original, "12 MiB");
    assert_eq!(m.scanned, "8 MiB");
    assert_eq!(m.duplicate_files, Some(1));
    assert_eq!(m.dedup_saved, "4 MiB");
    assert_eq!(m.segment_saved, "2.5 MiB");
    assert_eq!(m.ram, "50 MiB");
    assert_eq!(m.speed, "17 MiB/s");
}

#[test]
fn fast_recompression_delivers_final_metrics_and_actual_file_size() -> Result<()> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let sample = dir.path().join("stage");
    let dest = dir.path().join("published");
    fs::write(&sample, b"123").map_err(|e| e.to_string())?;
    let mut cmd = tool("/usr/bin/printf");
    cmd.args([
        "%s",
        concat!(
            "\r--------\nfilesystem: 16 MiB in 4 blocks (0 chunks, 0 inodes)\n",
            "compressed filesystem: 4/4 blocks/3 MiB written, using 48 MiB of RAM\n",
            "=========100% |\n"
        ),
    ]);
    let mut last = None;
    let log = process::checked_pack(
        cmd,
        &AtomicBool::new(false),
        &sample,
        &dest,
        &Tools::default(),
        &mut |u| {
            if u.pack.as_ref().and_then(|m| m.image_bytes).is_some() {
                assert!(dest.is_file());
            }
            last = Some(u)
        },
    )?;
    assert!(log.is_empty());
    let last = last.unwrap();
    assert_eq!(last.percent, Some(100));
    let metrics = last.pack.unwrap();
    assert_eq!((metrics.blocks, metrics.total_blocks), (Some(4), Some(4)));
    assert_eq!(metrics.original, "16 MiB");
    assert_eq!(metrics.duplicate_files, None);
    assert!(metrics.segment_saved.is_empty());
    assert_eq!(metrics.image_bytes, Some(3));
    Ok(())
}

#[test]
fn failed_publication_does_not_report_published_size() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let image = dir.path().join("staged");
    let dest = dir.path().join("existing");
    fs::write(&image, b"new")?;
    fs::write(&dest, b"old")?;
    let result = process::checked_pack(
        tool("/usr/bin/true"),
        &AtomicBool::new(false),
        &image,
        &dest,
        &Tools::default(),
        &mut |update| {
            assert!(update.pack.unwrap().image_bytes.is_none());
        },
    );
    assert!(result.is_err());
    assert_eq!(fs::read(dest)?, b"old");
    Ok(())
}

#[test]
fn unknown_block_counts_are_distinct_from_zero() {
    let mut progress = pack_progress::PackProgress::default();
    assert_eq!(
        (progress.metrics.blocks, progress.metrics.total_blocks),
        (None, None)
    );
    progress.consume(b"--------\nfilesystem: 0 B in 0 blocks (0 chunks)\ncompressed filesystem: 0 blocks/0 B written, using 1 MiB of RAM\n",&mut Vec::new());
    assert_eq!(
        (progress.metrics.blocks, progress.metrics.total_blocks),
        (Some(0), Some(0))
    );
}

#[test]
fn preview_shows_user_paths_not_private_sandbox_paths() -> Result<()> {
    let mut tools = Tools::default();
    let image = PathBuf::from("chosen image.dwarfs");
    let inspect = Operation::Inspect {
        image: image.clone(),
        mode: Inspect::Verify,
    }
    .preview(&tools)?;
    assert!(inspect.contains("chosen image.dwarfs"));
    for format in ["", "pax"] {
        tools.options.archive = format.into();
        let extract = Operation::Extract {
            image: image.clone(),
            output: "chosen output".into(),
            pattern: String::new(),
        }
        .preview(&tools)?;
        assert!(extract.contains("chosen image.dwarfs") && extract.contains("chosen output"));
        assert!(!extract.contains("/input.dwarfs") && !extract.contains("/output"));
    }
    Ok(())
}

#[test]
fn list_validation_cancels_before_resolving_entries_and_rejects_filters() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let list = dir.path().join("input-list");
    fs::write(&list, b"../invalid\n")?;
    let mut tools = Tools::default();
    tools.options.input_list = list.display().to_string();
    let mut cmd = Command::new("mkdwarfs");
    assert_eq!(
        pack::input_files(
            &tools.options,
            &mut cmd,
            Some((dir.path(), dir.path(), &AtomicBool::new(true)))
        )
        .unwrap_err(),
        message(Key::Cancelled)
    );
    tools.options.filters = "- skip".into();
    assert_eq!(
        tools.options.pack(&mut cmd).unwrap_err(),
        message(Key::AdvListFilter)
    );
    tools.options.recompress = true;
    assert!(tools.options.pack(&mut cmd).is_ok());
    Ok(())
}

#[test]
fn corrupt_staging_image_is_never_published_when_verification_is_enabled() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let image = dir.path().join("staged");
    let dest = dir.path().join("output");
    fs::write(&image, b"not a DwarFS image")?;
    let mut tools = Tools::default();
    tools.options.verify_pack = true;
    let result = process::checked_pack(
        tool("/usr/bin/true"),
        &AtomicBool::new(false),
        &image,
        &dest,
        &tools,
        &mut |_| {},
    );
    assert!(result.unwrap_err().contains(message(Key::PackCheckFailed)));
    assert!(!dest.exists());
    Ok(())
}

#[test]
fn summary_uses_pack_time_and_never_guesses_an_unknown_size() {
    let mut metrics = PackMetrics {
        image_bytes: Some(524288),
        original: "2 MiB".into(),
        pack_time: std::time::Duration::from_secs(2),
        ..Default::default()
    };
    assert_eq!(metrics.estimates(), Some((75., 4., 1048576)));
    // Tiny source files can be smaller than the image header alone.
    metrics.original = "5 B".into();
    metrics.image_bytes = Some(1195);
    let (saved, ratio, _) = metrics.estimates().unwrap();
    assert!(saved < 0. && ratio > 0. && ratio < 0.005);
    for source in ["0 B", "unknown", "NaN MiB", "1 GB"] {
        metrics.original = source.into();
        assert_eq!(metrics.estimates(), None);
    }
}

#[test]
fn packing_report_hashes_only_the_original_publication_and_omits_paths()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let image = dir.path().join("private-image.dwarfs");
    let staged = dir.path().join("staging");
    fs::write(&staged, b"123")?;
    let mut metrics = None;
    let stop = AtomicBool::new(false);
    process::checked_pack(
        tool("/usr/bin/true"),
        &stop,
        &staged,
        &image,
        &Tools::default(),
        &mut |update| metrics = update.pack,
    )?;
    let metrics = metrics.unwrap();
    let report = dir.path().join("report.json");
    let export = |stop| metrics.export_report(&report, std::time::Duration::from_secs(3), stop);
    let cancelled = AtomicBool::new(true);
    assert!(export(&cancelled).is_err());
    assert!(!report.exists());
    export(&stop)?;
    assert!(export(&stop).is_err());
    let json = fs::read_to_string(&report)?;
    assert!(!json.contains("private-image"));
    assert!(!json.contains(dir.path().to_string_lossy().as_ref()));
    let data: serde_json::Value = serde_json::from_str(&json)?;
    assert_eq!(
        data["image_sha256"],
        "a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3"
    );
    assert_eq!(data["image_bytes"], 3);
    assert!(data["integrity_check_passed"].is_null());
    assert_eq!(report.metadata()?.permissions().mode() & 0o777, 0o600);
    fs::remove_file(&report)?;
    // A same-size edit with restored mtime must not inherit the original integrity result.
    let modified = image.metadata()?.modified()?;
    std::thread::sleep(std::time::Duration::from_millis(10));
    fs::write(&image, b"456")?;
    fs::File::open(&image)?.set_modified(modified)?;
    assert!(export(&stop).is_err());
    assert!(!report.exists());
    fs::rename(&image, &staged)?;
    std::os::unix::fs::symlink(&staged, &image)?;
    assert!(export(&stop).is_err());
    assert!(!report.exists());
    fs::remove_file(&image)?;
    fs::write(&image, b"456")?;
    assert!(export(&stop).is_err());
    assert!(!report.exists());
    Ok(())
}

#[test]
fn closing_the_diagnostic_pipe_does_not_turn_a_failed_trial_into_success() {
    let mut cmd = tool("/usr/bin/sh");
    cmd.args([
        "-c",
        "printf 'trial failed'; exec 1>&- 2>&-; sleep 0.02; exit 1",
    ]);
    let error = checked(cmd, &AtomicBool::new(false), false, &mut |_| {}).unwrap_err();
    assert!(error.contains("trial failed"));
}
