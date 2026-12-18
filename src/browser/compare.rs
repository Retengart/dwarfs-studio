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
    ) -> impl FnOnce(&AtomicBool) -> Result<Report, String> + Send + use<> {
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
            for rows in [left, right] {
                rows.visit(|_, entry| {
                    cancelled()?;
                    files.insert(
                        std::path::Path::new(entry.path.as_ref()),
                        metadata_key(entry),
                    )
                })?;
                files.right = true;
            }
            files.report(from.as_ref(), to.as_ref(), stop, Key::ComparisonScope)
        }
    }
}

// A fixed-width, lossless key for the fields shown in metadata comparison.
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
    let report = a.comparison(&b, "left".into(), "right".into())(&AtomicBool::new(false)).unwrap();
    assert!(
        report
            .output
            .contains("Matching\t1\nChanged\t1\nOnly in first\t1\nOnly in second\t1")
    );
    assert!(
        report
            .output
            .ends_with("Changed\tb\nOnly in first\t\"gone\\nfile\"\nOnly in second\tnew")
    );
    assert!(a.comparison(&b, String::new(), String::new())(&AtomicBool::new(true)).is_err());
}
