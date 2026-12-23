//! Consume mkdwarfs ASCII redraws incrementally, before they can evict diagnostics.
#[derive(Clone, Debug, serde::Serialize)]
pub struct SourceChecks {
    pub regular_files: u64,
    pub mode_differences: u64,
    pub uid_differences: u64,
    pub gid_differences: u64,
    pub mtime_differences: u64,
}

#[derive(Clone, Debug, Default)]
pub struct PackMetrics {
    pub original: String,
    pub written: String,
    pub scanned: String,
    pub duplicate_files: Option<u64>,
    pub dedup_saved: String,
    pub segment_saved: String,
    pub blocks: Option<u64>,
    pub total_blocks: Option<u64>,
    pub files: Option<u64>,
    pub ram: String,
    pub speed: String,
    pub image_bytes: Option<u64>,
    pub(super) published: Option<std::sync::Arc<(std::path::PathBuf, super::ImageStamp)>>,
    pub(super) trial: Option<std::sync::Arc<super::trial::Trial>>,
    pub source_checks: Option<SourceChecks>,
    pub checking_source: bool,
    pub verify: bool,
    pub pack_time: std::time::Duration,
}

impl PackMetrics {
    // The ASCII progress report rounds the source size, so all derived values are estimates.
    pub fn estimates(&self) -> Option<(f64, f64, u64)> {
        let (amount, unit) = self.original.split_once(' ')?;
        let power = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"]
            .iter()
            .position(|u| *u == unit)?;
        let source = amount.parse::<f64>().ok()? * (1_u64 << (10 * power)) as f64;
        let size = self.image_bytes? as f64;
        if !source.is_finite() || source < 1. || size == 0. || self.pack_time.is_zero() {
            return None;
        }
        Some((
            100. * (1. - size / source),
            source / size,
            (source / self.pack_time.as_secs_f64()) as u64,
        ))
    }
}

#[derive(Default)]
pub(super) struct PackProgress {
    pub metrics: PackMetrics,
    pub sample_peak_kib: Option<u64>,
    pub percent: Option<u8>,
    pending: Vec<u8>,
    screen: bool,
}

impl PackProgress {
    pub fn consume(&mut self, data: &[u8], log: &mut Vec<u8>) {
        for part in data.split_inclusive(|b| matches!(b, b'\r' | b'\n')) {
            let delimiter = part.last().copied();
            self.pending.extend_from_slice(part);
            if !matches!(delimiter, Some(b'\r' | b'\n'))
                && self.pending.len() < super::process::LIMIT
            {
                continue;
            }
            let bytes = std::mem::take(&mut self.pending);
            let line = String::from_utf8_lossy(&bytes);
            let mut line = line.trim_end().trim_end_matches("\x1b[K");
            while let Some(rest) = line
                .strip_prefix("\x1b[A")
                .or_else(|| line.strip_prefix("\x1b[2K"))
            {
                line = rest;
            }
            if line.starts_with("--------") && line.bytes().all(|b| b == b'-') {
                self.screen = true;
            } else if self.screen {
                self.parse(line);
            } else if !line.is_empty() {
                log.extend_from_slice(line.as_bytes());
                log.push(b'\n');
            }
            if delimiter == Some(b'\r') {
                self.screen = false;
            }
            self.pending = bytes;
            self.pending.clear();
        }
    }

    fn parse(&mut self, line: &str) {
        let m = &mut self.metrics;
        if let Some((counts, _)) = line.split_once(" files, ")
            && let Some((_, files)) = counts.rsplit_once(", ")
            && let Some((n, _)) = files.split_once('/')
            && let Ok(n) = n.parse()
        {
            m.files = Some(n);
        } else if let Some((size, _)) = line
            .strip_prefix("original size: ")
            .and_then(|s| s.split_once(','))
        {
            m.original = size.to_owned();
        } else if let Some((size, _)) = line
            .strip_prefix("scanned: ")
            .and_then(|s| s.split_once(" ("))
        {
            m.scanned = size.to_owned();
        } else if let Some((dedup, segments)) = line
            .strip_prefix("saved by deduplication: ")
            .and_then(|s| s.split_once(", saved by segmenting: "))
            && let Some((size, count)) = dedup.split_once(" (")
            && let Some((n, _)) = count.split_once(" file")
            && let Ok(n) = n.parse()
        {
            m.duplicate_files = Some(n);
            m.dedup_saved = size.to_owned();
            m.segment_saved = segments.to_owned();
        } else if let Some((size, rest)) = line
            .strip_prefix("filesystem: ")
            .and_then(|s| s.split_once(" in "))
            && let Some((n, _)) = rest.split_once(" blocks")
            && let Ok(n) = n.parse()
        {
            m.total_blocks = Some(n);
            // Recompression has no source scan and reports only the logical size.
            if m.original.is_empty() || m.original == "0 B" {
                m.original = size.to_owned();
            }
        } else if let Some((n, rest)) = line
            .strip_prefix("compressed filesystem: ")
            .and_then(|s| s.split_once(" blocks/"))
            && let Some((size, ram)) = rest.split_once(" written, using ")
        {
            let (done, total) = n.split_once('/').unwrap_or((n, ""));
            if let Ok(n) = done.parse() {
                m.blocks = Some(n);
            }
            if let Ok(n) = total.parse() {
                m.total_blocks = Some(n);
            }
            m.written = size.to_owned();
            m.ram = ram.trim_end_matches(" of RAM").to_owned();
        } else if let Some((bar, _)) = line.strip_prefix('=').and_then(|s| s.split_once('%'))
            && let Ok(n) = bar.trim_start_matches(['=', ' ']).parse::<u8>()
            && n <= 100
        {
            self.percent = Some(n);
            m.speed.clear();
        } else if let Some(speed) = line.strip_prefix("[compressing]") {
            // mkdwarfs sometimes prefixes the rate with a status message.
            let mut parts = speed.split_whitespace().rev();
            if let (Some(unit), Some(rate)) = (parts.next(), parts.next())
                && unit.ends_with("B/s")
                && rate.parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.)
            {
                m.speed = format!("{rate} {unit}");
            }
        }
    }
}
