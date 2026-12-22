//! Optional whole-folder inventory. Never read file contents or follow a source link.
use super::{
    Key, Report, ReportView, Result,
    details::{exact, row},
    message,
    paths::trusted_directory,
};
use rustix::fs::{Dir, Mode, OFlags, flistxattr, open, openat};
use std::{
    collections::HashSet,
    fs::File,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
struct Inventory {
    files: u64,
    directories: u64,
    links: u64,
    hardlinks: u64,
    special: u64,
    sparse: u64,
    attributes: u64,
    acls: u64,
    errors: u64,
    logical: u128,
    allocated: u128,
}

impl Inventory {
    fn attributes(&mut self, file: &File, buffer: &mut [u8]) {
        match flistxattr(file, &mut *buffer) {
            Ok(0) | Err(rustix::io::Errno::NOTSUP) => {}
            Ok(n) => {
                self.attributes += 1;
                if buffer[..n]
                    .split(|&b| b == 0)
                    .any(|name| name.starts_with(b"system.posix_acl_"))
                {
                    self.acls += 1;
                }
            }
            Err(_) => self.errors += 1,
        }
    }

    fn report(self, source: &Path, target: &Path) -> Report {
        let mut output = String::new();
        row(
            &mut output,
            message(Key::FieldSource),
            &source.display().to_string(),
        );
        row(
            &mut output,
            message(Key::ScanCoverage),
            message(Key::ScanScope),
        );
        for (key, count) in [
            (Key::PackFiles, self.files),
            (Key::ScanFolders, self.directories),
            (Key::ScanLinks, self.links),
            (Key::ScanHardlinks, self.hardlinks),
            (Key::ScanSpecial, self.special),
            (Key::ScanSparse, self.sparse),
            (Key::ScanAttributes, self.attributes),
            (Key::ScanAcl, self.acls),
            (Key::ScanErrors, self.errors),
        ] {
            row(&mut output, message(key), &count.to_string());
        }
        for (key, bytes) in [
            (Key::SpaceLogical, self.logical),
            (Key::ScanAllocated, self.allocated),
        ] {
            let value = u64::try_from(bytes).map_or_else(|_| format!("{bytes} B"), exact);
            row(&mut output, message(key), &value);
        }
        if !target.as_os_str().is_empty() {
            let free = crate::advanced::destination_space(target).map_or_else(
                |e| format!("{} ({e})", message(Key::SpaceUnavailable)),
                exact,
            );
            row(&mut output, message(Key::SpaceFree), &free);
        }
        if self.attributes > 0 || self.special > 0 || self.sparse > 0 {
            row(
                &mut output,
                message(Key::ScanCaution),
                message(Key::ScanWarning),
            );
        }
        Report {
            output,
            publication: None,
            details: Some(ReportView::Folder),
            partial: self.errors != 0,
        }
    }
}

pub(crate) fn analyze(source: &Path, target: &Path, stop: &AtomicBool) -> Result<Report> {
    inventory(source_root(source)?, stop).map(|scan| scan.report(source, target))
}

fn source_root(source: &Path) -> Result<File> {
    let source = std::path::absolute(source).map_err(|e| e.to_string())?;
    trusted_directory(&source, false)?;
    let root = open(
        &source,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .map_err(|e| e.to_string())?;
    Ok(root.into())
}

fn inventory(root: File, stop: &AtomicBool) -> Result<Inventory> {
    walk(root, stop, None)
}

pub(super) fn sample_files(source: &Path, stop: &AtomicBool) -> Result<Vec<File>> {
    let mut files = Vec::new();
    walk(source_root(source)?, stop, Some(&mut files))?;
    Ok(files)
}

fn walk(root: File, stop: &AtomicBool, mut sample: Option<&mut Vec<File>>) -> Result<Inventory> {
    let mut scan = Inventory::default();
    let mut remaining = 4096;
    let mut xattrs = vec![0; 65536];
    if sample.is_none() {
        scan.attributes(&root, &mut xattrs);
    }
    let meta = root.metadata().map_err(|e| e.to_string())?;
    let mut stack = vec![(
        (meta.dev(), meta.ino()),
        Dir::new(root).map_err(|e| e.to_string())?,
    )];
    let mut linked = HashSet::new();
    while let Some((_, dir)) = stack.last_mut() {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        let entry = match dir.next() {
            Some(Ok(entry)) => entry,
            other => {
                if other.is_some() {
                    scan.errors += 1;
                }
                stack.pop();
                continue;
            }
        };
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        if sample.is_some() {
            if remaining == 0 {
                break;
            }
            remaining -= 1;
        }
        // Pin before classifying. A swapped FIFO, device or link must never be opened for reading.
        let Ok(fd) = dir.fd().and_then(|d| {
            openat(
                d,
                name,
                OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW,
                Mode::empty(),
            )
        }) else {
            scan.errors += 1;
            continue;
        };
        let pinned = File::from(fd);
        let Ok(meta) = pinned.metadata() else {
            scan.errors += 1;
            continue;
        };
        let id = (meta.dev(), meta.ino());
        if meta.is_symlink() {
            scan.links += 1;
            continue;
        } else if meta.is_file() {
            scan.files += 1;
            scan.logical += u128::from(meta.len());
            if meta.nlink() > 1 && !linked.insert(id) {
                scan.hardlinks += 1;
                continue;
            }
            let allocated = u128::from(meta.blocks()) * 512;
            scan.allocated += allocated;
            if allocated < u128::from(meta.len()) {
                scan.sparse += 1;
            }
        } else if meta.is_dir() {
            scan.directories += 1;
            if stack.iter().any(|(parent, _)| *parent == id) {
                scan.errors += 1;
                continue;
            }
        } else {
            scan.special += 1;
            continue;
        }
        let Ok(file) = File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd())) else {
            scan.errors += 1;
            continue;
        };
        if let Some(files) = &mut sample {
            if meta.is_file() {
                if meta.len() > 0 {
                    files.push(file);
                    if files.len() == 32 {
                        break;
                    }
                }
                continue;
            }
            if stack.len() >= 64 {
                continue;
            }
        } else {
            scan.attributes(&file, &mut xattrs);
        }
        if meta.is_dir() {
            match Dir::new(file) {
                Ok(child) => stack.push((id, child)),
                Err(_) => scan.errors += 1,
            }
        }
    }
    Ok(scan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::{fs::symlink, net::UnixListener},
    };

    #[test]
    fn preflight_counts_linked_data_once_without_following_external_or_cyclic_links() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("input");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(temp.path().join("outside"), [0; 128]).unwrap();
        symlink(temp.path(), root.join("sub/back")).unwrap();
        symlink(temp.path().join("outside"), root.join("link")).unwrap();
        let _socket = UnixListener::bind(root.join("socket")).unwrap();
        let file = File::create(root.join("data")).unwrap();
        file.set_len(1 << 20).unwrap();
        fs::hard_link(root.join("data"), root.join("sub/alias")).unwrap();
        let scan = inventory(File::open(&root).unwrap(), &AtomicBool::new(false)).unwrap();
        assert_eq!(
            (
                scan.files,
                scan.directories,
                scan.links,
                scan.hardlinks,
                scan.special
            ),
            (2, 1, 2, 1, 1)
        );
        assert_eq!(scan.logical, 2 << 20);
        assert_eq!(
            scan.allocated,
            u128::from(file.metadata().unwrap().blocks()) * 512
        );
        assert_eq!(scan.errors, 0);
        let report = scan.report(&root, temp.path());
        assert!(report.output.contains(message(Key::ScanWarning)));
        assert!(report.output.contains(message(Key::SpaceFree)));
        assert!(report.publication.is_none());
    }

    #[test]
    fn folder_report_keeps_every_metric_in_one_row_even_with_control_characters() {
        let report = Inventory {
            files: 73623,
            logical: 2048,
            errors: 1,
            ..Inventory::default()
        }
        .report(Path::new("/data/a\tb\nc"), Path::new(""));
        assert_eq!(report.details, Some(ReportView::Folder));
        assert!(report.partial);
        let rows: Vec<_> = report.output.lines().collect();
        assert_eq!(rows.len(), 13);
        assert!(rows.iter().all(|line| line.matches('\t').count() == 1));
        assert!(rows[0].ends_with("/data/a b c"));
        assert!(rows[2].ends_with("\t73623"));
        assert!(report.output.contains("(2048 B)"));
    }

    #[test]
    fn preflight_warns_without_disclosing_attribute_names_or_values() {
        let temp = tempfile::tempdir().unwrap();
        let file = File::create(temp.path().join("notes")).unwrap();
        rustix::fs::fsetxattr(
            &file,
            "user.private-name",
            b"private-value",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        let scan = inventory(File::open(temp.path()).unwrap(), &AtomicBool::new(false)).unwrap();
        assert!(scan.attributes >= 1);
        let report = scan.report(temp.path(), Path::new(""));
        assert!(report.output.contains(message(Key::ScanWarning)));
        assert!(!report.output.contains("private-name"));
        assert!(!report.output.contains("private-value"));
    }

    #[test]
    fn preflight_rejects_linked_source_and_honors_cancellation() {
        let temp = tempfile::tempdir().unwrap();
        let link = temp.path().join("link");
        symlink(temp.path(), &link).unwrap();
        assert!(analyze(&link, Path::new(""), &AtomicBool::new(false)).is_err());
        let err = inventory(File::open(temp.path()).unwrap(), &AtomicBool::new(true))
            .err()
            .unwrap();
        assert_eq!(err, message(Key::Cancelled));
    }
}
