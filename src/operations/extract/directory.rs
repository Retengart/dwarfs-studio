//! Rebuild selected directories omitted by the engine before publishing the private tree.
use super::{ImageStamp, Key, Path, Result, Tools, message};
use crate::operations::{browse, compare::Files, local_compare};
use rustix::fs::{FileType, Mode, OFlags, mkdirat, openat};
use std::{
    fs::{File, FileTimes, Permissions},
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::PermissionsExt,
    },
    path::Component,
    sync::atomic::AtomicBool,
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
        created += ensure_directory(&root, path, tools.options.private_extract)
            .map_err(|e| e.to_string())?;
        Ok(())
    })?;
    Ok(created)
}

// Never follow an extracted symlink, including at intermediate components.
fn ensure_directory(root: &File, path: &Path, private: bool) -> std::io::Result<u64> {
    let mut parent = root.try_clone()?;
    let mut created = 0;
    for component in path.components() {
        let Component::Normal(name) = component else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        let open = || {
            let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            if !private {
                return openat(&parent, name, flags | OFlags::RDONLY, Mode::empty());
            }
            // The engine can leave a search-only directory. Pin it without
            // read access and apply the requested owner mode before traversal.
            let pinned = openat(&parent, name, flags | OFlags::PATH, Mode::empty())?;
            if rustix::fs::fstat(&pinned)?.st_mode & 0o700 != 0o700 {
                let path = format!("/proc/self/fd/{}", pinned.as_raw_fd());
                rustix::fs::chmodat(
                    rustix::fs::CWD,
                    path,
                    Mode::RWXU,
                    rustix::fs::AtFlags::empty(),
                )?;
            }
            openat(pinned, ".", flags | OFlags::RDONLY, Mode::empty())
        };
        let child = match open() {
            Err(rustix::io::Errno::NOENT) => {
                let metadata = parent.metadata()?;
                let times = FileTimes::new()
                    .set_accessed(metadata.accessed()?)
                    .set_modified(metadata.modified()?);
                let mode = metadata.permissions().mode();
                let widen = mode & 0o300 != 0o300;
                if widen {
                    parent.set_permissions(Permissions::from_mode(mode | 0o300))?;
                }
                // Defer both errors until the pinned parent has its original mode back.
                let result = mkdirat(&parent, name, Mode::RWXU).and_then(|()| open());
                let reset = parent.set_times(times);
                if widen {
                    parent.set_permissions(metadata.permissions())?;
                }
                reset?;
                created += 1;
                result?
            }
            result => result?,
        };
        parent = child.into();
    }
    Ok(created)
}

fn verify_private(fd: impl AsFd, mode: u32) -> Result<()> {
    let stat = rustix::fs::fstat(fd).map_err(|e| e.to_string())?;
    if stat.st_uid != rustix::process::geteuid().as_raw() || stat.st_mode & 0o7777 != mode {
        return Err(message(Key::PrivateMode).into());
    }
    Ok(())
}

pub(super) fn normalize(private: bool, reset: bool, data: &Path, stop: &AtomicBool) -> Result<()> {
    use rustix::fs::{AtFlags, CWD, Timespec, Timestamps, UTIME_NOW, utimensat};
    let now = Timespec {
        tv_sec: 0,
        tv_nsec: UTIME_NOW,
    };
    let times = Timestamps {
        last_access: now,
        last_modification: now,
    };
    local_compare::walk_with_directories(
        data,
        stop,
        |_| Ok(true),
        |_, stat, pinned| {
            if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
                return Ok(());
            }
            // The pinned regular file can have mode 000. Neither metadata operation
            // requires opening it for reading or resolving its extracted name again.
            let path = format!("/proc/self/fd/{}", pinned.as_raw_fd());
            if private {
                std::fs::set_permissions(&path, Permissions::from_mode(0o600))
                    .map_err(|e| e.to_string())?;
                verify_private(pinned, 0o600)?;
            }
            if reset {
                utimensat(CWD, &path, &times, AtFlags::empty()).map_err(|e| e.to_string())?;
            }
            Ok(())
        },
        |pinned, mode| {
            if private || mode & 0o500 != 0o500 {
                let path = format!("/proc/self/fd/{}", pinned.as_raw_fd());
                let access = if private { 0o700 } else { mode | 0o500 };
                std::fs::set_permissions(path, Permissions::from_mode(access))
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        },
        |dir, mode| {
            if reset {
                rustix::fs::futimens(dir, &times).map_err(|e| e.to_string())?;
            }
            if private {
                verify_private(dir, 0o700)?;
            } else if mode & 0o500 != 0o500 {
                rustix::fs::fchmod(dir, Mode::from_raw_mode(mode)).map_err(|e| e.to_string())?;
            }
            Ok(())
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
    use std::{fs, time::UNIX_EPOCH};

    #[test]
    fn restoring_empty_children_preserves_read_only_parent_mode_and_times() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("readonly");
        fs::create_dir(&parent).unwrap();
        let dir = File::open(&parent).unwrap();
        dir.set_times(
            FileTimes::new()
                .set_accessed(UNIX_EPOCH)
                .set_modified(UNIX_EPOCH),
        )
        .unwrap();
        dir.set_permissions(Permissions::from_mode(0o555)).unwrap();
        let root = File::open(tmp.path()).unwrap();
        assert_eq!(
            ensure_directory(&root, Path::new("readonly/empty"), false).unwrap(),
            1
        );
        assert!(parent.join("empty").is_dir());
        let meta = dir.metadata().unwrap();
        dir.set_permissions(Permissions::from_mode(0o700)).unwrap();
        assert_eq!(meta.permissions().mode() & 0o7777, 0o555);
        assert_eq!(meta.accessed().unwrap(), UNIX_EPOCH);
        assert_eq!(meta.modified().unwrap(), UNIX_EPOCH);
    }

    #[test]
    fn metadata_options_handle_unreadable_entries_without_changing_link_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let nested = data.join("folder");
        fs::create_dir_all(&nested).unwrap();
        let outside = tmp.path().join("outside");
        fs::write(&outside, "untouched").unwrap();
        fs::set_permissions(&outside, Permissions::from_mode(0o644)).unwrap();
        File::open(&outside)
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        std::os::unix::fs::symlink(&outside, nested.join("link")).unwrap();
        let item = nested.join("item");
        fs::write(&item, "data").unwrap();
        let file = File::open(item).unwrap();
        let dir = File::open(&nested).unwrap();
        for private in [false, true] {
            for entry in [&file, &dir] {
                entry.set_modified(UNIX_EPOCH).unwrap();
                entry
                    .set_permissions(Permissions::from_mode(0o000))
                    .unwrap();
            }
            assert!(verify_private(&file, 0o600).is_err());
            assert!(verify_private(&dir, 0o700).is_err());
            normalize(private, true, &data, &false.into()).unwrap();
            for (entry, expected) in [(&file, 0o600), (&dir, 0o700)] {
                let meta = entry.metadata().unwrap();
                assert_eq!(
                    meta.permissions().mode() & 0o7777,
                    if private { expected } else { 0 }
                );
                assert!(meta.modified().unwrap() > UNIX_EPOCH);
            }
            let meta = outside.metadata().unwrap();
            assert_eq!(meta.permissions().mode() & 0o7777, 0o644);
            assert_eq!(meta.modified().unwrap(), UNIX_EPOCH);
        }
    }
    #[test]
    fn restoring_a_directory_cannot_escape_through_a_link_or_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        std::fs::create_dir(&data).unwrap();
        std::os::unix::fs::symlink("..", data.join("escape")).unwrap();
        let root = File::open(&data).unwrap();
        for path in ["escape/new", "../new", "/new"] {
            for private in [false, true] {
                assert!(ensure_directory(&root, Path::new(path), private).is_err());
            }
        }
        assert!(!tmp.path().join("new").exists());
    }
}
