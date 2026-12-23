//! Profiles never capture source or destination paths. Recent images are opt-in.
use crate::advanced::Options;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_profile: Option<String>,
    pub profiles: BTreeMap<String, (String, Options)>,
    pub locale: Option<String>,
    pub light: bool,
    pub remember: bool,
    pub recent: Vec<String>,
}

pub(crate) fn location() -> io::Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|p| PathBuf::from(p).join(".config"))
                .filter(|p| p.is_absolute())
        })
        .ok_or_else(|| io::Error::other("XDG_CONFIG_HOME / HOME"))?;
    Ok(base.join("dwarfs-studio/library.json"))
}

pub(crate) const LIMIT: usize = 1024 * 1024;

pub(crate) fn read_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = match fs::File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)
    {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(format!(
            "{}: {}",
            path.display(),
            crate::locale::message(crate::locale::Key::ConfigRegular)
        )));
    }
    let mut bytes = Vec::new();
    file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::other(format!("{} > 1 MiB", path.display())));
    }
    Ok(Some(bytes))
}

pub(crate) fn read<T: serde::de::DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match read_bytes(path)? {
        None => Ok(T::default()),
        Some(bytes) => Ok(serde_json::from_slice(&bytes)?),
    }
}

// Lock a stable inode across the read and atomic replacement of either JSON file.
pub(crate) struct ConfigLock(fs::File, fs::File);

impl Drop for ConfigLock {
    fn drop(&mut self) {
        // A concurrent fork may keep a duplicate descriptor until exec.
        // Closing our descriptor alone would leave the next transaction locked.
        unlock(&self.0);
        unlock(&self.1);
    }
}

pub(crate) fn unlock(file: &fs::File) {
    if let Err(error) = file.unlock() {
        let _ = writeln!(io::stderr(), "DwarFS Studio lock release failed: {error}");
    }
}

pub(crate) fn lock_file(path: &Path) -> io::Result<ConfigLock> {
    // Writers are short-lived but fsync may overlap another window's startup.
    for delay in [1, 2, 4, 8, 16, 32, 64] {
        match try_lock_file(path) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(delay))
            }
            result => return result,
        }
    }
    try_lock_file(path)
}

fn try_lock_file(path: &Path) -> io::Result<ConfigLock> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("configuration path"))?;
    fs::create_dir_all(dir)?;
    // Honor both older directory-only writers and sibling-only writers.
    // Always acquire the two nonblocking locks in the same order.
    let lock = sibling_lock(path)?;
    let directory = fs::File::open(dir)?;
    directory.try_lock()?;
    Ok(ConfigLock(lock, directory))
}

pub(crate) fn sibling_lock(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(flags.bits() as i32)
        .open(path.with_extension("lock"))?;
    if !lock.metadata()?.is_file() {
        return Err(io::Error::other("configuration lock"));
    }
    lock.try_lock()?;
    Ok(lock)
}
pub(crate) fn write(path: &Path, value: &impl Serialize) -> io::Result<Vec<u8>> {
    write_if(path, value, || Ok(()))
}

pub(crate) fn write_if(
    path: &Path,
    value: &impl Serialize,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("configuration path"))?;
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::other(format!("{} > 1 MiB", path.display())));
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut file, &bytes)?;
    file.as_file().sync_all()?;
    before_commit()?;
    file.persist(path)?;
    Ok(bytes)
}
impl Library {
    pub fn language(&self) -> Option<crate::locale::Language> {
        let code = self.locale.as_deref()?;
        crate::locale::Language::ALL
            .into_iter()
            .find(|lang| lang.code() == code)
    }
    pub fn load() -> io::Result<Self> {
        read(&location()?)
    }
    pub fn edit(edit: impl FnOnce(&mut Self)) -> io::Result<Self> {
        let mut current = Self::default();
        current.update_at(&location()?, edit)?;
        Ok(current)
    }

    pub fn recording(path: String) -> io::Result<Self> {
        Self::edit(|current| {
            if current.remember && !path.is_empty() {
                current.recent.retain(|p| p != &path);
                current.recent.insert(0, path);
                current.recent.truncate(10);
            }
        })
    }

    pub fn update(&mut self, edit: impl FnOnce(&mut Self)) -> io::Result<()> {
        self.update_at(&location()?, edit)
    }

    fn update_at(&mut self, path: &Path, edit: impl FnOnce(&mut Self)) -> io::Result<()> {
        let _lock = lock_file(path)?;
        let mut current: Self = read(path)?;
        edit(&mut current);
        if !current.remember {
            current.recent.clear();
        }
        write(path, &current)?;
        *self = current;
        Ok(())
    }

    pub fn record(&mut self, path: String) -> io::Result<()> {
        if self.remember && !path.is_empty() {
            *self = Self::recording(path)?;
        }
        Ok(())
    }
}

// mountinfo escapes whitespace and backslashes as octal sequences, independently of locale.
fn unescape(path: &str) -> String {
    path.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}
fn mounts(data: &str) -> Vec<(String, String)> {
    data.lines()
        .filter_map(|line| {
            let (fields, fs) = line.split_once(" - fuse.dwarfs ")?;
            Some((
                unescape(fields.split(' ').nth(4)?),
                unescape(fs.split(' ').next()?),
            ))
        })
        .collect()
}
pub(crate) fn mount_id(data: &str, path: &str) -> Option<u64> {
    let mut ids = data.lines().filter_map(|line| {
        let (fields, _) = line.split_once(" - fuse.dwarfs ")?;
        if unescape(fields.split(' ').nth(4)?) != path {
            return None;
        }
        fields.split(' ').next()?.parse().ok()
    });
    let id = ids.next()?;
    ids.next().is_none().then_some(id)
}

pub fn mounted() -> io::Result<Vec<(String, String)>> {
    Ok(mounts(&fs::read_to_string("/proc/self/mountinfo")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_dwarfs_mounts_can_be_selected() {
        assert_eq!(
            mounts(
                "1 2 3 / /a\\040b rw - fuse.dwarfs disk ro\n1 2 3 / /other rw - fuse.sshfs x rw"
            ),
            vec![("/a b".to_string(), "disk".into())]
        );
    }
    #[test]
    fn private_profile_roundtrip() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.json");
        let mut library = Library::default();
        library
            .profiles
            .insert("backup".into(), ("5".into(), Options::default()));
        library.record("private.dwarfs".into())?;
        library.locale = Some("ru".into());
        library.light = true;
        write(&path, &library)?;
        assert_eq!(path.metadata()?.permissions().mode() & 0o077, 0);
        let saved: Library = serde_json::from_slice(&fs::read(path)?)?;
        assert!(saved.recent.is_empty());
        assert_eq!(saved.language().unwrap().code(), "ru");
        assert!(saved.light);
        let old: Library = serde_json::from_str(r#"{"remember":true}"#)?;
        assert!(old.remember && !old.light && old.language().is_none());
        assert_eq!(library.profiles, saved.profiles);
        Ok(())
    }

    #[test]
    fn mount_paths_keep_unicode_spaces() {
        assert_eq!(
            mounts("1 2 3 / /a\u{a0}b rw - fuse.dwarfs disk\u{a0}name ro"),
            vec![("/a\u{a0}b".into(), "disk\u{a0}name".into())]
        );
    }

    #[test]
    fn a_stale_theme_save_cannot_restore_revoked_history() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.json");
        let mut first = Library::default();
        first.update_at(&path, |lib| {
            lib.remember = true;
            lib.recent.push("secret.dwarfs".into());
        })?;
        let mut second: Library = read(&path)?;
        first.update_at(&path, |lib| lib.remember = false)?;
        second.update_at(&path, |lib| lib.light = true)?;
        let current: Library = read(&path)?;
        assert!(current.light && !current.remember && current.recent.is_empty());
        assert!(!second.remember && second.recent.is_empty());
        Ok(())
    }

    #[test]
    fn inherited_descriptor_cannot_keep_a_finished_transaction_locked() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("queue.json");
        let lock = lock_file(&path)?;
        let _inherited = lock.0.try_clone()?;
        assert!(lock_file(&path).is_err());
        drop(lock);
        let _new_owner = lock_file(&path)?;
        Ok(())
    }

    #[test]
    fn directory_only_and_sibling_only_writers_both_exclude_new_clients() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.json");
        let parent = fs::File::open(dir.path())?;
        parent.try_lock()?;
        assert!(lock_file(&path).is_err());
        parent.unlock()?;
        let both = lock_file(&path)?;
        assert!(parent.try_lock().is_err());
        assert!(
            fs::File::open(path.with_extension("lock"))?
                .try_lock()
                .is_err()
        );
        drop(both);
        parent.try_lock()?;
        parent.unlock()
    }

    #[test]
    fn failed_opt_out_keeps_the_ui_consistent_with_disk() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.json");
        let mut library = Library::default();
        library.update_at(&path, |lib| {
            lib.remember = true;
            lib.recent.push("one.dwarfs".into());
        })?;
        let _lock = lock_file(&path)?;
        assert!(
            library
                .update_at(&path, |lib| lib.remember = false)
                .is_err()
        );
        let current: Library = read(&path)?;
        assert!(library.remember && current.remember);
        assert_eq!(library.recent, current.recent);
        Ok(())
    }

    #[test]
    fn fifo_config_does_not_wait_for_a_writer() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("queue.json");
        rustix::fs::mkfifoat(rustix::fs::CWD, &path, rustix::fs::Mode::RUSR)?;
        assert!(read_bytes(&path).is_err());
        Ok(())
    }
}

#[test]
fn mount_selection_does_not_follow_a_replacement_at_the_same_path() {
    let old = "3 2 0:7 / /mnt/a ro - fuse.dwarfs disk ro";
    let new = "8 2 0:8 / /mnt/a ro - fuse.dwarfs disk ro";
    assert_ne!(mount_id(old, "/mnt/a"), mount_id(new, "/mnt/a"));
    assert_eq!(mount_id(&format!("{old}\n{new}"), "/mnt/a"), None);
    assert_eq!(mount_id(old, "/mnt/b"), None);
}

#[test]
fn mount_activity_matches_the_exact_id_and_respects_cancellation() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("42/fdinfo");
    fs::create_dir_all(&dir).unwrap();
    for (fd, id) in [(1, 10), (2, 10), (3, 101)] {
        fs::write(
            dir.join(fd.to_string()),
            format!("pos:\t0\nmnt_id:\t{id}\n"),
        )
        .unwrap();
    }
    let ids = [("mnt".to_string(), 10)].into_iter().collect();
    let stop = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(open_counts(root.path(), &ids, &stop).unwrap()[&10], 2);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(open_counts(root.path(), &ids, &stop).is_err());
}

// A point-in-time lower bound. Inaccessible processes and working directories
// are deliberately outside the count. The kernel still decides on unmount.
pub(crate) fn open_counts(
    root: &Path,
    ids: &BTreeMap<String, u64>,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<BTreeMap<u64, u64>, String> {
    let mut counts: BTreeMap<_, _> = ids.values().map(|&id| (id, 0)).collect();
    let check = || {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            Err(crate::locale::message(crate::locale::Key::Cancelled).to_owned())
        } else {
            Ok(())
        }
    };
    check()?;
    for process in fs::read_dir(root).map_err(|e| e.to_string())?.flatten() {
        check()?;
        if !process
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let Ok(entries) = fs::read_dir(process.path().join("fdinfo")) else {
            continue;
        };
        for entry in entries.flatten() {
            check()?;
            let mut prefix = String::new();
            if let Ok(file) = fs::File::open(entry.path())
                && file.take(512).read_to_string(&mut prefix).is_ok()
                && let Some(id) = prefix
                    .lines()
                    .find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse::<u64>().ok())
                && let Some(n) = counts.get_mut(&id)
            {
                *n += 1;
            }
        }
    }
    Ok(counts)
}
