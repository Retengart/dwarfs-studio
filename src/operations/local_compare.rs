//! Strict content scan. A read error must never look like a removed file.
use super::{
    Key, Result,
    compare::{Files, hash},
    message,
};
use rustix::fs::{CWD, Dir, FileType, Mode, OFlags, ResolveFlags, Stat, fstat, openat, openat2};
use std::{
    ffi::OsStr,
    fs::File,
    io::Read,
    os::{fd::AsRawFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn scan(root: &Path, stop: &AtomicBool, files: &Files) -> Result<()> {
    walk(root, stop, |path, digest, size| {
        files.insert_sized(path, digest, Some(size))
    })
}

fn changed(path: &Path) -> String {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    format!("{}: {}", path.display(), message(Key::ComparisonChanged))
}

fn stable(before: &Stat, after: &Stat) -> bool {
    before.st_size == after.st_size
        && before.st_mtime == after.st_mtime
        && before.st_mtime_nsec == after.st_mtime_nsec
        && before.st_ctime == after.st_ctime
        && before.st_ctime_nsec == after.st_ctime_nsec
}

fn walk(
    root: &Path,
    stop: &AtomicBool,
    record: impl FnMut(&Path, [u8; 32], u64) -> Result<()>,
) -> Result<()> {
    walk_selected(root, stop, |_| Ok(true), |_, _| Ok(true), record)
}

pub(super) fn walk_selected(
    root: &Path,
    stop: &AtomicBool,
    descend: impl FnMut(&Path) -> Result<bool>,
    mut include: impl FnMut(&Path, &Stat) -> Result<bool>,
    mut record: impl FnMut(&Path, [u8; 32], u64) -> Result<()>,
) -> Result<()> {
    let visit = |path: &Path, stat: &Stat, pinned: &std::os::fd::OwnedFd| {
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile || !include(path, stat)? {
            return Ok(());
        }

        let file = File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        // Read one byte beyond the expected size to detect a growing or virtual file.
        let size = u64::try_from(stat.st_size).map_err(|_| changed(path))?;
        let mut reader = file.take(size + 1);
        let digest = hash(&mut reader, stop).map_err(|error| {
            if stop.load(Ordering::Relaxed) {
                error
            } else {
                format!("{}: {error}", path.display())
            }
        })?;
        if reader.limit() != 1
            || !stable(
                stat,
                &fstat(pinned).map_err(|e| format!("{}: {e}", path.display()))?,
            )
        {
            return Err(changed(path));
        }
        record(path, digest, size)
    };
    walk_with_directories(root, stop, descend, visit, |_, _| Ok(()), |_, _| Ok(()))
}

pub(super) fn walk_entries(
    root: &Path,
    stop: &AtomicBool,
    visit: impl FnMut(&Path, &Stat, &std::os::fd::OwnedFd) -> Result<()>,
) -> Result<()> {
    walk_with_directories(
        root,
        stop,
        |_| Ok(true),
        visit,
        |_, _| Ok(()),
        |_, _| Ok(()),
    )
}

pub(super) fn walk_with_directories(
    root: &Path,
    stop: &AtomicBool,
    mut descend: impl FnMut(&Path) -> Result<bool>,
    mut visit: impl FnMut(&Path, &Stat, &std::os::fd::OwnedFd) -> Result<()>,
    mut prepare: impl FnMut(&std::os::fd::OwnedFd, u32) -> Result<()>,
    mut finish: impl FnMut(std::os::fd::BorrowedFd<'_>, u32) -> Result<()>,
) -> Result<()> {
    let root = openat2(
        CWD,
        root,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .map_err(|e| format!("{}: {e}", root.display()))?;
    let mut enter = |pinned, mode, path: &Path| {
        prepare(&pinned, mode)?;
        let child = openat(
            pinned,
            ".",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = Dir::new(child).map_err(|e| e.to_string())?;
        Ok::<_, String>((dir.stat().map_err(|e| e.to_string())?, dir, mode))
    };
    let mode = fstat(&root).map_err(|e| e.to_string())?.st_mode;
    let mut stack = vec![enter(root, mode, Path::new("."))?];
    let mut path = PathBuf::new();
    while let Some((before, dir, mode)) = stack.last_mut() {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        let Some(entry) = dir.next() else {
            if !stable(before, &dir.stat().map_err(|e| e.to_string())?) {
                return Err(changed(&path));
            }
            finish(dir.fd().map_err(|e| e.to_string())?, *mode)?;
            stack.pop();
            path.pop();
            continue;
        };
        let entry = entry.map_err(|e| format!("{}: {e}", path.display()))?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        path.push(OsStr::from_bytes(name.to_bytes()));
        let error = |e: rustix::io::Errno| format!("{}: {e}", path.display());
        // Classify the pinned object, never open a possibly replaced pathname for reading.
        let pinned = openat(
            dir.fd().map_err(error)?,
            name,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(error)?;
        let stat = fstat(&pinned).map_err(error)?;
        visit(&path, &stat, &pinned)?;
        if FileType::from_raw_mode(stat.st_mode) == FileType::Directory && descend(&path)? {
            if stack
                .iter()
                .any(|(s, _, _)| s.st_dev == stat.st_dev && s.st_ino == stat.st_ino)
            {
                return Err(changed(&path));
            }
            stack.push(enter(pinned, stat.st_mode, &path)?);
            continue;
        }
        path.pop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::{fs::symlink, net::UnixListener},
    };

    #[test]
    fn only_regular_files_are_hashed_including_each_hard_link_path() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("tree");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/данные"), b"abc").unwrap();
        fs::hard_link(root.join("sub/данные"), root.join("alias")).unwrap();
        fs::write(tmp.path().join("outside"), b"secret").unwrap();
        symlink(tmp.path(), root.join("parent")).unwrap();
        symlink(tmp.path().join("outside"), root.join("link")).unwrap();
        let _socket = UnixListener::bind(root.join("socket")).unwrap();
        let mut paths = Vec::new();
        walk(&root, &AtomicBool::new(false), |path, digest, size| {
            assert_eq!(size, 3);
            assert_eq!(digest, hash(&b"abc"[..], &AtomicBool::new(false))?);
            paths.push(path.to_owned());
            Ok(())
        })
        .unwrap();
        paths.sort();
        assert_eq!(paths, [Path::new("alias"), Path::new("sub/данные")]);
    }

    #[test]
    fn directory_changes_invalidate_an_otherwise_complete_result() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), b"a").unwrap();
        let result = walk(tmp.path(), &AtomicBool::new(false), |_, _, _| {
            File::open(tmp.path())
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH)
                .unwrap();
            Ok(())
        });
        assert_eq!(result.unwrap_err(), changed(Path::new("")));
    }

    #[test]
    fn reject_linked_ancestors_and_incomplete_scans() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("tree");
        fs::create_dir_all(root.join("sub")).unwrap();
        symlink(&root, tmp.path().join("alias")).unwrap();
        let stop = AtomicBool::new(false);
        assert!(walk(&tmp.path().join("alias/sub"), &stop, |_, _, _| Ok(())).is_err());
        fs::write(root.join("a"), b"a").unwrap();
        fs::write(root.join("b"), b"b").unwrap();
        let result = walk(&root, &stop, |_, _, _| {
            stop.store(true, Ordering::Relaxed);
            Ok(())
        });
        assert_eq!(result.unwrap_err(), message(Key::Cancelled));
    }
}
