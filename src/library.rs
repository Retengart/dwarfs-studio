//! Profiles never capture source or destination paths. Recent images are opt-in.
use crate::advanced::Options;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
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

pub(crate) fn read<T: serde::de::DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    let file = match fs::File::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        result => result?,
    };
    if file.metadata()?.len() > 1024 * 1024 {
        return Err(io::Error::other(format!("{} > 1 MiB", path.display())));
    }
    Ok(serde_json::from_reader(std::io::BufReader::new(
        file.take(1024 * 1024),
    ))?)
}
pub(crate) fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("configuration path"))?;
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > 1024 * 1024 {
        return Err(io::Error::other(format!("{} > 1 MiB", path.display())));
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut file, &bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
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
    pub fn save(&self) -> io::Result<()> {
        write(&location()?, self)
    }
    pub fn record(&mut self, path: String) -> io::Result<()> {
        if self.remember && !path.is_empty() {
            self.recent.retain(|p| p != &path);
            self.recent.insert(0, path);
            self.recent.truncate(10);
            self.save()?;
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
                unescape(fields.split_whitespace().nth(4)?),
                unescape(fs.split_whitespace().next()?),
            ))
        })
        .collect()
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
}
