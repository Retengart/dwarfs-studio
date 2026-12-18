//! Shared settings for command previews, saved profiles and actual operations.
#[cfg(test)]
mod integration;
use crate::locale::{Key, message};
use std::{path::Path, process::Command};

pub const CHECKSUMS: &[&str] = &["sha256", "sha384", "sha512", "sha3-256", "sha3-512"];
pub const CODECS: &[&str] = &["auto", "zstd", "lzma", "lz4", "lz4hc", "brotli", "null"];
pub const FORMATS: &[&str] = &["—", "pax", "gnutar", "zip", "7zip"];

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub privacy: bool,
    pub recompress: bool,
    pub archive: String,
    pub checksum: String,
    pub codec: String,
    pub workers: String,
    pub memory: String,
    pub cache: String,
    pub readahead: String,
    pub bits: String,
    pub filters: String,
    pub owner: String,
    pub group: String,
    pub timestamp: String,
    pub input_list: String,
    pub header: String,
    pub categories: String,
    pub file_hash: String,
    pub order: String,
    pub resolution: String,
    pub offset: String,
    pub disk_writers: String,
    pub archive_filter: String,
    pub archive_level: String,
    pub remove_header: bool,
    pub keep_times: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            privacy: true,
            recompress: false,
            archive: String::new(),
            checksum: CHECKSUMS[0].into(),
            codec: CODECS[0].into(),
            workers: String::new(),
            memory: String::new(),
            cache: String::new(),
            readahead: String::new(),
            bits: String::new(),
            filters: String::new(),
            owner: String::new(),
            group: String::new(),
            timestamp: String::new(),
            input_list: String::new(),
            header: String::new(),
            categories: String::new(),
            file_hash: String::new(),
            order: String::new(),
            resolution: String::new(),
            offset: String::new(),
            disk_writers: String::new(),
            archive_filter: String::new(),
            archive_level: String::new(),
            remove_header: false,
            keep_times: false,
        }
    }
}

type Result<T> = std::result::Result<T, String>;
fn number(value: &str, name: &str, min: u64, max: u64) -> Result<Option<u64>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    value
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .map(Some)
        .ok_or_else(|| format!("{name}: {min}–{max}"))
}

fn choice(cmd: &mut Command, name: &str, value: &str, choices: &[&str]) -> Result<()> {
    if !value.is_empty() {
        if !choices.contains(&value) {
            return Err(format!("{name}: {}", choices.join(", ")));
        }
        cmd.arg(name).arg(value);
    }
    Ok(())
}
impl Options {
    pub fn profile(&self) -> Self {
        Self {
            input_list: String::new(),
            header: String::new(),
            ..self.clone()
        }
    }

    // Previews display the list path. At execution, pass only checked relative names
    // through stdin so replacing the original list cannot bypass validation.
    pub(crate) fn input_files(
        &self,
        cmd: &mut Command,
        input: Option<(&Path, &std::sync::atomic::AtomicBool)>,
    ) -> Result<()> {
        use std::io::{BufRead, BufReader, Read, Seek, Write};
        if self.recompress {
            return Ok(());
        }
        for (name, value) in [
            ("--header", &self.header),
            ("--input-list", &self.input_list),
        ] {
            if value.is_empty() {
                continue;
            }
            let path = Path::new(value);
            if !path.is_absolute() || (input.is_some() && !path.is_file()) {
                return Err(format!("{name}: {}", message(Key::AdvPathError)));
            }
            cmd.arg(name);
            if let Some((root, stop)) = input
                && name == "--input-list"
            {
                let mut snapshot = tempfile::tempfile().map_err(|e| e.to_string())?;
                let list = std::fs::File::open(path).map_err(|e| e.to_string())?;
                let mut reader = BufReader::new(list);
                let mut record = String::new();
                loop {
                    if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        return Err(message(Key::Cancelled).into());
                    }
                    // One Linux pathname plus a possible CRLF. Bound allocations before validation.
                    record.clear();
                    let n = reader
                        .by_ref()
                        .take(4098)
                        .read_line(&mut record)
                        .map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    let line = record
                        .strip_suffix('\n')
                        .map_or(record.as_str(), |s| s.strip_suffix('\r').unwrap_or(s));
                    if line.len() >= 4096 {
                        return Err(message(Key::AdvListError).into());
                    }
                    let rel = Path::new(line);
                    if line.is_empty()
                        || line.contains('\0')
                        || !rel
                            .components()
                            .all(|c| matches!(c, std::path::Component::Normal(_)))
                        || !root.join(rel).parent().is_some_and(|p| {
                            p.canonicalize().is_ok_and(|real| real.starts_with(root))
                        })
                    {
                        return Err(message(Key::AdvListError).into());
                    }
                    writeln!(snapshot, "{line}").map_err(|e| e.to_string())?;
                }
                snapshot.rewind().map_err(|e| e.to_string())?;
                cmd.arg("-").stdin(snapshot);
            } else {
                cmd.arg(path);
            }
        }
        Ok(())
    }
    pub(crate) fn offset(&self) -> Result<Option<u64>> {
        number(&self.offset, "--image-offset", 0, i64::MAX as u64)
    }

    fn workers(&self) -> Result<Option<u64>> {
        number(&self.workers, "--num-workers", 1, 256)
    }

    fn cache(&self) -> Result<Option<u64>> {
        number(&self.cache, "--cache-size", 1, 1_048_576)
    }

    pub(crate) fn pack(&self, cmd: &mut Command) -> Result<()> {
        // Suppressing only this invocation leaves old command lines intact on rewrite.
        if self.privacy || self.recompress {
            cmd.arg("--no-history");
        } else {
            cmd.arg("--no-history-command-line");
        }
        if self.privacy {
            cmd.args(["--no-create-timestamp", "--no-metadata-version-history"]);
        }
        if let Some(n) = self.workers()? {
            cmd.arg("--num-workers").arg(n.to_string());
        }
        if let Some(n) = number(&self.memory, "--memory-limit", 1, 1_048_576)? {
            cmd.arg("--memory-limit").arg(format!("{n}m"));
        }
        if !CODECS.contains(&self.codec.as_str()) {
            return Err(message(Key::AdvCodec).into());
        }
        if self.codec != CODECS[0] {
            cmd.arg("--compression").arg(&self.codec);
        }
        if self.recompress {
            cmd.arg("--recompress=all");
            if self.remove_header {
                cmd.arg("--remove-header");
            }
            if self.privacy {
                cmd.arg("--rebuild-metadata");
            }
            return Ok(());
        }
        for (value, name, min, max) in [
            (&self.bits, "--block-size-bits", 10, 30),
            (&self.owner, "--set-owner", 0, u32::MAX as u64),
            (&self.group, "--set-group", 0, u32::MAX as u64),
            (&self.timestamp, "--set-time", 0, i64::MAX as u64),
        ] {
            if let Some(n) = number(value, name, min, max)? {
                cmd.arg(name).arg(n.to_string());
            }
        }
        for (name, value, choices) in [
            (
                "--file-hash",
                self.file_hash.as_str(),
                &["none", "xxh3-128", "sha256", "sha512"][..],
            ),
            (
                "--order",
                self.order.as_str(),
                &["none", "path", "revpath", "similarity", "nilsimsa"],
            ),
        ] {
            choice(cmd, name, value, choices)?;
        }
        if !self.categories.is_empty() {
            if !self
                .categories
                .split(',')
                .all(|c| matches!(c, "fits" | "pcmaudio" | "binary" | "incompressible"))
            {
                return Err(message(Key::AdvCategories).into());
            }
            cmd.arg(format!("--categorize={}", self.categories));
        }
        if !self.resolution.is_empty() {
            let digits = self
                .resolution
                .trim_end_matches(|c: char| c.is_ascii_alphabetic());
            if !matches!(
                &self.resolution[digits.len()..],
                "" | "ns" | "us" | "ms" | "s" | "m" | "h" | "d"
            ) || !digits.bytes().all(|b| b.is_ascii_digit())
                || digits.parse::<u32>().unwrap_or(0) == 0
            {
                return Err(message(Key::AdvResolution).into());
            }
            cmd.arg("--time-resolution").arg(&self.resolution);
        }
        if self.keep_times {
            cmd.arg("--keep-all-times");
        }
        for rule in self
            .filters
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !self.input_list.is_empty() {
                return Err(message(Key::AdvListFilter).into());
            }
            // Reject merge rules, which can read arbitrary rule files from the host.
            if !(rule.starts_with("+ ") || rule.starts_with("- "))
                || rule.chars().any(char::is_control)
            {
                return Err(message(Key::AdvFilters).into());
            }
            cmd.arg("--filter").arg(rule);
        }
        Ok(())
    }

    pub(crate) fn read(&self, cmd: &mut Command) -> Result<()> {
        if let Some(offset) = self.offset()? {
            cmd.arg("--image-offset").arg(offset.to_string());
        }
        cmd.arg("--num-workers")
            .arg(self.workers()?.unwrap_or(4).to_string())
            .arg("--cache-size")
            .arg(format!("{}m", self.cache()?.unwrap_or(128)));
        Ok(())
    }

    pub(crate) fn inspect(&self, cmd: &mut Command) -> Result<()> {
        if !CHECKSUMS.contains(&self.checksum.as_str()) {
            return Err(message(Key::AdvChecksum).into());
        }
        self.read(cmd)
    }

    pub(crate) fn extract(&self, cmd: &mut Command) -> Result<()> {
        self.read(cmd)?;
        if !self.archive.is_empty() {
            if !FORMATS[1..].contains(&self.archive.as_str()) {
                return Err(message(Key::AdvFormat).into());
            }
            cmd.arg("--format").arg(&self.archive);
            choice(
                cmd,
                "--format-filters",
                &self.archive_filter,
                &["xz", "zstd", "lz4"],
            )?;
            if let Some(n) = number(&self.archive_level, "compression-level", 0, 9)? {
                cmd.arg("--format-options")
                    .arg(format!("compression-level={n}"));
            }
        } else if let Some(n) = number(&self.disk_writers, "--num-disk-writers", 0, 256)? {
            cmd.arg("--num-disk-writers").arg(n.to_string());
        }
        Ok(())
    }

    pub(crate) fn mount(&self) -> Result<String> {
        let mut flags = String::from("ro,nosuid,nodev,noexec,offset=");
        flags.push_str(
            &self
                .offset()?
                .map_or_else(|| "auto".to_owned(), |n| n.to_string()),
        );
        if let Some(n) = self.workers()? {
            flags.push_str(&format!(",workers={n}"));
        }
        if let Some(n) = self.cache()? {
            flags.push_str(&format!(",cachesize={n}m"));
        }
        if let Some(n) = number(&self.readahead, "readahead", 0, 1_048_576)? {
            flags.push_str(&format!(",readahead={n}m"));
        }
        Ok(flags)
    }
}

pub(crate) fn space(path: &Path) -> String {
    path.ancestors()
        .find_map(|p| {
            rustix::fs::statvfs(if p.as_os_str().is_empty() {
                Path::new(".")
            } else {
                p
            })
            .ok()
        })
        .map(|s| {
            format!(
                "{:.2} GiB",
                s.f_bavail as f64 * s.f_frsize as f64 / 1_073_741_824.0
            )
        })
        .unwrap_or_else(|| "—".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_never_reuse_local_input_paths() {
        let options = Options {
            header: "/private/header".into(),
            input_list: "/private/list".into(),
            ..Default::default()
        };
        assert_eq!(options.profile(), Options::default());
    }

    #[test]
    fn mount_values_cannot_inject_options_or_disable_protections() {
        let mut options = Options {
            cache: "2,allow_other".into(),
            ..Default::default()
        };
        assert!(options.mount().is_err());
        options.cache = "64".into();
        options.workers = "3".into();
        options.readahead = "8".into();
        assert_eq!(
            options.mount().unwrap(),
            "ro,nosuid,nodev,noexec,offset=auto,workers=3,cachesize=64m,readahead=8m"
        );
    }

    #[test]
    fn ordered_filters_are_literal_arguments_and_cannot_import_rules() {
        let mut options = Options {
            filters: "+ keep me; - *".into(),
            ..Default::default()
        };
        let mut cmd = Command::new("mkdwarfs");
        options.pack(&mut cmd).unwrap();
        assert!(cmd.get_args().collect::<Vec<_>>().ends_with(&[
            std::ffi::OsStr::new("--filter"),
            "+ keep me".as_ref(),
            "--filter".as_ref(),
            "- *".as_ref()
        ]));
        options.filters = ". /other/file".into();
        assert!(options.pack(&mut cmd).is_err());
    }

    #[test]
    fn no_profile_can_record_or_inherit_command_lines() {
        assert!(Options::default().privacy);
        for privacy in [false, true] {
            for recompress in [false, true] {
                let options = Options {
                    privacy,
                    recompress,
                    ..Default::default()
                };
                let mut cmd = Command::new("mkdwarfs");
                options.pack(&mut cmd).unwrap();
                let has = |flag: &str| cmd.get_args().any(|arg| arg == flag);
                assert_eq!(has("--no-history"), privacy || recompress);
                assert_eq!(has("--no-history-command-line"), !privacy && !recompress);
                assert_eq!(has("--no-create-timestamp"), privacy);
                assert_eq!(has("--rebuild-metadata"), privacy && recompress);
            }
        }
    }
}
