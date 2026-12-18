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
    if mount_type(&mountpoint, stop)?.is_some() {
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
    checked(cmd, stop, false, on_update)?;
    if mount_type(&mountpoint, stop)?.as_deref() != Some("fuse.dwarfs") {
        return Err(message(Key::MissingMount).into());
    }
    Ok(with_path(PathKey::Mounted, &mountpoint))
}
pub(super) fn unmount(
    mountpoint: &Path,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let mountpoint = existing(mountpoint, true)?;
    if let Some(parent) = mountpoint.parent() {
        trusted_directory(parent, false)?;
    }
    if mount_type(&mountpoint, stop)?.as_deref() != Some("fuse.dwarfs") {
        return Err(message(Key::SingleMount).into());
    }
    let mut cmd = tool("/usr/bin/fusermount3");
    cmd.args(["-u", "--"]).arg(&mountpoint);
    checked(cmd, stop, false, on_update)?;
    Ok(with_path(PathKey::Unmounted, &mountpoint))
}
fn mount_type(path: &Path, stop: &AtomicBool) -> Result<Option<String>> {
    let mut cmd = tool("/usr/bin/findmnt");
    cmd.args([
        "--noheadings",
        "--raw",
        "--output",
        "FSTYPE",
        "--mountpoint",
    ])
    .arg(path);
    let (status, bytes, truncated) = read_command(cmd, stop, false, None, &mut |_| {})?;
    let log = log_preview(&bytes, truncated, false);
    if status.success() {
        Ok(Some(log))
    } else if status.code() == Some(1) && log.is_empty() {
        Ok(None)
    } else {
        Err(format!("findmnt ({status}): {log}"))
    }
}
