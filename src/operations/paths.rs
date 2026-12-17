//! Destination validation and atomic, no-replace publication.
use super::Result;
use crate::locale::{Key, PathKey};
use crate::locale::{message, with_path};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn resolve(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn existing(path: &Path, directory: bool) -> Result<PathBuf> {
    let path = resolve(path)?;
    let metadata = path
        .metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !(if directory {
        metadata.is_dir()
    } else {
        metadata.is_file()
    }) {
        return Err(with_path(
            if directory {
                PathKey::ChooseFolder
            } else {
                PathKey::ChooseFile
            },
            &path,
        ));
    }
    Ok(path)
}

pub(super) fn destination(path: &Path) -> Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| message(Key::DestinationRequired).to_owned())?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = existing(parent, true)?.join(name);
    if let Some(parent) = path.parent() {
        trusted_directory(parent, true)?;
    }
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(_) => Err(with_path(PathKey::Exists, &path)),
    }
}

pub(super) fn staging(output: &Path) -> Result<tempfile::TempDir> {
    let parent = output
        .parent()
        .ok_or_else(|| message(Key::MissingParent).to_owned())?;
    tempfile::Builder::new()
        .prefix(".dwarfs-gui-")
        .tempdir_in(parent)
        .map_err(|e| format!("{}: {e}", with_path(PathKey::Staging, parent)))
}

pub(super) fn publish(staged: &Path, output: &Path, stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    renameat_with(CWD, staged, CWD, output, RenameFlags::NOREPLACE)
        .map_err(|e| format!("{}: {e}", with_path(PathKey::Publishing, output)))
}

// Reject ancestor directories that another UID can swap while the CLI opens a path by name.
pub(super) fn trusted_directory(path: &Path, allow_sticky_leaf: bool) -> Result<()> {
    let ancestors: Vec<_> = path.ancestors().collect();
    for ancestor in ancestors.into_iter().rev() {
        let metadata = ancestor
            .symlink_metadata()
            .map_err(|e| format!("{}: {e}", ancestor.display()))?;
        let sticky = metadata.mode() & 0o1000 != 0 && (allow_sticky_leaf || ancestor != path);
        let writable_by_others = metadata.mode() & 0o022 != 0;
        if !metadata.is_dir() || !trusted_owner(&metadata) || (writable_by_others && !sticky) {
            return Err(with_path(PathKey::UnsafeDirectory, ancestor));
        }
    }
    Ok(())
}

pub(super) fn trusted_owner(metadata: &fs::Metadata) -> bool {
    metadata.uid() == 0 || metadata.uid() == rustix::process::geteuid().as_raw()
}
