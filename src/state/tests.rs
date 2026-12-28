use super::*;
use crate::operations::Update;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn wait(state: &mut State) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.busy() {
        assert!(Instant::now() < deadline, "worker did not finish");
        state.poll();
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn cancel_does_not_replace_the_original_job_or_leave_stale_progress() {
    let mut state = State::new(None);
    let (release, gate) = mpsc::channel();
    state.start(Key::RunningPack, true, move |stop, update| {
        update(Update {
            pack: None,
            percent: Some(50),
            output: "partial".into(),
        });
        gate.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(stop.load(Ordering::Relaxed));
        Err(locale::message(Key::Cancelled).into())
    });
    state.check_space();
    state.run(Action::Unmount);
    assert_eq!(state.status, Status::Running(Key::RunningPack));
    state.cancel();
    assert_eq!(state.status, Status::Cancelling);
    release.send(()).unwrap();
    wait(&mut state);
    assert_eq!(state.status, Status::Cancelled);
    assert_eq!(state.percent, None);
    assert_eq!(state.output, state.language.text(Key::Cancelled));
}

#[test]
fn only_successful_publication_replaces_the_selected_image() {
    let mut state = State::new(Some("original.dwarfs".into()));
    assert_eq!(state.page, Page::Inspect);
    state.set_field(Field::Source, "input".into());
    state.set_field(Field::Archive, "output.dwarfs".into());
    *state.field_mut(Field::Level) = "10".into();
    state.run(Action::Pack);
    assert_eq!(state.status, Status::Failed);
    assert!(!state.busy());
    assert_eq!(state.field(Field::Image), "original.dwarfs");
    state.start(Key::RunningPack, true, |_, _| {
        Ok(Report {
            details: None,
            partial: false,
            publication: Some(operations::Publication::Image("new.dwarfs".into())),
            output: "done".into(),
        })
    });
    wait(&mut state);
    assert_eq!(state.status, Status::Done);
    assert_eq!(state.field(Field::Image), "new.dwarfs");
}

#[test]
fn command_preview_uses_the_current_language_without_changing_the_callers_locale() {
    let mut state = State::new(None);
    state.set_field(Field::Source, "/source".into());
    state.set_field(Field::Archive, "/out.dwarfs".into());
    state.edit_options(|o| o.resolution = "0s".into());
    let original = locale::worker_language();
    for language in Language::ALL {
        state.language = language;
        let error = state.preview(Action::Pack).unwrap_err();
        assert_eq!(state.enqueue(Action::Pack).unwrap_err(), error);
        assert_eq!(
            error,
            language.text(Key::AdvResolutionError),
            "{}",
            language.code()
        );
        assert_eq!(locale::worker_language(), original);
    }
}
#[test]
fn worker_uses_the_language_at_launch_even_after_the_user_switches_language() {
    let mut state = State::new(None);
    state.language = Language::German;
    state.start(Key::RunningInspect, false, |_, _| {
        Err(locale::message(Key::EmptyImage).into())
    });
    state.language = Language::Russian;
    state.cancel();
    assert!(!state.cancellable());
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.output, Language::German.text(Key::EmptyImage));
}

#[test]
fn shutdown_does_not_wait_forever_for_uninterruptible_io() {
    let mut state = State::new(None);
    let (release, gate) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    state.start(Key::RunningInspect, true, move |stop, _| {
        let _ = gate.recv_timeout(Duration::from_secs(5));
        tx.send(stop.load(Ordering::Relaxed)).unwrap();
        Err("stopped".into())
    });
    let start = Instant::now();
    drop(state);
    let _ = release.send(());
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
}

#[test]
fn queue_preserves_job_inputs_and_stops_before_next_job_on_error() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("src");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("test"), b"data").unwrap();
    let mut state = State::new(None);
    *state.field_mut(Field::Source) = source.display().to_string();
    *state.field_mut(Field::Level) = "0".into();
    for file in ["first", "conflict", "last"] {
        *state.field_mut(Field::Archive) = root.path().join(file).display().to_string();
        state.enqueue(Action::Pack).unwrap();
    }
    std::fs::write(root.path().join("conflict.dwarfs"), b"keep").unwrap();
    state.options.recompress = true;
    state.next();
    assert_eq!(
        state.packing.as_ref().unwrap().destination,
        root.path().join("first.dwarfs").display().to_string()
    );
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.queued().count(), 1);
    assert!(root.path().join("first.dwarfs").is_file());
    assert_eq!(
        std::fs::read(root.path().join("conflict.dwarfs")).unwrap(),
        b"keep"
    );
    assert!(!root.path().join("last.dwarfs").exists());
    state.next();
    wait(&mut state);
    assert_eq!(state.status, Status::Done);
    assert!(root.path().join("last.dwarfs").is_file());
}

#[test]
fn restored_queue_requires_manual_start_and_never_replays_consumed_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut first = State::new(Some("sample.dwarfs".into()));
    first.load_queue(path.clone()).unwrap();
    first.enqueue(Action::Inspect(Inspect::Summary)).unwrap();
    first.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
    let mut restored = State::new(None);
    restored.load_queue(path.clone()).unwrap();
    assert!(!restored.busy());
    assert!(restored.queued().eq(first.queued()));
    assert!(restored.dequeue(0), "{}", restored.output);
    restored.next();
    assert!(restored.busy(), "{}", restored.output);
    wait(&mut restored);
    let mut again = State::new(None);
    again.load_queue(path).unwrap();
    assert_eq!(again.queued().count(), 0);
}

#[test]
fn invalid_queue_cannot_schedule_privileged_actions_or_supply_display_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut state = State::new(Some("sample.dwarfs".into()));
    state.load_queue(path.clone()).unwrap();
    state.enqueue(Action::Inspect(Inspect::Summary)).unwrap();
    let mut data: serde_json::Value = crate::library::read(&path).unwrap();
    data["jobs"][0]["operation"] = serde_json::json!({"Unmount":{"mountpoint":"/tmp"}});
    data["jobs"][0]["title"] = "Inspect".into();
    crate::library::write(&path, &data).unwrap();
    let mut again = State::new(None);
    assert!(again.load_queue(path).is_err());
    assert!(!again.busy());
    assert_eq!(again.queued().count(), 0);
}

#[test]
fn failed_queue_update_keeps_the_waiting_job_and_prevents_replay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut state = State::new(Some("sample.dwarfs".into()));
    state.load_queue(path.clone()).unwrap();
    state.enqueue(Action::Inspect(Inspect::Summary)).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    state.next();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert!(!state.busy());
    assert_eq!(state.queued().count(), 1);
}

#[test]
fn image_suffix_is_applied_once_only_to_new_image_names() {
    for name in ["", "/tmp/", ".", "..", "a.dwarfs", "a.DWARFS", "a.img"] {
        assert_eq!(State::archive_name(name), name);
    }
    assert_eq!(
        State::archive_name("dir.v1/мой образ"),
        "dir.v1/мой образ.dwarfs"
    );
    let mut state = State::new(None);
    *state.field_mut(Field::Archive) = "backup".into();
    assert!(
        state
            .preview(Action::Pack)
            .unwrap()
            .contains("backup.dwarfs")
    );
    *state.field_mut(Field::Destination) = "output".into();
    let Operation::Extract { output, .. } = state.operation(Action::Extract).unwrap() else {
        panic!("expected extract")
    };
    assert_eq!(output, std::path::Path::new("output"));
}

#[test]
fn source_selection_suggests_a_sibling_without_replacing_the_output() {
    let mut state = State::new(None);
    assert!(!state.can_run(Action::Pack));
    state.set_field(Field::Source, "/tmp/Архив.1/".into());
    assert!(!state.can_run(Action::Pack));
    assert_eq!(
        state.suggested_archive().as_deref(),
        Some("/tmp/Архив.1.dwarfs")
    );
    state.set_field(Field::Archive, "/mnt/custom.dwfs".into());
    state.set_field(Field::Source, "/tmp/another".into());
    assert!(state.suggested_archive().is_none());
    assert!(state.can_run(Action::Pack));
    state.set_field(Field::Source, String::new());
    assert!(!state.can_run(Action::Pack));

    state.set_field(Field::Archive, String::new());
    state.set_field(Field::Source, "/".into());
    assert!(state.suggested_archive().is_none());
    state.edit_options(|o| o.recompress = true);
    state.set_field(Field::Source, "/tmp/original.dwarfs".into());
    assert!(state.suggested_archive().is_none());
}

#[test]
fn choosing_another_folder_updates_only_the_automatic_archive_name() {
    let mut state = State::new(None);
    state.set_field(Field::Source, "/tmp/Photos".into());
    assert!(state.apply_archive_suggestion().is_some());
    assert_eq!(state.field(Field::Archive), "/tmp/Photos.dwarfs");

    state.set_field(Field::Source, "/mnt/Videos/".into());
    assert!(state.apply_archive_suggestion().is_some());
    assert_eq!(state.field(Field::Archive), "/mnt/Videos.dwarfs");

    // Explicitly choosing the proposed path makes it the user's choice.
    state.set_field(Field::Archive, "/mnt/Videos.dwarfs".into());
    state.set_field(Field::Source, "/tmp/Other".into());
    assert!(state.apply_archive_suggestion().is_none());
    assert_eq!(state.field(Field::Archive), "/mnt/Videos.dwarfs");

    state.set_field(Field::Archive, String::new());
    assert!(state.apply_archive_suggestion().is_some());
    assert_eq!(state.field(Field::Archive), "/tmp/Other.dwarfs");
    state.edit_options(|o| o.recompress = true);
    state.set_field(Field::Source, "/tmp/image.dwarfs".into());
    assert!(state.apply_archive_suggestion().is_none());
    assert_eq!(state.field(Field::Archive), "/tmp/Other.dwarfs");

    state.edit_options(|o| o.recompress = false);
    state.set_field(Field::Source, "/".into());
    assert!(state.apply_archive_suggestion().is_some());
    assert!(state.field(Field::Archive).is_empty());
}

#[test]
fn inspect_requires_an_open_image_without_breaking_large_image_export() {
    let mut state = State::new(None);
    state.page = Page::Inspect;
    state.load_tree();
    for &action in Page::Inspect.actions() {
        assert!(!state.can_run(action));
        state.run(action);
        assert!(!state.busy());
        assert_eq!(state.status, Status::Ready);
    }
    assert_eq!(
        Page::Inspect.actions(),
        &[
            Action::Inspect(Inspect::Summary),
            Action::Inspect(Inspect::Verify),
            Action::Inspect(Inspect::Sha256)
        ]
    );
    assert!(!state.can_run(Action::Mount));
    assert!(!state.can_run(Action::Extract));
    state.select_image("large.dwarfs".into());
    // A cancelled or rejected listing must not prevent independent verification.
    assert!(state.can_run(Action::Inspect(Inspect::Verify)));
    state.browser = crate::browser::Browser::limited();
    assert!(state.can_run(Action::Inspect(Inspect::Verify)));
    state.select_image(String::new());
    assert!(!state.can_run(Action::Inspect(Inspect::Verify)));
}

fn uncompressed_image(dir: &std::path::Path, data: &[u8]) -> std::path::PathBuf {
    let source = dir.join("input");
    let image = dir.join("backup.dwarfs");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("payload"), data).unwrap();
    Operation::Pack {
        source,
        output: image.clone(),
        level: 0,
    }
    .run(
        &operations::Tools::default(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    image
}

fn readable_damaged_image(dir: &std::path::Path) -> std::path::PathBuf {
    let data: Vec<u8> = (0..=255).cycle().take(8192).collect();
    let image = uncompressed_image(dir, &data);
    // An uncompressed block can remain readable with a broken block checksum.
    std::fs::copy(&image, dir.join("original.dwarfs")).unwrap();
    let mut bytes = std::fs::read(&image).unwrap();
    let block = bytes
        .windows(data.len())
        .position(|chunk| chunk == data)
        .unwrap();
    bytes[block + 23] ^= 1;
    std::fs::write(&image, bytes).unwrap();
    image
}

#[test]
fn failed_integrity_check_never_becomes_a_silent_sha_verified_restore() {
    let dir = tempfile::tempdir().unwrap();
    let image = readable_damaged_image(dir.path());
    let output = dir.path().join("output");
    let mut state = State::new(Some(image.display().to_string()));
    state.run(Action::Inspect(Inspect::Verify));
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert!(matches!(
        state.details,
        Some(operations::ReportView::ReadError {
            title: Key::ImageIntegrityError,
            ..
        })
    ));
    state.clear_report();
    state.set_field(Field::Destination, output.display().to_string());
    state.edit_options(|o| o.verify_extract = true);
    state.run(Action::Extract);
    wait(&mut state);
    assert!(
        !output.exists(),
        "a SHA match against a known bad image is not consent"
    );
    assert!(matches!(state.status, Status::RecoveryRequired(_)));
    state.cancel();
    state.recover();
    assert_eq!(state.status, Status::Cancelled);
    assert!(!state.busy());
    assert!(!output.exists());

    state.run(Action::Extract);
    wait(&mut state);
    assert!(matches!(state.status, Status::RecoveryRequired(_)));
    state.set_image_offset("0".into());
    state.recover();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.output, state.language.text(Key::CheckImageChanged));
    assert!(!output.exists());
    state.set_image_offset(String::new());

    state.run(Action::Extract);
    wait(&mut state);
    state.recover();
    wait(&mut state);
    assert_eq!(state.status, Status::Warnings, "{}", state.output);
    assert!(
        state
            .output
            .contains(state.language.text(Key::RecoveredFiles))
    );
    assert!(
        state
            .output
            .contains(state.language.text(Key::ExtractCompared))
    );
    assert_ne!(
        std::fs::read(output.join("payload")).unwrap(),
        std::fs::read(dir.path().join("input/payload")).unwrap()
    );

    let second = dir.path().join("second");
    state.set_field(Field::Destination, second.display().to_string());
    state.run(Action::Extract);
    wait(&mut state);
    assert!(matches!(state.status, Status::RecoveryRequired(_)));
    // Replacing a file between the prompt and the click must void consent.
    std::fs::rename(dir.path().join("original.dwarfs"), &image).unwrap();
    state.recover();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert!(!second.exists());
    state.run(Action::Extract);
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    assert!(second.join("payload").is_file());
}

#[test]
fn preflight_checks_all_blocks_before_any_kind_of_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let image = readable_damaged_image(dir.path());
    for (name, archive, folders) in [
        ("subset", "", false),
        ("archive", "zip", false),
        ("dirs", "", true),
    ] {
        let output = dir.path().join(name);
        let mut state = State::new(Some(image.display().to_string()));
        state.edit_options(|o| {
            o.verify_before_extract = true;
            o.archive = archive.into();
            o.directories_only = folders;
        });
        if !folders {
            state.set_field(Field::Pattern, "*.absent".into());
        }
        state.set_field(Field::Destination, output.display().to_string());
        let preview = state.preview(Action::Extract).unwrap();
        assert!(
            preview
                .lines()
                .next()
                .unwrap()
                .contains("--check-integrity")
        );
        state.run(Action::Extract);
        wait(&mut state);
        assert_eq!(state.status, Status::Failed, "{name}: {}", state.output);
        assert!(matches!(
            state.details,
            Some(operations::ReportView::ReadError {
                title: Key::ImageIntegrityError,
                ..
            })
        ));
        assert!(!output.exists());
        state.edit_options(|o| o.verify_before_extract = false);
        state.run(Action::Extract);
        wait(&mut state);
        assert!(matches!(state.status, Status::RecoveryRequired(_)));
        assert!(!output.exists());
    }
}

fn assert_one_waiting_restore(state: &State) {
    assert_eq!(state.queued().len(), 1);
    assert!(state.unfinished_job().is_none());
    let summary = state.queue_summary().unwrap();
    assert!(summary.contains(&format!("{}: 1", state.language.text(Key::QueueWaiting))));
    assert!(!summary.contains(state.language.text(Key::StatusFailed)));
    assert!(!summary.contains(state.language.text(Key::StatusCancelled)));
}

#[test]
fn queued_recovery_never_inherits_a_manual_override_or_a_different_form() {
    let dir = tempfile::tempdir().unwrap();
    let image = readable_damaged_image(dir.path());
    let queue = dir.path().join("queue.json");
    let output = dir.path().join("out");
    let mut state = State::new(Some(image.display().to_string()));
    state.load_queue(queue.clone()).unwrap();
    state.set_field(Field::Destination, output.display().to_string());
    state.enqueue(Action::Extract).unwrap();
    state.run(Action::Inspect(Inspect::Verify));
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    let history = std::fs::read_to_string(dir.path().join("integrity.json")).unwrap();
    assert!(!history.contains("backup") && !history.contains('/'));
    // Let this user explicitly recover to a separate destination. Never reuse
    // that consent for the pre-existing queue, including after an app restart.
    state.set_field(
        Field::Destination,
        dir.path().join("manual").display().to_string(),
    );
    state.run(Action::Extract);
    wait(&mut state);
    state.recover();
    wait(&mut state);
    assert_eq!(state.status, Status::Warnings);
    assert!(dir.path().join("manual/payload").is_file());
    let mut reopened = State::new(None);
    reopened.load_queue(queue.clone()).unwrap();
    reopened.next();
    wait(&mut reopened);
    assert_eq!(reopened.status, Status::Failed);
    assert!(
        reopened
            .output
            .contains(reopened.language.text(Key::RecoveryQueue))
    );
    assert_one_waiting_restore(&reopened);
    assert!(!output.exists());
    let mut after = State::new(None);
    after.load_queue(queue).unwrap();
    assert_eq!(after.queued().len(), 1);
    // Cancel after the worker put the job back, before the UI consumed its result.
    after.next();
    after.job.as_mut().unwrap().finish_before_poll();
    after.cancel();
    wait(&mut after);
    assert_eq!(after.status, Status::Cancelled);
    assert_one_waiting_restore(&after);
    std::fs::rename(dir.path().join("original.dwarfs"), image).unwrap();
    after.next();
    wait(&mut after);
    assert_eq!(after.status, Status::Done, "{}", after.output);
    assert!(output.join("payload").is_file());
}

#[test]
fn verified_image_is_remembered_but_the_optional_check_always_runs_again() {
    let dir = tempfile::tempdir().unwrap();
    let image = uncompressed_image(dir.path(), b"payload");
    let queue = dir.path().join("queue.json");
    let mut state = State::new(Some(image.display().to_string()));
    state.load_queue(queue.clone()).unwrap();
    state.run(Action::Inspect(Inspect::Verify));
    wait(&mut state);
    assert_eq!(state.status, Status::Done);
    for (name, check, label) in [
        ("remembered", false, Key::ImageVerifiedEarlier),
        ("fresh", true, Key::Verified),
    ] {
        let mut reopened = State::new(Some(image.display().to_string()));
        reopened.load_queue(queue.clone()).unwrap();
        reopened.set_field(
            Field::Destination,
            dir.path().join(name).display().to_string(),
        );
        reopened.edit_options(|o| o.verify_before_extract = check);
        reopened.run(Action::Extract);
        wait(&mut reopened);
        assert_eq!(reopened.status, Status::Done, "{}", reopened.output);
        assert!(reopened.output.starts_with(reopened.language.text(label)));
    }
}

#[test]
fn preview_cannot_export_known_damaged_data_around_the_recovery_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let image = readable_damaged_image(dir.path());
    let output = dir.path().join("saved");
    let mut state = State::new(Some(image.display().to_string()));
    state.run(Action::Inspect(Inspect::Verify));
    wait(&mut state);
    let error = operations::export_file(
        &state.configured(),
        &image,
        "payload",
        ":payload",
        8192,
        &output,
        &false.into(),
    )
    .unwrap_err();
    assert_eq!(error, state.language.text(Key::RecoveryManual));
    assert!(!output.exists());
}

#[test]
fn preview_export_reports_unsaved_verification_without_changing_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let data = b"original\0bytes";
    let image = uncompressed_image(dir.path(), data);
    let history = dir.path().join("integrity.json");
    std::fs::write(&history, "invalid").unwrap();
    let output = dir.path().join("saved");
    let mut state = State::new(Some(image.display().to_string()));
    state.load_queue(dir.path().join("queue.json")).unwrap();
    state.edit_options(|o| o.verify_before_extract = true);
    let report = operations::export_file(
        &state.configured(),
        &image,
        "payload",
        ":payload",
        data.len() as u64,
        &output,
        &false.into(),
    )
    .unwrap();
    assert_eq!(std::fs::read(output).unwrap(), data);
    assert_eq!(std::fs::read_to_string(history).unwrap(), "invalid");
    assert!(report.output.contains(state.language.text(Key::Verified)));
    assert!(
        report
            .output
            .contains(state.language.text(Key::CheckHistoryNotSaved))
    );
}

#[test]
fn queued_preflight_is_mandatory_even_after_the_user_changes_the_form() {
    let dir = tempfile::tempdir().unwrap();
    let image = readable_damaged_image(dir.path());
    let path = dir.path().join("queue.json");
    let output = dir.path().join("out");
    let mut state = State::new(Some(image.display().to_string()));
    state.load_queue(path.clone()).unwrap();
    state.set_field(Field::Destination, output.display().to_string());
    state.edit_options(|o| o.verify_before_extract = true);
    state.enqueue(Action::Extract).unwrap();
    let mut reopened = State::new(None);
    reopened.load_queue(path.clone()).unwrap();
    assert!(!reopened.options().verify_before_extract);
    reopened.next();
    wait(&mut reopened);
    assert_eq!(reopened.status, Status::Failed);
    assert!(
        reopened
            .output
            .contains(reopened.language.text(Key::ImageIntegrityError))
    );
    assert!(!output.exists());
    let mut retry = State::new(None);
    retry.load_queue(path).unwrap();
    assert!(retry.unfinished_job().is_none());
    assert!(
        retry.queued().eq(state.queued()),
        "a blocked restore must survive restart"
    );
    assert_one_waiting_restore(&reopened);
    std::fs::rename(dir.path().join("original.dwarfs"), image).unwrap();
    retry.next();
    wait(&mut retry);
    assert_eq!(retry.status, Status::Done, "{}", retry.output);
    assert!(retry.queued().next().is_none());
    assert!(output.join("payload").is_file());
}

#[test]
fn failed_image_reads_keep_the_diagnostic_separate_from_the_localized_explanation() {
    let dir = tempfile::tempdir().unwrap();
    let image = uncompressed_image(dir.path(), b"payload");
    let original = std::fs::read(&image).unwrap();
    std::fs::write(&image, &original[..original.len() - 10]).unwrap();
    let mut state = State::new(Some(image.display().to_string()));
    state.language = Language::Russian;
    let destination = dir.path().join("out");
    state.set_field(Field::Destination, destination.display().to_string());
    // Exercise the extractor itself before the verification failure is remembered.
    for action in [
        None,
        Some(Action::Extract),
        Some(Action::Inspect(Inspect::Verify)),
    ] {
        match action {
            None => state.load_tree(),
            Some(action) => state.run(action),
        }
        wait(&mut state);
        assert_eq!(state.status, Status::Failed);
        assert!(
            state.output.contains("truncated section data"),
            "{}",
            state.output
        );
        assert_eq!(
            state.details,
            Some(operations::ReportView::ReadError {
                title: Key::ImageTruncated,
                advice: Key::ImageCopyHelp,
            })
        );
        assert!(!destination.exists());
    }
    std::fs::write(&image, original).unwrap();
    assert!(state.set_image_offset("1".into()));
    state.run(Action::Inspect(Inspect::Verify));
    wait(&mut state);
    assert!(matches!(
        state.details,
        Some(operations::ReportView::ReadError {
            title: Key::ImageOffsetMismatch,
            ..
        })
    ));
    assert!(state.set_image_offset(String::new()));
    state.run(Action::Inspect(Inspect::Verify));
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    assert!(state.details.is_none());
}
#[test]
fn failed_reload_at_a_different_offset_cannot_reuse_old_patterns() {
    let container = tempfile::NamedTempFile::new().unwrap();
    let mut state = State::new(Some(container.path().display().to_string()));
    assert!(state.set_image_offset("42".into()));
    state.browser = crate::browser::Browser::parse(
        br#"{"root":{"type":"directory","inodes":[{"name":"old","type":"file"}]}}"#,
    )
    .unwrap();
    state.browser.image_stamp = Some(operations::ImageStamp::from_metadata(
        &container.as_file().metadata().unwrap(),
    ));
    state.update_browser(crate::browser::Action::Select(0));
    assert_eq!(state.browser.patterns().unwrap(), [":old"]);
    assert!(state.set_image_offset("43".into()));
    state.load_tree();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert!(!state.browser.is_loaded());
    let op = state.operation(Action::Extract).unwrap();
    let tools = state.for_operation(&op).unwrap();
    assert!(tools.patterns.is_empty());
    assert!(tools.selected_image.is_none());
}

#[test]
fn rejected_reload_cannot_turn_a_selection_into_whole_image_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = State::new(Some(dir.path().join("gone.dwarfs").display().to_string()));
    state.browser = crate::browser::Browser::parse(
        br#"{"root":{"type":"directory","inodes":[{"name":"keep","type":"file"},{"name":"skip","type":"file"}]}}"#,
    ).unwrap();
    state.update_browser(crate::browser::Action::Select(0));
    state.load_tree();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.browser.patterns().unwrap(), [":keep"]);
}

#[test]
fn small_images_keep_final_packing_metrics_even_if_no_intermediate_frame_was_seen() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("input");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("file"), b"small").unwrap();
    let dest = dir.path().join("output.dwarfs");
    let mut s = State::new(None);
    *s.field_mut(Field::Source) = src.display().to_string();
    *s.field_mut(Field::Archive) = dest.display().to_string();
    *s.field_mut(Field::Level) = "0".into();
    s.run(Action::Pack);
    wait(&mut s);
    assert_eq!(s.status, Status::Done, "{}", s.output);
    let metrics = &s.packing.as_ref().unwrap().metrics;
    assert_eq!(metrics.image_bytes, Some(dest.metadata().unwrap().len()));
    assert_eq!(metrics.files, Some(1));
    assert_eq!(metrics.original, "5 B");
    assert_eq!(metrics.duplicate_files, Some(0));
    assert_eq!(metrics.dedup_saved, "0 B");
    assert_eq!(metrics.segment_saved, "0 B");
    assert!(!s.output.contains("compressed filesystem:"));
    let elapsed = s.packing.as_ref().unwrap().elapsed;
    s.export_pack(dest.display().to_string());
    wait(&mut s);
    assert_eq!(s.status, Status::Failed);
    assert_eq!(s.packing.as_ref().unwrap().elapsed, elapsed);
    let report = dir.path().join("pack.json");
    s.export_pack(report.display().to_string());
    wait(&mut s);
    assert_eq!(s.status, Status::Done, "{}", s.output);
    assert!(report.is_file());
    assert_eq!(s.packing.as_ref().unwrap().elapsed, elapsed);
    s.run(Action::Pack);
    wait(&mut s);
    assert_eq!(s.status, Status::Failed);
    assert!(s.packing.is_none());
}

#[test]
fn stale_instances_cannot_overwrite_the_queue_or_replay_a_claim() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut first = State::new(Some("sample.dwarfs".into()));
    let mut stale = State::new(Some("other.dwarfs".into()));
    first.load_queue(path.clone()).unwrap();
    stale.load_queue(path.clone()).unwrap();
    first.enqueue(Action::Inspect(Inspect::Summary)).unwrap();
    assert!(stale.enqueue(Action::Inspect(Inspect::Verify)).is_err());
    stale.load_queue(path.clone()).unwrap();
    assert!(stale.queued().eq(first.queued()));
    first.next();
    assert!(first.busy());
    wait(&mut first);
    stale.next();
    wait(&mut stale);
    assert!(!stale.busy());
    assert_eq!(stale.status, Status::Failed);
    assert_eq!(stale.queued().count(), 1);
    stale.load_queue(path).unwrap();
    assert_eq!(stale.queued().count(), 0);
}

#[test]
fn inspection_migrates_unrelated_paths_out_of_legacy_queues() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut state = State::new(Some("/sample.dwarfs".into()));
    state.load_queue(path.clone()).unwrap();
    state.edit_options(|o| {
        o.input_list = "/unrelated/list".into();
        o.header = "/unrelated/header".into();
        o.filters = "+ /unrelated/photos".into();
        o.offset = "240".into();
        o.workers = "3".into();
        o.checksum = "sha512".into();
    });
    state.enqueue_async(Action::Inspect(Inspect::Verify));
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    let mut json: serde_json::Value = crate::library::read(&path).unwrap();
    assert_eq!(
        json["jobs"][0]["tools"]["options"],
        serde_json::json!({"workers":"3","offset":"240"})
    );
    json["jobs"][0]["tools"]["options"] = serde_json::to_value(state.options()).unwrap();
    json["jobs"][0]["tools"]["patterns"] = serde_json::json!(["/unrelated/pattern"]);
    crate::library::write(&path, &json["jobs"]).unwrap();
    let mut restored = State::new(None);
    restored.load_queue(path.clone()).unwrap();
    assert!(restored.queued().eq(state.queued()));
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("unrelated")
    );
    restored.dequeue_async(0);
    wait(&mut restored);
    assert_eq!(restored.status, Status::Done);
    assert_eq!(
        crate::library::read::<serde_json::Value>(&path).unwrap()["jobs"],
        serde_json::json!([])
    );
}

#[test]
fn queue_projection_keeps_inputs_needed_by_each_command() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut state = State::new(Some("/image".into()));
    state.load_queue(path.clone()).unwrap();
    state.set_field(Field::Source, "/src".into());
    state.set_field(Field::Archive, "/out.dwarfs".into());
    state.set_field(Field::Destination, "/dest".into());
    state.edit_options(|o| {
        o.input_list = "/list".into();
        o.header = "/header".into();
        o.checksum = "sha512".into();
        o.disk_writers = "4".into();
        o.verify_extract = true;
        o.private_extract = true;
        o.reset_times = true;
        o.keep_times = true;
        o.verify_pack = true;
    });
    for action in [
        Action::Pack,
        Action::Extract,
        Action::Inspect(Inspect::Sha256),
    ] {
        state.enqueue(action).unwrap();
    }
    assert!(state.queued().next().unwrap().contains("--check-integrity"));
    let data: serde_json::Value = crate::library::read(&path).unwrap();
    assert_eq!(
        data["jobs"][0]["tools"]["options"],
        serde_json::json!({"input_list":"/list","header":"/header","keep_times":true,"verify_pack":true})
    );
    assert_eq!(
        data["jobs"][1]["tools"]["options"],
        serde_json::json!({"disk_writers":"4","verify_extract":true,"private_extract":true,"reset_times":true})
    );
    assert_eq!(
        data["jobs"][2]["tools"]["options"],
        serde_json::json!({"checksum":"sha512"})
    );
    let mut restored = State::new(None);
    restored.load_queue(path).unwrap();
    assert!(restored.queued().eq(state.queued()));
}

#[test]
fn public_image_edit_never_transfers_another_images_selection() {
    let mut state = State::new(Some("/first".into()));
    state.browser = crate::browser::Browser::parse(
        br#"{"root":{"type":"directory","inodes":[{"name":"shared","type":"file","size":12}]}}"#,
    )
    .unwrap();
    state.update_browser(crate::browser::Action::Select(0));
    state.set_field(Field::Image, "/next".into());
    assert_eq!(state.browser().selected_count(), 0);
    state.switch_image(0);
    assert_eq!(state.browser().selected_count(), 1);
    assert!(state.edit_options(|o| o.offset = "42".into()));
    assert!(!state.browser().is_loaded());
}

#[test]
fn asynchronous_queue_edits_leave_copyable_reports_intact_even_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut state = State::new(Some("/image".into()));
    state.load_queue(path.clone()).unwrap();
    state.status = Status::Done;
    state.output = "{}".into();
    state.details = Some(operations::ReportView::Image(
        operations::DetailSection::Json,
    ));
    state.enqueue_async(Action::Inspect(Inspect::Verify));
    assert!(state.editing_queue());
    assert_eq!(state.output, "{}");
    wait(&mut state);
    assert_eq!(state.queued().len(), 1);
    assert_eq!(
        state.details,
        Some(operations::ReportView::Image(
            operations::DetailSection::Json
        ))
    );
    assert_eq!(state.output, "{}");
    assert!(state.take_queue_error().is_none());
    std::fs::write(&path, b"[]").unwrap();
    state.dequeue_async(0);
    wait(&mut state);
    assert_eq!(state.queued().len(), 1);
    assert!(state.take_queue_error().is_some());
    assert_eq!(state.status, Status::Done);
    assert_eq!(
        state.details,
        Some(operations::ReportView::Image(
            operations::DetailSection::Json
        ))
    );
    assert_eq!(state.output, "{}");
}

#[test]
fn packing_space_check_needs_a_destination_and_never_uses_an_unrelated_disk() {
    let root = tempfile::tempdir().unwrap();
    let mut state = State::new(None);
    state.set_field(Field::Source, root.path().display().to_string());
    state.check_space();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.output, state.language.text(Key::SpaceChooseArchive));

    let missing = root.path().join("missing");
    state.set_field(
        Field::Archive,
        missing.join("new.dwarfs").display().to_string(),
    );
    state.check_space();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    let cause = missing.metadata().unwrap_err();
    assert_eq!(
        state.output,
        format!("{} ({cause})", state.language.text(Key::SpaceUnavailable))
    );
    assert!(!missing.exists());

    std::fs::create_dir(&missing).unwrap();
    state.check_space();
    wait(&mut state);
    assert!(
        state
            .output
            .starts_with(state.language.text(Key::SpaceFree))
    );
    assert!(
        state.output.ends_with(" B)") || state.output.ends_with(" B"),
        "{}",
        state.output
    );
}

#[test]
fn selection_space_counts_nested_paths_once_and_distinguishes_hard_links_from_copies() {
    use crate::browser::{Action::Select, Browser, SelectionTotals};
    let mut state = State::new(None);
    state.page = Page::Extract;
    state.browser = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
        {"name":"dir","type":"directory","inodes":[
            {"name":"a","type":"file","size":3000,"inode":1},
            {"name":"b","type":"file","size":3000,"inode":1},
            {"name":"link","type":"link"}]},
        {"name":"skip","type":"file","size":999999},
        {"name":"copy","type":"file","size":3000,"inode":2}
    ]}}"#,
    )
    .unwrap();
    for index in [1, 0, 5] {
        state.update_browser(Select(index));
    }
    assert_eq!(
        state.browser.selection_totals(),
        SelectionTotals {
            paths: 4,
            bytes: Some(9000)
        }
    );
    state.check_space();
    wait(&mut state);
    assert_eq!(state.details, Some(operations::ReportView::Space));
    assert!(state.output.contains("(6000 B)"), "{}", state.output);
    assert!(state.output.contains("(9000 B)"));
    // There is no destination yet. Selection totals should be independent of host storage.
    assert!(state.output.contains(&format!(
        "{}\t{}",
        state.language.text(Key::SpaceFree),
        state.language.text(Key::DestinationRequired)
    )));
    assert!(
        !state
            .output
            .contains(state.language.text(Key::SpaceSurplus))
    );
    assert!(
        !state
            .output
            .contains(state.language.text(Key::SpaceDeficit))
    );
    assert!(
        !state
            .output
            .contains(state.language.text(Key::SpaceOriginal))
    );
    state.update_browser(Select(0));
    // Clearing the folder also clears the earlier mark on a. Only copy remains.
    assert_eq!(
        state.browser.selection_totals(),
        SelectionTotals {
            paths: 1,
            bytes: Some(3000)
        }
    );
    state.update_browser(Select(1));
    assert_eq!(
        state.browser.selection_totals(),
        SelectionTotals {
            paths: 2,
            bytes: Some(6000)
        }
    );
    state.update_browser(crate::browser::Action::Clear);
    assert_eq!(state.browser.selection_totals(), SelectionTotals::default());
}

#[test]
fn selection_space_never_wraps_or_counts_unknown_file_sizes_as_zero() {
    use crate::browser::{Action::Select, Browser};
    let mut browser = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
        {"name":"a","type":"file","size":18446744073709551615},
        {"name":"b","type":"file","size":1},
        {"name":"c","type":"file"}
    ]}}"#,
    )
    .unwrap();
    browser.update(Select(0));
    browser.update(Select(1));
    assert_eq!(browser.selection_totals().bytes, None);
    assert_eq!(
        browser.unique_size_job()(&AtomicBool::new(false)).unwrap(),
        None
    );
    browser.update(Select(0));
    browser.update(Select(2));
    assert_eq!(browser.selection_totals().bytes, None);
    assert_eq!(
        browser.unique_size_job()(&AtomicBool::new(false)).unwrap(),
        None
    );
}

#[test]
fn reload_does_not_replace_queue_or_report_with_invalid_disk_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut state = State::new(Some("/sample.dwarfs".into()));
    state.load_queue(path.clone()).unwrap();
    state.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
    state.output = "prior report".into();
    std::fs::write(&path, b"{").unwrap();
    state.reload_queue();
    wait(&mut state);
    assert!(state.take_queue_error().is_some());
    assert_eq!(state.queued().len(), 1);
    assert_eq!(state.output, "prior report");
    assert_eq!(std::fs::read(path).unwrap(), b"{");
}

#[test]
fn auto_level_applies_only_a_successful_trial_and_keeps_manual_slow_levels() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = State::new(None);
    assert_eq!(state.field(Field::Level), "7");
    state.set_field(Field::Source, dir.path().display().to_string());
    state.set_field(Field::Level, "9".into());
    state.auto_level();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.field(Field::Level), "9");
    std::fs::write(dir.path().join("input"), b"sample content".repeat(8192)).unwrap();
    state.auto_level();
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    assert!(matches!(state.field(Field::Level), "1" | "4" | "7"));
    assert_eq!(state.details, Some(operations::ReportView::Trials));
    for level in [1, 4, 7] {
        assert!(state.output.contains(&format!("Level {level}\t")));
    }
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    state.set_field(Field::Level, "8".into());
    state.auto_level();
    state.cancel();
    wait(&mut state);
    assert_eq!(state.status, Status::Cancelled);
    assert_eq!(state.field(Field::Level), "8");
}

#[test]
fn restored_rewrite_preserves_only_the_active_metadata_controls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut state = State::new(None);
    state.load_queue(path.clone()).unwrap();
    state.set_field(Field::Source, "/source.dwarfs".into());
    state.set_field(Field::Archive, "/out.dwarfs".into());
    state.edit_options(|o| {
        o.clean_metadata();
        o.owner = "123".into();
        o.scanner_workers = "45".into();
        o.mount_uid = "1000".into();
        o.normalize_permissions = true;
        o.metadata_codec = "lz4".into();
    });
    state.enqueue(Action::Pack).unwrap();
    state.edit_options(|o| o.rebuild_metadata = true);
    state.set_field(Field::Archive, "/out-2.dwarfs".into());
    state.enqueue(Action::Pack).unwrap();
    let mut restored = State::new(None);
    restored.load_queue(path.clone()).unwrap();
    let data: serde_json::Value = crate::library::read(&path).unwrap();
    let first = &data["jobs"][0]["tools"]["options"];
    assert_eq!(first["recompress_mode"], "metadata");
    assert_eq!(first["metadata_codec"], "lz4");
    assert_eq!(first["verify_pack"], true);
    for key in [
        "owner",
        "scanner_workers",
        "mount_uid",
        "normalize_permissions",
    ] {
        assert!(first.get(key).is_none());
    }
    let second = &data["jobs"][1]["tools"]["options"];
    assert_eq!(second["owner"], "123");
    assert_eq!(second["normalize_permissions"], true);
    assert!(restored.queued().eq(state.queued()));
}

#[test]
fn successful_folder_batch_then_verification_have_separate_totals_and_preserve_sources() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = State::new(None);
    state.load_queue(dir.path().join("queue.json")).unwrap();
    let folders: Vec<_> = ["one", "two"].map(|name| dir.path().join(name)).into();
    for path in &folders {
        std::fs::create_dir(path).unwrap();
        std::fs::write(path.join("payload"), b"still here").unwrap();
    }
    state.enqueue_batch(folders.clone(), Some(dir.path().to_owned()));
    wait(&mut state);
    assert_eq!(state.queued().len(), 2);
    state.next();
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    assert_eq!(
        state.details,
        Some(operations::ReportView::Queue { log_start: None })
    );
    assert!(state.output.contains("#2  Completed"));
    let mut images = Vec::new();
    for folder in folders {
        assert_eq!(
            std::fs::read(folder.join("payload")).unwrap(),
            b"still here"
        );
        images.push(folder.with_extension("dwarfs"));
    }
    state.enqueue_batch(images, None);
    wait(&mut state);
    assert_eq!(state.queued().len(), 2);
    state.next();
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    assert!(state.output.contains("Completed\t2"));
    assert_eq!(state.queued().len(), 0);
}

#[test]
fn cancel_at_delivery_discards_read_only_reports_and_pending_trees() {
    for details in [
        None,
        Some(operations::ReportView::Diagnostics),
        Some(operations::ReportView::Space),
        Some(operations::ReportView::Usage),
        Some(operations::ReportView::Duplicates),
    ] {
        let mut state = State::new(None);
        if details.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            tx.send(crate::browser::Browser::limited()).unwrap();
            state.tree = Some(rx);
        }
        let (ready, wait_ready) = mpsc::sync_channel(0);
        state.start(Key::RunningInspect, true, move |_, _| {
            ready.send(()).unwrap();
            Ok(Report {
                publication: None,
                details,
                output: "stale".into(),
                partial: false,
            })
        });
        wait_ready.recv_timeout(Duration::from_secs(3)).unwrap();
        state.cancel();
        wait(&mut state);
        assert_eq!(state.status, Status::Cancelled);
        assert!(!state.browser.is_loaded());
        assert!(state.details.is_none());
        assert!(!state.output.contains("stale"));
    }
}

#[test]
fn trial_only_changes_active_image_after_explicit_successful_save() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("input");
    let archive = dir.path().join("output.dwarfs");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("a"), b"a").unwrap();
    let mut state = State::new(Some("original.dwarfs".into()));
    state.set_field(Field::Source, source.display().to_string());
    state.set_field(Field::Archive, archive.display().to_string());
    state.set_field(Field::Level, "1".into());
    state.trial_pack(false);
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    assert!(state.packing.as_ref().unwrap().metrics.is_trial());
    assert_eq!(state.field(Field::Image), "original.dwarfs");
    assert!(!archive.exists());
    std::fs::write(&archive, b"preserve").unwrap();
    state.accept_trial();
    wait(&mut state);
    assert_eq!(state.status, Status::Failed);
    assert!(state.packing.as_ref().unwrap().metrics.is_trial());
    assert_eq!(state.field(Field::Image), "original.dwarfs");
    std::fs::remove_file(&archive).unwrap();
    state.accept_trial();
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    assert!(!state.packing.as_ref().unwrap().metrics.is_trial());
    assert_eq!(state.field(Field::Image), archive.to_str().unwrap());
    assert!(archive.is_file());
}

#[test]
fn desktop_compare_can_show_text_and_select_from_an_unopened_tree() {
    let dir = tempfile::tempdir().unwrap();
    let mut images = Vec::new();
    for (name, body) in [("before", "same\nold\n"), ("after", "same\nnew\n")] {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("a[1].txt"), body).unwrap();
        std::fs::write(path.join("stay"), "unchanged").unwrap();
        let image = path.with_extension("dwarfs").display().to_string();
        let mut build = State::new(None);
        build.set_field(Field::Source, path.display().to_string());
        build.set_field(Field::Archive, image.clone());
        build.run(Action::Pack);
        wait(&mut build);
        assert_eq!(build.status, Status::Done, "{}", build.output);
        images.push(image);
    }
    let mut s = State::new(Some(images[0].clone()));
    s.open_image(images[1].clone());
    s.switch_image(0);
    s.compare_image_content(1);
    wait(&mut s);
    assert_eq!(s.status, Status::Done, "{}", s.output);
    let original = s.output.clone();
    for view in [
        ComparisonView::Text("a[1].txt".into()),
        ComparisonView::Renames,
    ] {
        s.comparison_view(view);
        s.job.as_mut().unwrap().finish_before_poll();
        s.cancel();
        wait(&mut s);
        assert_eq!(s.status, Status::Cancelled);
        assert!(s.output.ends_with(&original));
    }
    let report = dir.path().join("changes.html");
    s.comparison_view(ComparisonView::Html(report.display().to_string()));
    s.job.as_mut().unwrap().finish_before_poll();
    s.cancel();
    wait(&mut s);
    assert_eq!(s.status, Status::Done);
    assert!(report.exists());
    s.comparison_view(ComparisonView::Text("a[1].txt".into()));
    wait(&mut s);
    assert_eq!(s.status, Status::Done, "{}", s.output);
    assert!(
        s.output.contains("- 2\t\"old\\n\"") && s.output.contains("+ 2\t\"new\\n\""),
        "{}",
        s.output
    );
    assert!(s.can_select_changes(true));
    s.select_changes(true);
    wait(&mut s);
    assert_eq!(s.status, Status::Done, "{}", s.output);
    assert_eq!(s.field(Field::Image), images[1]);
    assert!(s.browser().visible_count() >= 2);
    assert_eq!(s.browser().patterns().unwrap(), [r":a\[1\].txt"]);
}

#[test]
fn compression_recommendation_is_scoped_to_the_sampled_folder() {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("input"), b"repeat".repeat(8192)).unwrap();
    let mut s = State::new(None);
    let path = source.path().display().to_string();
    s.set_field(Field::Source, path.clone());
    s.set_field(Field::Level, "8".into());
    let original = s.options().clone();
    s.benchmark([false, true, false, true, false]);
    wait(&mut s);
    assert_eq!(s.status, Status::Done, "{}", s.output);
    assert_eq!(s.options(), &original);
    assert_eq!(s.field(Field::Level), "8");
    s.set_field(Field::Source, path);
    assert!(matches!(
        s.details,
        Some(operations::ReportView::Lab {
            recommended: Some(_)
        })
    ));
    s.set_field(Field::Source, "other".into());
    assert!(s.details.is_none() && s.output.is_empty());
}
