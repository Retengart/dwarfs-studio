//! Check a plain SHA-256 list. The list supplies lookup keys, never paths to open.
use super::{ImageStamp, Key, Path, Result, directory, message, row};
use crate::operations::{Report, compare::Files, local_compare};
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
use std::{
    ffi::OsStr,
    fs::File,
    io::{BufRead, BufReader, Read},
    os::unix::ffi::OsStrExt,
    sync::atomic::{AtomicBool, Ordering},
};

fn invalid() -> String {
    message(Key::ManifestInvalid).to_owned()
}

fn parse(line: &[u8]) -> Result<(&Path, [u8; 32])> {
    if line.len() < 67 || !matches!(&line[64..66], b"  " | b" *") || line.contains(&0) {
        return Err(invalid());
    }
    let mut digest = [0; 32];
    for (byte, pair) in digest.iter_mut().zip(line[..64].as_chunks::<2>().0) {
        let digit = |n: u8| (n as char).to_digit(16).ok_or_else(invalid);
        *byte = ((digit(pair[0])? << 4) + digit(pair[1])?) as u8;
    }
    let name = &line[66..];
    let path = Path::new(OsStr::from_bytes(name.strip_prefix(b"./").unwrap_or(name)));
    Ok((path, digest))
}

pub(crate) fn verify_manifest(list: &Path, root: &Path, stop: &AtomicBool) -> Result<Report> {
    let pinned = openat2(
        CWD,
        list,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .map_err(|e| e.to_string())?;
    let pinned = File::from(pinned);
    let meta = pinned.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(invalid());
    }
    let stamp = ImageStamp::from_metadata(&meta);
    use std::os::fd::AsRawFd;
    let file =
        File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd())).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file.take(meta.len()));
    let mut files = Files::new()?;
    let mut line = Vec::new();
    let mut remaining = meta.len();
    while remaining > 0 {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        line.clear();
        let size = reader
            .by_ref()
            .take(1_048_577)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if size == 0 || size > 1_048_576 {
            return Err(invalid());
        }
        remaining -= size as u64;
        let (path, hash) = parse(line.strip_suffix(b"\n").unwrap_or(&line))?;
        files.insert_sized(path, hash, None)?;
    }
    files.right = true;
    local_compare::walk_selected(
        root,
        stop,
        |path| {
            // BLOB keys below this directory are in [path + '/', path + '0').
            files
                .db
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM files WHERE path >= CAST(?1 || '/' AS BLOB)
                     AND path < CAST(?1 || '0' AS BLOB))",
                )
                .and_then(|mut s| s.query_row([path.as_os_str().as_bytes()], |row| row.get(0)))
                .map_err(|e| e.to_string())
        },
        |path, _| {
            files
                .db
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM files WHERE path=?1)")
                .and_then(|mut s| s.query_row([path.as_os_str().as_bytes()], |row| row.get(0)))
                .map_err(|e| e.to_string())
        },
        |path, hash, size| files.insert_sized(path, hash, Some(size)),
    )?;
    stamp.verify(list)?;
    let count = directory::check_files(&files)?;
    let mut output = message(Key::VerifyManifest).to_string();
    row(&mut output, message(Key::DiffSame), &count.to_string());
    Ok(Report {
        output,
        publication: None,
        details: None,
        partial: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn skip_unlisted_inaccessible_subtrees_without_accepting_linked_ancestors() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let list = root.join("list");
        let blocked = root.join("dir");
        fs::create_dir(&blocked).unwrap();
        fs::create_dir_all(root.join("dir2/sub")).unwrap();
        fs::write(root.join("dir2/sub/item"), "abc").unwrap();
        symlink("dir2", root.join("alias")).unwrap();
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
        let verify = |path| {
            fs::write(
                &list,
                format!("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  {path}"),
            )
            .unwrap();
            verify_manifest(&list, root, &false.into())
        };
        assert!(verify("dir2/sub/item").is_ok());
        assert!(verify("dir/item").is_err());
        assert!(verify("alias/sub/item").is_err());
    }
    #[test]
    fn verify_only_listed_files_and_reject_missing_links_traversal_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("list");
        let file = dir.path().join("a b");
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let verify = |text: &str| {
            fs::write(&list, text).unwrap();
            verify_manifest(&list, dir.path(), &false.into())
        };
        fs::write(&file, "abc").unwrap();
        fs::write(dir.path().join("other"), "ignore").unwrap();
        let valid = format!("{digest}  a b\n");
        assert!(verify(&valid).is_ok());
        assert!(verify(&format!("{digest} *./a b")).is_ok());
        for text in [
            String::new(),
            valid.repeat(2),
            format!("{digest}  ../a b"),
            format!("{digest}  /a b"),
            format!("{digest}  missing"),
            format!("{digest}  a b\ngarbage"),
        ] {
            assert!(verify(&text).is_err());
        }
        fs::write(&file, "abd").unwrap();
        assert!(verify(&valid).is_err());
        fs::remove_file(&file).unwrap();
        fs::write(dir.path().join("target"), "abc").unwrap();
        std::os::unix::fs::symlink("target", &file).unwrap();
        assert!(verify(&valid).is_err());
        assert!(verify_manifest(&list, dir.path(), &true.into()).is_err());
    }
}
