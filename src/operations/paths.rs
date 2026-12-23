//! Destination validation and atomic, no-replace publication.
use super::Result;
use crate::locale::{Key, PathKey};
use crate::locale::{message, with_path};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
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

pub(crate) fn batch_output(source: &Path, directory: &Path) -> Result<PathBuf> {
    trusted_directory(source, false)?;
    let mut name = source
        .file_name()
        .ok_or_else(|| message(Key::OutsideSource).to_owned())?
        .to_owned();
    name.push(".dwarfs");
    let output = destination(&directory.join(name))?;
    if output.starts_with(resolve(source)?) {
        return Err(message(Key::OutsideSource).into());
    }
    Ok(output)
}

pub(crate) fn batch_image(image: &Path) -> Result<PathBuf> {
    existing(image, false)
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

// Some filesystems accept chmod but report a wider, mount-wide mode.
fn verify_private(metadata: fs::Metadata, mode: u32) -> Result<()> {
    if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o777 != mode {
        return Err(message(Key::PrivateMode).into());
    }
    Ok(())
}

pub(super) fn cache_directory() -> Result<PathBuf> {
    // /tmp is often tmpfs. Prefer the user's cache filesystem for spill data.
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|p| p.join(".cache")))
        .ok_or_else(|| "XDG_CACHE_HOME".to_owned())?;
    Ok(cache)
}

fn prepare_cache(cache: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    // Validate from the root before creating each missing component.
    for dir in cache.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let metadata = match dir.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match fs::DirBuilder::new().mode(0o700).create(dir) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.to_string()),
                }
                dir.symlink_metadata().map_err(|e| e.to_string())?
            }
            Err(e) => return Err(e.to_string()),
        };
        check_directory(dir, &metadata, dir != cache)?;
    }
    Ok(())
}

pub(crate) fn temporary_sort_file() -> Result<fs::File> {
    let cache = cache_directory()?;
    prepare_cache(&cache)?;
    let dir = staging(&cache.join("sort"))?;
    let file = tempfile::tempfile_in(dir.path()).map_err(|e| e.to_string())?;
    dir.close().map_err(|e| e.to_string())?;
    Ok(file)
}

pub(crate) fn temporary_index() -> Result<rusqlite::Connection> {
    let cache = cache_directory()?;
    prepare_cache(&cache)?;
    let dir = staging(&cache.join("index"))?;
    let path = dir.path().join("index.sqlite");
    private_file(&path)?;
    let db = rusqlite::Connection::open(&path).map_err(|e| e.to_string())?;
    // Private scratch data, never recovered or reused after an error.
    db.execute_batch("PRAGMA page_size=4096; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
                      PRAGMA max_page_count=1048576; PRAGMA cache_size=-4096; PRAGMA temp_store=MEMORY;")
        .map_err(|e| e.to_string())?;
    dir.close().map_err(|e| e.to_string())?;
    Ok(db)
}

pub(super) fn staging(output: &Path) -> Result<tempfile::TempDir> {
    let parent = output
        .parent()
        .ok_or_else(|| message(Key::MissingParent).to_owned())?;
    let stage = tempfile::Builder::new()
        .prefix(".dwarfs-gui-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .map_err(|e| format!("{}: {e}", with_path(PathKey::Staging, parent)))?;
    verify_private(
        stage.path().symlink_metadata().map_err(|e| e.to_string())?,
        0o700,
    )?;
    Ok(stage)
}

pub(super) fn private_file(path: &Path) -> Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = fs::File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    verify_private(file.metadata().map_err(|e| e.to_string())?, 0o600)?;
    Ok(file)
}

pub(super) fn publish(staged: &Path, output: &Path, stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    let metadata = staged.symlink_metadata().map_err(|e| e.to_string())?;
    if metadata.is_file() {
        // Only a new, unshared regular file may have its permissions changed.
        if metadata.nlink() != 1 || metadata.uid() != rustix::process::geteuid().as_raw() {
            return Err(message(Key::InvalidOutput).into());
        }
        fs::set_permissions(staged, fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        verify_private(staged.symlink_metadata().map_err(|e| e.to_string())?, 0o600)?;
    } else if !metadata.is_dir() {
        return Err(message(Key::InvalidOutput).into());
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
        check_directory(ancestor, &metadata, allow_sticky_leaf || ancestor != path)?;
    }
    Ok(())
}

fn check_directory(path: &Path, metadata: &fs::Metadata, allow_sticky: bool) -> Result<()> {
    let sticky = metadata.mode() & 0o1000 != 0 && allow_sticky;
    let writable_by_others = metadata.mode() & 0o022 != 0;
    if !metadata.is_dir() || !trusted_owner(metadata) || (writable_by_others && !sticky) {
        return Err(with_path(PathKey::UnsafeDirectory, path));
    }
    Ok(())
}

#[test]
fn cache_creation_cannot_cross_a_symlink_before_refusing_it() {
    let root = tempfile::tempdir().unwrap();
    let alias = root.path().join("alias");
    std::os::unix::fs::symlink(root.path(), &alias).unwrap();
    assert!(prepare_cache(&alias.join("unwanted")).is_err());
    assert!(!root.path().join("unwanted").exists());
    let nested = root.path().join("trusted/cache");
    prepare_cache(&nested).unwrap();
    assert_eq!(nested.metadata().unwrap().mode() & 0o777, 0o700);
}

pub(super) fn trusted_owner(metadata: &fs::Metadata) -> bool {
    metadata.uid() == 0 || metadata.uid() == rustix::process::geteuid().as_raw()
}

pub(super) fn mount_directory(path: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let path = if path.try_exists().map_err(|e| e.to_string())? {
        existing(path, true)?
    } else {
        destination(path)?
    };
    if let Some(parent) = path.parent() {
        trusted_directory(parent, false)?;
    }
    if !path.try_exists().map_err(|e| e.to_string())? {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    trusted_directory(&path, false)?;
    Ok(path)
}

#[test]
fn mount_creation_is_private_and_never_follows_a_dangling_link() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mount");
    assert_eq!(mount_directory(&path).unwrap(), path);
    assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o700);
    assert_eq!(mount_directory(&path).unwrap(), path);
    let link = dir.path().join("dangling");
    std::os::unix::fs::symlink(dir.path().join("unexpected"), &link).unwrap();
    assert!(mount_directory(&link).is_err());
    assert!(!dir.path().join("unexpected").exists());
}

#[test]
fn private_staging_and_publication_do_not_inherit_public_permissions() -> Result<()> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = dir.path().join("image");
    let stage = staging(&output)?;
    let permissions = |path: &Path| path.metadata().unwrap().mode() & 0o777;
    assert_eq!(permissions(stage.path()), 0o700);
    let src = stage.path().join("staged");
    private_file(&src)?;
    assert_eq!(permissions(&src), 0o600);
    assert!(private_file(&src).is_err());
    fs::write(&src, b"content").map_err(|e| e.to_string())?;
    fs::set_permissions(&src, fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    assert!(verify_private(src.metadata().unwrap(), 0o600).is_err());
    publish(&src, &output, &AtomicBool::new(false))?;
    assert_eq!(permissions(&output), 0o600);
    Ok(())
}

#[test]
fn mount_masks_must_not_make_staging_contents_public() {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(verify_private(dir.path().metadata().unwrap(), 0o700).is_err());
}
