//! Export only the completed job's counters and digest. Logs may contain private paths.
use super::{Key, PackMetrics, Report, Result, compare, inspect, message};
use rustix::fs::{Mode, OFlags, open};
use std::{
    fmt::Write, fs::File, os::fd::AsRawFd, path::Path, sync::atomic::AtomicBool, time::Duration,
};

impl PackMetrics {
    pub(crate) fn export_report(
        &self,
        path: &Path,
        elapsed: Duration,
        stop: &AtomicBool,
    ) -> Result<Report> {
        inspect::save_report(path, stop, |report| {
            let changed = || message(Key::PackChanged).to_owned();
            let (image, saved) = self.published.as_deref().ok_or_else(changed)?;
            let matches = |m: &std::fs::Metadata| {
                m.is_file() && super::ImageStamp::from_metadata(m) == *saved
            };
            // Pin before opening for reading to reject replacements including devices and FIFOs.
            let pinned = File::from(
                open(
                    image,
                    OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|_| changed())?,
            );
            let before = pinned.metadata().map_err(|_| changed())?;
            if !matches(&before) {
                return Err(changed());
            }
            let mut file = File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
                .map_err(|e| e.to_string())?;
            let digest = compare::hash(&mut file, stop)?;
            // The original inode may have changed, or the path may now point elsewhere.
            if !matches(&file.metadata().map_err(|_| changed())?)
                || !matches(&image.symlink_metadata().map_err(|_| changed())?)
            {
                return Err(changed());
            }
            let mut hash = String::with_capacity(64);
            for byte in digest {
                write!(hash, "{byte:02x}").expect("writing to a String cannot fail");
            }
            let estimates = self.estimates().map(|(saved, ratio, speed)| {
                serde_json::json!({
                    "saved_percent": saved, "compression_ratio": ratio, "bytes_per_second": speed
                })
            });
            serde_json::to_writer_pretty(report, &serde_json::json!({
                "image_sha256": hash, "image_bytes": self.image_bytes,
                "integrity_check_passed": self.verify.then_some(true),
                "regular_file_sha256_check_passed": self.source_checks.as_ref().filter(|c| c.regular_files > 0).map(|_| true),
                "source_checks": self.source_checks,
                "pack_seconds": self.pack_time.as_secs_f64(), "elapsed_seconds": elapsed.as_secs_f64(),
                "source_size": self.original, "files": self.files, "blocks": self.blocks,
                "duplicate_files": self.duplicate_files, "dedup_saved": self.dedup_saved,
                "segment_saved": self.segment_saved, "estimates": estimates,
            })).map_err(|e| format!("{}: {e}", message(Key::WriteReport)))
        })
    }
}
