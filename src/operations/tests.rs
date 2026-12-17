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
