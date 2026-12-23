use super::paths::{existing, trusted_directory, trusted_owner};
use super::process::{log_preview, read_command};
use super::{
    DWARFS, Key, PathKey, Result, Tools, Update, checked, message, paths, tool, with_path,
};
use std::{fs, os::unix::fs::MetadataExt, path::Path, sync::atomic::AtomicBool};

pub(super) fn mount(
    tools: &Tools,
    image: &Path,
    mountpoint: &Path,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let image = existing(image, false)?;
    if let Some(parent) = image.parent() {
        trusted_directory(parent, true)?;
    }
    let info = image.symlink_metadata().map_err(|e| e.to_string())?;
    if !info.is_file() || !trusted_owner(&info) || info.mode() & 0o022 != 0 {
        return Err(message(Key::ProtectedImage).into());
    }
    let flags = tools.options.mount()?;
    let mountpoint = paths::mount_directory(mountpoint)?;
    if mount_info(&mountpoint, stop)?.is_some() {
        return Err(message(Key::BusyMount).into());
    }
    if fs::read_dir(&mountpoint)
        .map_err(|e| format!("{}: {e}", message(Key::MountPoint)))?
        .next()
        .is_some()
    {
        return Err(message(Key::EmptyMount).into());
    }
    let mut cmd = tools.command(DWARFS)?;
    cmd.arg(image).arg(&mountpoint).arg("-o").arg(flags);
    let command = checked(cmd, stop, false, on_update);
    // A failed helper can still leave a filesystem mounted.
    mount_result(&mountpoint, command, mount_info(&mountpoint, stop))
}
pub(crate) fn unmount_selected(
    selected: std::collections::BTreeMap<String, u64>,
    stop: &AtomicBool,
) -> super::Report {
    batch(selected, |path, id| {
        unmount(Path::new(path), Some(id), stop, &mut |_| {})
    })
}

fn batch(
    selected: std::collections::BTreeMap<String, u64>,
    mut remove: impl FnMut(&str, u64) -> Result<String>,
) -> super::Report {
    let mut output = String::new();
    let mut partial = false;
    // Descending order unmounts nested paths before their parents.
    for (path, id) in selected.into_iter().rev() {
        let result = remove(&path, id);
        partial |= result.is_err();
        super::row(
            &mut output,
            &path,
            &result.unwrap_or_else(|e| format!("{}: {e}", message(Key::StatusFailed))),
        );
    }
    super::Report {
        output,
        details: None,
        publication: None,
        partial,
    }
}

pub(super) fn unmount(
    mountpoint: &Path,
    expected: Option<u64>,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let mountpoint = existing(mountpoint, true)?;
    if let Some(parent) = mountpoint.parent() {
        trusted_directory(parent, false)?;
    }
    // Allow removal even if the mount lacks one of the requested protections.
    if mount_info(&mountpoint, stop)?
        .as_deref()
        .and_then(dwarfs_options)
        .is_none()
    {
        return Err(message(Key::SingleMount).into());
    }
    let mut cmd = tool("/usr/bin/fusermount3");
    cmd.args(["-u", "--"]).arg(&mountpoint);
    // Check after findmnt, immediately before invoking the path-only helper.
    if let Some(id) = expected {
        let info = fs::read_to_string("/proc/self/mountinfo").map_err(|e| e.to_string())?;
        if mountpoint
            .to_str()
            .and_then(|path| crate::library::mount_id(&info, path))
            != Some(id)
        {
            return Err(message(Key::MissingMount).into());
        }
    }
    checked(cmd, stop, false, on_update)?;
    Ok(with_path(PathKey::Unmounted, &mountpoint))
}
fn dwarfs_options(info: &str) -> Option<&str> {
    let options = info.strip_prefix("fuse.dwarfs ")?;
    (!options.is_empty() && options.bytes().all(|byte| byte.is_ascii_graphic())).then_some(options)
}

fn protected(options: &str) -> bool {
    let mut flags = options.split(',');
    ["ro", "nosuid", "nodev", "noexec"]
        .iter()
        .all(|required| flags.clone().any(|flag| flag == *required))
        && !flags.any(|flag| matches!(flag, "" | "rw" | "suid" | "dev" | "exec"))
}

fn mount_result(
    path: &Path,
    command: Result<String>,
    observed: Result<Option<String>>,
) -> Result<String> {
    let (warning, details) = match observed {
        Ok(None) => {
            command?;
            return Err(message(Key::MissingMount).into());
        }
        Ok(Some(info)) => match dwarfs_options(&info) {
            Some(options) if !protected(options) => (PathKey::MountUnsafe, info),
            Some(_) if command.is_ok() => return Ok(with_path(PathKey::Mounted, path)),
            _ => (PathKey::MountUnverified, info),
        },
        Err(error) => (PathKey::MountUnverified, error),
    };
    let warning = with_path(warning, path);
    match command {
        Err(error) => Err(format!("{warning}\n{details}\n{error}")),
        Ok(_) => Err(format!("{warning}\n{details}")),
    }
}

fn mount_info(path: &Path, stop: &AtomicBool) -> Result<Option<String>> {
    let mut cmd = tool("/usr/bin/findmnt");
    cmd.args([
        "--noheadings",
        "--raw",
        "--output",
        "FSTYPE,VFS-OPTIONS",
        "--mountpoint",
    ])
    .arg(path);
    let (status, bytes, truncated) = read_command(cmd, stop, false, None, &mut |_| {})?;
    if status.success() && !truncated && !bytes.is_empty() {
        let raw = std::str::from_utf8(&bytes).map_err(|e| format!("findmnt: {e}"))?;
        Ok(Some(raw.strip_suffix('\n').unwrap_or(raw).to_owned()))
    } else if status.code() == Some(1) && !truncated && bytes.is_empty() {
        Ok(None)
    } else {
        let log = log_preview(&bytes, truncated, false);
        Err(format!("findmnt ({status}): {log}"))
    }
}

#[test]
fn success_requires_every_protection_on_a_single_dwarfs_mount() {
    let path = Path::new("/test mount");
    let verify = |info: &str| mount_result(path, Ok(String::new()), Ok(Some(info.into())));
    let safe = "fuse.dwarfs relatime,nodev,ro,noexec,nosuid";
    assert_eq!(verify(safe), Ok(with_path(PathKey::Mounted, path)));
    for (flag, replacement) in [
        ("ro", "rw"),
        ("nosuid", "suid"),
        ("nodev", "dev"),
        ("noexec", "noexec-extra"),
        ("ro", "ro,rw"),
        ("noexec", "noexec,exec"),
    ] {
        let info = safe.replace(flag, replacement);
        assert!(
            dwarfs_options(&info).is_some(),
            "unmount must remain possible"
        );
        let error = verify(&info).unwrap_err();
        assert!(error.contains(&with_path(PathKey::MountUnsafe, path)));
        assert!(error.contains(&info));
    }
    for info in [
        safe.replace("fuse.dwarfs", "fuse.sshfs"),
        format!("{safe}\n{safe}"),
        format!("{safe}\nwarning"),
        "fuse.dwarfs".into(),
    ] {
        assert!(dwarfs_options(&info).is_none());
        assert!(
            verify(&info)
                .unwrap_err()
                .contains(&with_path(PathKey::MountUnverified, path))
        );
    }
}

#[test]
fn a_helper_failure_must_not_hide_a_possible_mount() {
    let path = Path::new("/test mount");
    let command = Err("dwarfs failed".into());
    let error = mount_result(path, command, Ok(Some("fuse.dwarfs ro,nodev".into()))).unwrap_err();
    assert!(error.contains(&with_path(PathKey::MountUnsafe, path)));
    assert!(error.contains("dwarfs failed"));
    let error = mount_result(path, Ok(String::new()), Err("findmnt failed".into())).unwrap_err();
    assert!(error.contains(&with_path(PathKey::MountUnverified, path)));
    assert!(error.contains("findmnt failed"));
    assert_eq!(
        mount_result(path, Ok(String::new()), Ok(None)),
        Err(message(Key::MissingMount).into())
    );
}

#[test]
fn batch_keeps_prior_results_and_attempts_other_mounts_after_a_lookup_failure() {
    let ids = [
        ("/a".to_owned(), 1),
        ("/a/b".to_owned(), 2),
        ("/z".to_owned(), 3),
    ]
    .into_iter()
    .collect();
    let mut order = vec![];
    let report = batch(ids, |_, id| {
        order.push(id);
        if id == 2 {
            Err("lookup failed".into())
        } else {
            Ok(format!("removed {id}"))
        }
    });
    assert_eq!(order, [3, 2, 1]);
    assert!(
        report.partial
            && report.output.contains("removed 3")
            && report.output.contains("lookup failed")
            && report.output.contains("removed 1")
    );
}
