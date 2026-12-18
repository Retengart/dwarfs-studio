//! Export only the completed job's counters and digest. Logs may contain private paths.
use super::{Key, PackMetrics, Report, Result, checked, inspect, message, tool};
use rustix::fs::{Mode, OFlags, open};
use std::{
    fs::{File, Metadata},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::Path,
    sync::atomic::AtomicBool,
    time::Duration,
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
            let matches = |m: &Metadata| {
                m.is_file()
                    && m.dev() == saved.dev()
                    && m.ino() == saved.ino()
                    && m.len() == saved.len()
                    && m.mtime() == saved.mtime()
                    && m.mtime_nsec() == saved.mtime_nsec()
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
            let mut cmd = tool("/usr/bin/sha256sum");
            cmd.stdin(
                File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
                    .map_err(|e| e.to_string())?,
            );
            let digest = checked(cmd, stop, false, &mut |_| {})?;
            let hash = digest
                .strip_suffix("  -")
                .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                .ok_or_else(|| message(Key::InvalidOutput).to_owned())?;
            let after = image.symlink_metadata().map_err(|_| changed())?;
            if !matches(&after)
                || after.ctime() != before.ctime()
                || after.ctime_nsec() != before.ctime_nsec()
            {
                return Err(changed());
            }
            let estimates = self.estimates().map(|(saved, ratio, speed)| {
                serde_json::json!({
                    "saved_percent": saved, "compression_ratio": ratio, "bytes_per_second": speed
                })
            });
            serde_json::to_writer_pretty(report, &serde_json::json!({
                "image_sha256": hash, "image_bytes": self.image_bytes,
                "integrity_check_passed": self.verify.then_some(true),
                "pack_seconds": self.pack_time.as_secs_f64(), "elapsed_seconds": elapsed.as_secs_f64(),
                "source_size": self.original, "files": self.files, "blocks": self.blocks,
                "duplicate_files": self.duplicate_files, "dedup_saved": self.dedup_saved,
                "segment_saved": self.segment_saved, "estimates": estimates,
            })).map_err(|e| format!("{}: {e}", message(Key::WriteReport)))
        })
    }
}
