//! Compare immutable snapshots from open tabs without cloning the view state.
use super::{Browser, Entry, Key, message};
use crate::operations::Report;
use std::sync::atomic::{AtomicBool, Ordering};

impl Browser {
    pub(crate) fn comparison(
        &self,
        other: &Self,
        from: String,
        to: String,
        links_only: bool,
    ) -> impl FnOnce(&AtomicBool) -> Result<(Report, crate::operations::compare::Files), String>
    + Send
    + use<> {
        let stamps = [self.image_stamp, other.image_stamp];
        let left = self.entries.clone();
        let right = other.entries.clone();
        move |stop| {
            let cancelled = || {
                if stop.load(Ordering::Relaxed) {
                    Err(message(Key::Cancelled).to_owned())
                } else {
                    Ok(())
                }
            };
            cancelled()?;
            let mut files = crate::operations::compare::Files::new()?;
            files.stamps = stamps;
            for rows in [left, right] {
                rows.visit(|_, entry| {
                    cancelled()?;
                    if links_only && (entry.regular || entry.directory || !entry.selectable) {
                        return Ok(());
                    }
                    files.insert_sized(
                        std::path::Path::new(entry.path.as_ref()),
                        metadata_key(entry),
                        entry.size,
                    )
                })?;
                files.right = true;
            }
            let scope = if links_only {
                Key::LinksScope
            } else {
                Key::ComparisonScope
            };
            let report = files.filtered(from.as_ref(), to.as_ref(), stop, scope, None)?;
            Ok((report, files))
        }
    }
}

// Keep file type flags for selective extraction. Fold optional metadata into the key.
// Inode numbers are only meaningful inside a single image.
fn metadata_key(entry: &Entry) -> [u8; 32] {
    let mut key = [0; 32];
    key[0] = u8::from(entry.directory);
    key[1] = u8::from(entry.regular);
    key[2] = u8::from(!entry.directory && entry.selectable);
    if let Some(size) = entry.size {
        key[3] = 1;
        key[4..12].copy_from_slice(&size.to_le_bytes());
    }
    if let Some(mode) = &entry.modestring {
        key[12] = 1;
        key[13..13 + mode.len()].copy_from_slice(mode.as_bytes());
    }
    if let Some(extra) = &entry.extra {
        use sha2::{Digest, Sha256};
        let digest = Sha256::new()
            .chain_update(key)
            .chain_update(extra.as_ref())
            .finalize();
        key[3..].copy_from_slice(&digest[..29]);
    }
    key
}
#[test]
fn diff_uses_paths_not_inode_numbers_or_view_filters() {
    use super::Action;
    let mut a = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
        {"type":"file","name":"b","size":1},{"type":"file","name":"a","inode":9},
        {"type":"file","name":"gone\nfile"}]}}"#,
    )
    .unwrap();
    let b = Browser::parse(
        br#"{"root":{"type":"directory","inodes":[
        {"type":"file","name":"a","inode":7},{"type":"file","name":"new"},
        {"type":"file","name":"b","size":2}]}}"#,
    )
    .unwrap();
    a.update(Action::Search("nothing".into()));
    let (report, _) =
        a.comparison(&b, "left".into(), "right".into(), false)(&AtomicBool::new(false)).unwrap();
    assert!(
        report
            .output
            .contains("Matching\t1\nChanged\t1\nOnly in first\t1\nOnly in second\t1")
    );
    assert!(
        report
            .output
            .ends_with("Changed\tb  [1 B → 2 B]\nOnly in first\t\"gone\\nfile\"  [— → —]\nOnly in second\tnew  [— → —]")
    );
    assert!(a.comparison(&b, String::new(), String::new(), false)(&AtomicBool::new(true)).is_err());
}

#[test]
fn folder_sizes_in_source_json_do_not_change_comparisons_after_spilling() {
    let json = br#"{"root":{"type":"directory","inodes":[
      {"type":"directory","name":"dir","size":4096,"inodes":[
        {"type":"file","name":"nested","size":5}
      ]}
    ]}}"#;
    let ram = Browser::parse_with_budget(json.as_slice(), usize::MAX).unwrap();
    let disk = Browser::parse_with_budget(json.as_slice(), 0).unwrap();
    assert!(!ram.disk_backed() && disk.disk_backed());
    assert_eq!(ram.row(0).unwrap().unwrap().size, Some(5));
    assert_eq!(disk.row(0).unwrap().unwrap().size, Some(5));
    let (report, _) =
        ram.comparison(&disk, "left".into(), "right".into(), false)(&AtomicBool::new(false))
            .unwrap();
    assert!(report.output.contains("Matching\t2\nChanged\t0"));
}
