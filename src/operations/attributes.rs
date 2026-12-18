use super::paths::{resolve, trusted_directory, trusted_owner};
use super::process::log_preview;
use super::{Key, Result, message, process};
use rustix::fs::{Mode, OFlags, XattrFlags, fremovexattr, fsetxattr, open};
use std::{fs, os::unix::fs::MetadataExt, path::Path};

pub fn valid_attribute_name(name: &str) -> bool {
    name.strip_prefix("user.")
        .is_some_and(|suffix| !suffix.is_empty())
        && name.len() <= 255
        && !name.chars().any(char::is_control)
}

pub(super) fn edit(path: &Path, name: &str, value: Option<&str>) -> Result<String> {
    if !valid_attribute_name(name) {
        return Err(message(Key::UserOnly).into());
    }
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    trusted_directory(
        path.parent().ok_or_else(|| path.display().to_string())?,
        false,
    )?;
    let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
    if !(meta.is_dir() || meta.is_file()) || !trusted_owner(&meta) {
        return Err(message(Key::OwnFile).into());
    }
    // Keep values out of the system-wide process argument list. Pin the
    // checked inode so a late path change cannot redirect an edit.
    let fd = open(
        &path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| e.to_string())?;
    let file = fs::File::from(fd);
    let actual = file.metadata().map_err(|e| e.to_string())?;
    if (meta.dev(), meta.ino()) != (actual.dev(), actual.ino()) || !trusted_owner(&actual) {
        return Err(message(Key::OwnFile).into());
    }
    if let Some(value) = value {
        fsetxattr(&file, name, value.as_bytes(), XattrFlags::empty())
    } else {
        fremovexattr(&file, name)
    }
    .map_err(|e| e.to_string())?;
    Ok(message(Key::Updated).into())
}
pub(super) fn read(path: &Path, name: Option<&str>) -> Result<String> {
    let path = resolve(path)?;
    // Linux limits both the name list and a single value to 64 KiB.
    let mut bytes = vec![0; 65536];
    let n = if let Some(name) = name {
        if name.is_empty() {
            return Err(message(Key::NameRequired).into());
        }
        rustix::fs::getxattr(&path, name, &mut bytes[..])
    } else {
        let n = rustix::fs::listxattr(&path, &mut bytes[..]).map_err(|e| e.to_string())?;
        for b in &mut bytes[..n] {
            if *b == 0 {
                *b = b'\n';
            }
        }
        Ok(n)
    }
    .map_err(|e: rustix::io::Errno| e.to_string())?;
    let log = log_preview(&bytes[..n.min(process::LIMIT)], n > process::LIMIT, false);
    Ok(if log.is_empty() {
        message(Key::NoOutput).into()
    } else {
        log
    })
}
