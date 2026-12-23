//! Rebuild selected directories omitted by the engine before publishing the private tree.
use super::{ImageStamp, Key, Path, Result, Tools, message};
use crate::operations::{browse, compare::Files, local_compare};
use rustix::fs::{FileType, Mode, OFlags, mkdirat, openat};
use std::{
    fs::{File, FileTimes, Permissions},
    os::{fd::AsRawFd, unix::fs::PermissionsExt},
    path::Component,
    sync::atomic::AtomicBool,
    time::SystemTime,
};

pub(super) fn restore(
    tools: &Tools,
    image: &Path,
    stamp: ImageStamp,
    data: &Path,
    stop: &AtomicBool,
) -> Result<u64> {
    let tree = browse(tools, image, stop)?;
    if tree.image_stamp != Some(stamp) {
        return Err(message(Key::ComparisonChanged).into());
    }
    let root = File::open(data).map_err(|e| e.to_string())?;
    let mut created = 0;
    tree.visit_directories(&tools.patterns, stop, |path| {
        created += ensure_directory(&root, path).map_err(|e| e.to_string())?;
        Ok(())
    })?;
    Ok(created)
}

// Never follow an extracted symlink, including at intermediate components.
fn ensure_directory(root: &File, path: &Path) -> std::io::Result<u64> {
    let mut parent = root.try_clone()?;
    let mut created = 0;
    for component in path.components() {
        let Component::Normal(name) = component else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        let open = || {
            openat(
                &parent,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
        };
        let child = match open() {
            Err(rustix::io::Errno::NOENT) => {
                let modified = parent.metadata()?.modified()?;
                mkdirat(&parent, name, Mode::RWXU)?;
                created += 1;
                parent.set_modified(modified)?;
                open()?
            }
            result => result?,
        };
        parent = child.into();
    }
    Ok(created)
}

pub(super) fn normalize(tools: &Tools, data: &Path, stop: &AtomicBool) -> Result<()> {
    let now = SystemTime::now();
    let apply = |file: File, directory: bool| -> Result<()> {
        if tools.options.private_extract {
            file.set_permissions(Permissions::from_mode(if directory {
                0o700
            } else {
                0o600
            }))
            .map_err(|e| e.to_string())?;
        }
        if tools.options.reset_times {
            file.set_times(FileTimes::new().set_accessed(now).set_modified(now))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    local_compare::walk_with_directories(
        data,
        stop,
        |_, stat, pinned| {
            if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile {
                let file = File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
                    .map_err(|e| e.to_string())?;
                apply(file, false)?;
            }
            Ok(())
        },
        |dir| {
            apply(
                dir.try_clone_to_owned().map_err(|e| e.to_string())?.into(),
                true,
            )
        },
    )
}

pub(super) fn verify(
    tools: &Tools,
    image: &Path,
    stamp: ImageStamp,
    data: &Path,
    pattern: &str,
    stop: &AtomicBool,
) -> Result<u64> {
    let mut files = Files::new()?;
    let manual;
    let patterns = if tools.patterns.is_empty() && !pattern.is_empty() {
        manual = [pattern.to_string()];
        &manual[..]
    } else {
        &tools.patterns
    };
    if files.image_matching(tools, image, patterns, stop)? != stamp {
        return Err(message(Key::ComparisonChanged).into());
    }
    files.right = true;
    local_compare::scan(data, stop, &files)?;
    check_files(&files)
}

pub(super) fn check_files(files: &Files) -> Result<u64> {
    let (total, missing, extra, changed): (u64, u64, u64, u64) = files
        .db
        .query_row(
            "SELECT count(*), count(*) FILTER(WHERE b IS NULL), count(*) FILTER(WHERE a IS NULL),
                    count(*) FILTER(WHERE a != b) FROM files",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|e| e.to_string())?;
    if missing + extra + changed > 0 {
        return Err(format!(
            "{}\n{} {missing}\n{} {extra}\n{} {changed}",
            message(Key::DiffFound),
            message(Key::ExtractMissing),
            message(Key::ExtractExtra),
            message(Key::DiffModified)
        ));
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restoring_a_directory_cannot_escape_through_a_link_or_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        std::fs::create_dir(&data).unwrap();
        std::os::unix::fs::symlink("..", data.join("escape")).unwrap();
        let root = File::open(&data).unwrap();
        for path in ["escape/new", "../new", "/new"] {
            assert!(ensure_directory(&root, Path::new(path)).is_err());
        }
        assert!(!tmp.path().join("new").exists());
    }
}
