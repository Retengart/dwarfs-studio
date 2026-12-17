use super::*;
use std::os::unix::fs::PermissionsExt;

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
