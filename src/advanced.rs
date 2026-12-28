//! Shared settings for command previews, saved profiles and actual operations.
#[cfg(test)]
mod integration;
use crate::locale::{Key, message};
use std::{path::Path, process::Command};

pub const CHECKSUMS: &[&str] = &["sha256", "sha384", "sha512", "sha3-256", "sha3-512"];
pub const CODECS: &[&str] = &["auto", "zstd", "lzma", "lz4", "lz4hc", "brotli", "null"];
pub const RECOMPRESS_MODES: &[&str] = &["all", "block", "metadata", "none"];
pub const PACK_METADATA: &[&str] = &["auto", "none", "all"];
pub const TIDY: &[&str] = &["none", "time", "swap"];
pub const MLOCK: &[&str] = &["none", "try", "must"];
pub const FORMATS: &[&str] = &["—", "pax", "gnutar", "zip", "7zip"];

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub privacy: bool,
    pub verify_pack: bool,
    pub recompress: bool,
    pub recompress_mode: String,
    pub rebuild_metadata: bool,
    pub change_block_size: bool,
    pub scanner_workers: String,
    pub segmenter_workers: String,
    pub niceness: String,
    pub metadata_codec: String,
    pub pack_metadata: String,
    pub normalize_permissions: bool,
    pub remove_empty: bool,
    pub mount_uid: String,
    pub mount_gid: String,
    pub preload_category: String,
    pub mount_block: String,
    pub mlock: String,
    pub case_insensitive: bool,
    pub no_cache_files: bool,
    pub cache_sparse: bool,
    pub schema_codec: String,
    pub window_size: String,
    pub window_step: String,
    pub lookback: String,
    pub no_sparse: bool,
    pub hotness_list: String,
    pub recompress_categories: String,
    pub image_size: String,
    pub seq_detector: String,
    pub tidy_strategy: String,
    pub tidy_interval: String,
    pub tidy_max_age: String,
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
    pub verify_before_extract: bool,
    pub verify_extract: bool,
    pub directories_only: bool,
    pub private_extract: bool,
    pub reset_times: bool,
    pub archive_filter: String,
    pub archive_level: String,
    pub remove_header: bool,
    pub keep_times: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            privacy: true,
            verify_pack: false,
            recompress: false,
            recompress_mode: "all".into(),
            rebuild_metadata: false,
            change_block_size: false,
            scanner_workers: String::new(),
            segmenter_workers: String::new(),
            niceness: String::new(),
            metadata_codec: CODECS[0].into(),
            pack_metadata: "auto".into(),
            normalize_permissions: false,
            remove_empty: false,
            mount_uid: String::new(),
            mount_gid: String::new(),
            preload_category: String::new(),
            mount_block: String::new(),
            mlock: "none".into(),
            case_insensitive: false,
            no_cache_files: false,
            cache_sparse: false,
            schema_codec: CODECS[0].into(),
            window_size: String::new(),
            window_step: String::new(),
            lookback: String::new(),
            no_sparse: false,
            hotness_list: String::new(),
            recompress_categories: String::new(),
            image_size: String::new(),
            seq_detector: String::new(),
            tidy_strategy: "none".into(),
            tidy_interval: String::new(),
            tidy_max_age: String::new(),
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
            verify_before_extract: false,
            verify_extract: false,
            directories_only: false,
            private_extract: false,
            reset_times: false,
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
fn block_category(cat: &str) -> bool {
    matches!(
        cat,
        "<default>"
            | "binary/elf"
            | "binary/pe"
            | "binary/macho-header"
            | "binary/macho-section"
            | "fits/metadata"
            | "fits/image"
            | "hotness"
            | "incompressible"
            | "pcmaudio/metadata"
            | "pcmaudio/waveform"
    )
}

impl Options {
    pub fn clean_metadata(&mut self) {
        self.recompress = true;
        self.recompress_mode = "metadata".into();
        self.privacy = true;
        self.remove_header = true;
        self.verify_pack = true;
        self.rebuild_metadata = false;
        self.change_block_size = false;
        self.metadata_codec = CODECS[0].into();
        self.schema_codec = CODECS[0].into();
        self.recompress_categories.clear();
        self.codec = CODECS[0].into();
    }

    pub fn rewrite_conflict(&self) -> bool {
        !RECOMPRESS_MODES.contains(&self.recompress_mode.as_str())
            || ((self.privacy || self.rebuild_metadata) && !self.writes_metadata())
            || (self.change_block_size && self.recompress_mode != "all")
    }

    pub fn writes_blocks(&self) -> bool {
        !self.recompress || matches!(self.recompress_mode.as_str(), "all" | "block")
    }

    pub fn writes_metadata(&self) -> bool {
        !self.recompress || matches!(self.recompress_mode.as_str(), "all" | "metadata")
    }

    // Private rewrites rebuild metadata internally, but must not reuse creation overrides.
    pub fn custom_metadata(&self) -> bool {
        !self.recompress || self.rebuild_metadata
    }

    pub fn profile(&self) -> Self {
        Self {
            input_list: String::new(),
            header: String::new(),
            hotness_list: String::new(),
            ..self.clone()
        }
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
        if let Some(n) = number(&self.niceness, "--compress-niceness", 0, 19)? {
            cmd.arg("--compress-niceness").arg(n.to_string());
        }
        for (enabled, codec, name) in [
            (self.writes_blocks(), &self.codec, "--compression"),
            (
                self.writes_metadata(),
                &self.schema_codec,
                "--schema-compression",
            ),
            (
                self.writes_metadata(),
                &self.metadata_codec,
                "--metadata-compression",
            ),
        ] {
            if enabled && codec != CODECS[0] {
                if !CODECS.contains(&codec.as_str()) {
                    return Err(message(Key::AdvCodec).into());
                }
                cmd.arg(name).arg(codec);
            }
        }
        if self.custom_metadata() {
            self.metadata_args(cmd)?;
        }
        if !self.recompress || self.change_block_size {
            if let Some(bits) = number(&self.bits, "--block-size-bits", 10, 30)? {
                cmd.arg("--block-size-bits").arg(bits.to_string());
            } else if self.recompress {
                return Err(message(Key::AdvBitsRequired).into());
            }
        }
        if self.recompress {
            if self.rewrite_conflict() {
                return Err(message(Key::AdvModeConflict).into());
            }
            cmd.arg(format!("--recompress={}", self.recompress_mode));
            if !self.recompress_categories.is_empty() {
                let cats = self
                    .recompress_categories
                    .strip_prefix('!')
                    .unwrap_or(&self.recompress_categories);
                if !self.writes_blocks()
                    || self.change_block_size
                    || !cats.split(',').all(block_category)
                {
                    return Err(message(Key::AdvRecompressCategoriesError).into());
                }
                cmd.arg("--recompress-categories")
                    .arg(&self.recompress_categories);
            }
            if self.remove_header {
                cmd.arg("--remove-header");
            }
            if self.privacy || self.rebuild_metadata || self.change_block_size {
                cmd.arg("--rebuild-metadata");
            }
            if self.change_block_size {
                cmd.arg("--change-block-size");
            }
            return Ok(());
        }
        for (value, name) in [
            (&self.scanner_workers, "--num-scanner-workers"),
            (&self.segmenter_workers, "--num-segmenter-workers"),
        ] {
            if let Some(n) = number(value, name, 1, 256)? {
                cmd.arg(name).arg(n.to_string());
            }
        }
        for (value, name, max) in [
            (&self.window_size, "--window-size", 24),
            (&self.window_step, "--window-step", 8),
            (&self.lookback, "--max-lookback-blocks", 10),
        ] {
            if let Some(n) = number(value, name, 0, max)? {
                cmd.arg(name).arg(n.to_string());
            }
        }
        if self.no_sparse {
            cmd.arg("--no-sparse-files");
        }
        if self.remove_empty {
            cmd.arg("--remove-empty-dirs");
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
            if self.hotness_list.is_empty() {
                cmd.arg(format!("--categorize={}", self.categories));
            }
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

    fn metadata_args(&self, cmd: &mut Command) -> Result<()> {
        if self.normalize_permissions {
            cmd.arg("--chmod=norm");
        }
        if self.pack_metadata != "auto" {
            choice(cmd, "--pack-metadata", &self.pack_metadata, PACK_METADATA)?;
        }
        for (value, name, max) in [
            (&self.owner, "--set-owner", u32::MAX as u64),
            (&self.group, "--set-group", u32::MAX as u64),
            (&self.timestamp, "--set-time", i64::MAX as u64),
        ] {
            if let Some(n) = number(value, name, 0, max)? {
                cmd.arg(name).arg(n.to_string());
            }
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
                return Err(message(Key::AdvResolutionError).into());
            }
            cmd.arg("--time-resolution").arg(&self.resolution);
        }
        if self.keep_times {
            cmd.arg("--keep-all-times");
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
        for (value, name) in [(&self.mount_uid, "uid"), (&self.mount_gid, "gid")] {
            if let Some(n) = number(value, name, 0, u32::MAX as u64 - 1)? {
                flags.push_str(&format!(",{name}={n}"));
            }
        }
        if let Some(n) = number(&self.mount_block, "blocksize", 1, 1_048_576)? {
            flags.push_str(&format!(",blocksize={n}k"));
        }
        if let Some(n) = number(&self.image_size, "imagesize", 1, i64::MAX as u64)? {
            flags.push_str(&format!(",imagesize={n}"));
        }
        if let Some(n) = number(&self.seq_detector, "seq_detector", 0, 65536)? {
            flags.push_str(&format!(",seq_detector={n}"));
        }
        if !TIDY.contains(&self.tidy_strategy.as_str()) {
            return Err(message(Key::AdvTidy).into());
        }
        if self.tidy_strategy != "none" {
            flags.push_str(&format!(",tidy_strategy={}", self.tidy_strategy));
            if let Some(n) = number(&self.tidy_interval, "tidy_interval", 1, 31_536_000)? {
                flags.push_str(&format!(",tidy_interval={n}s"));
            }
            if self.tidy_strategy == "time"
                && let Some(n) = number(&self.tidy_max_age, "tidy_max_age", 1, 31_536_000)?
            {
                flags.push_str(&format!(",tidy_max_age={n}s"));
            }
        }
        if !self.preload_category.is_empty() {
            if !block_category(&self.preload_category) {
                return Err(message(Key::AdvPreloadError).into());
            }
            flags.push_str(",preload_category=");
            flags.push_str(&self.preload_category);
        }
        if !MLOCK.contains(&self.mlock.as_str()) {
            return Err(message(Key::AdvMlock).into());
        }
        if self.mlock != "none" {
            flags.push_str(&format!(",mlock={}", self.mlock));
        }
        for (enabled, flag) in [
            (self.case_insensitive, ",case_insensitive"),
            (self.no_cache_files, ",no_cache_files"),
            (self.cache_sparse, ",cache_sparse"),
        ] {
            if enabled {
                flags.push_str(flag);
            }
        }
        Ok(flags)
    }
}

pub(crate) fn space(directory: &Path) -> std::io::Result<u64> {
    let stats = rustix::fs::statvfs(directory)?;
    stats
        .f_bavail
        .checked_mul(stats.f_frsize)
        .ok_or(std::io::ErrorKind::InvalidData.into())
}

// New files and directories are placed directly in an existing parent.
// A failed lookup must never fall back to another mount or the working directory.
pub(crate) fn destination_space(target: &Path) -> std::io::Result<u64> {
    target.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
    let parent = target.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    if !parent.metadata()?.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    space(parent)
}

#[test]
fn inaccessible_destination_never_reports_space_from_an_ancestor() {
    let root = tempfile::tempdir().unwrap();
    use std::io::ErrorKind;
    assert!(destination_space(&root.path().join("new.dwarfs")).is_ok());
    assert_eq!(
        destination_space(&root.path().join("missing/new.dwarfs"))
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    let file = root.path().join("not-a-directory");
    std::fs::write(&file, b"").unwrap();
    assert_eq!(
        destination_space(&file.join("new.dwarfs"))
            .unwrap_err()
            .kind(),
        ErrorKind::NotADirectory
    );
    assert_eq!(
        destination_space(Path::new("")).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert!(destination_space(Path::new("relative.dwarfs")).is_ok());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_never_reuse_local_input_paths() {
        let options = Options {
            header: "/private/header".into(),
            input_list: "/private/list".into(),
            hotness_list: "/private/hot".into(),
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

    #[test]
    fn incompatible_rewrite_options_fail_before_starting_the_engine() {
        let mut options = Options {
            recompress: true,
            ..Default::default()
        };
        for mode in ["block", "none", "invalid"] {
            options.recompress_mode = mode.into();
            assert!(options.pack(&mut Command::new("mkdwarfs")).is_err());
        }
        options.privacy = false;
        options.recompress_mode = "block".into();
        options.rebuild_metadata = true;
        assert!(options.pack(&mut Command::new("mkdwarfs")).is_err());
        options.recompress_mode = "all".into();
        options.change_block_size = true;
        assert!(options.pack(&mut Command::new("mkdwarfs")).is_err());
        options.bits = "24".into();
        options.owner = "123".into();
        options.clean_metadata();
        let mut cmd = Command::new("mkdwarfs");
        options.pack(&mut cmd).unwrap();
        assert!(
            !cmd.get_args()
                .any(|a| a == "--set-owner" || a == "--block-size-bits")
        );
        assert!(cmd.get_args().any(|a| a == "--recompress=metadata"));
    }
    #[test]
    fn advanced_mount_controls_never_accept_untyped_flags() {
        let mut o = Options {
            mount_uid: "1000".into(),
            mount_gid: "0".into(),
            mount_block: "64".into(),
            case_insensitive: true,
            cache_sparse: true,
            no_cache_files: true,
            mlock: "try".into(),
            ..Default::default()
        };
        assert_eq!(
            o.mount().unwrap(),
            "ro,nosuid,nodev,noexec,offset=auto,uid=1000,gid=0,blocksize=64k,mlock=try,case_insensitive,no_cache_files,cache_sparse"
        );
        o.mlock = "try,allow_other".into();
        assert!(o.mount().is_err());
        o.mlock = "none".into();
        o.mount_uid = "1000,rw".into();
        assert!(o.mount().is_err());
    }
    #[test]
    fn invalid_tuning_cannot_be_forwarded_to_the_engine() {
        for options in [
            Options {
                scanner_workers: "0".into(),
                ..Default::default()
            },
            Options {
                segmenter_workers: "257".into(),
                ..Default::default()
            },
            Options {
                niceness: "-1".into(),
                ..Default::default()
            },
            Options {
                metadata_codec: "lzma:level=99".into(),
                ..Default::default()
            },
            Options {
                pack_metadata: "force".into(),
                ..Default::default()
            },
        ] {
            assert!(options.pack(&mut Command::new("mkdwarfs")).is_err());
        }
    }

    #[test]
    fn reblocking_cannot_be_combined_with_selective_compression() {
        let mut o = Options {
            recompress: true,
            recompress_categories: "!hotness,binary/elf".into(),
            ..Default::default()
        };
        o.pack(&mut Command::new("mkdwarfs")).unwrap();
        o.change_block_size = true;
        o.bits = "24".into();
        assert!(o.pack(&mut Command::new("mkdwarfs")).is_err());
        o.change_block_size = false;
        o.recompress_mode = "metadata".into();
        assert!(o.pack(&mut Command::new("mkdwarfs")).is_err());
        o.recompress_mode = "all".into();
        o.recompress_categories = "invalid".into();
        assert!(o.pack(&mut Command::new("mkdwarfs")).is_err());
    }
    #[test]
    fn mount_tidy_options_are_bounded_and_only_apply_to_selected_strategy() {
        let mut o = Options {
            image_size: "2048".into(),
            seq_detector: "0".into(),
            tidy_strategy: "time".into(),
            tidy_interval: "5".into(),
            tidy_max_age: "10".into(),
            ..Default::default()
        };
        assert!(o.mount().unwrap().ends_with(
            ",imagesize=2048,seq_detector=0,tidy_strategy=time,tidy_interval=5s,tidy_max_age=10s"
        ));
        o.tidy_max_age = "0,exec".into();
        assert!(o.mount().is_err());
        o.tidy_strategy = "swap".into();
        assert!(!o.mount().unwrap().contains("tidy_max_age"));
        o.tidy_strategy = "none,exec".into();
        assert!(o.mount().is_err());
    }
}

#[test]
fn mount_preload_must_not_add_an_option() {
    let mut o = Options {
        preload_category: "hotness".into(),
        ..Default::default()
    };
    assert!(o.mount().unwrap().ends_with(",preload_category=hotness"));
    o.preload_category = "hotness,exec".into();
    assert!(o.mount().is_err());
}
