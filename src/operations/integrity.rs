//! Results belong to the opened image and offset, never just to its file name.
use super::process::{ImageFault, image_fault};
use super::{ImageStamp, Inspect, Key, Result, Tools, Update, message};
use crate::library;
use sha2::{Digest, Sha256};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

// Keep paths and raw file metadata out of the private history. This identifies
// a check, not the contents of the image. An explicit check always reads it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImageCheck([u8; 32]);

impl ImageCheck {
    fn new(tools: &Tools, stamp: ImageStamp) -> Result<Self> {
        let id =
            serde_json::to_vec(&(stamp, tools.options.offset()?)).map_err(|e| e.to_string())?;
        Ok(Self(Sha256::digest(id).into()))
    }
}

type Records = Vec<(ImageCheck, bool)>;
// Each record occupies at most 140 bytes, below the 1 MiB settings limit in total.
const MAX_CHECKS: usize = 4096;

#[derive(Clone, Default)]
pub(crate) struct History {
    pub(crate) path: Option<PathBuf>,
    session: Arc<Mutex<Records>>,
}

impl History {
    fn lookup(&self, id: ImageCheck) -> Result<Option<bool>> {
        let find = |records: &Records| records.iter().find(|r| r.0 == id).map(|r| r.1);
        let local = find(&self.session.lock().unwrap());
        if local == Some(false) {
            return Ok(local);
        }
        let Some(path) = &self.path else {
            return Ok(local);
        };
        let records = library::read(path).map_err(|_| message(Key::CheckHistoryUnavailable))?;
        Ok(find(&records).or(local))
    }

    fn record(&self, id: ImageCheck, passed: bool) -> io::Result<()> {
        let update = |records: &mut Records| {
            records.retain(|record| record.0 != id);
            records.drain(..records.len().saturating_sub(MAX_CHECKS - 1));
            records.push((id, passed));
        };
        update(&mut self.session.lock().unwrap());
        if let Some(path) = &self.path {
            let _lock = library::lock_file(path)?;
            let mut records = library::read(path)?;
            update(&mut records);
            library::write(path, &records)?;
        }
        Ok(())
    }
}

pub(super) fn verify(
    tools: &Tools,
    image: &Path,
    expected: Option<ImageStamp>,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let (cmd, stamp) = super::inspect::pinned_command(tools, image, Inspect::Verify)?;
    if expected.is_some_and(|target| target != stamp) {
        return Err(message(Key::CheckImageChanged).into());
    }
    let result = super::checked(cmd, stop, false, on_update);
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    stamp
        .verify(image)
        .map_err(|_| message(Key::CheckImageChanged))?;
    // Not being able to start the sandbox or locate a filesystem at a given
    // offset is not evidence that the image failed a block check.
    if let Err(error) = &result
        && !matches!(
            image_fault(error),
            Some(ImageFault::Integrity | ImageFault::Truncated)
        )
    {
        return result;
    }
    let id = ImageCheck::new(tools, stamp)?;
    let saved = tools.checks.record(id, result.is_ok()).is_ok();
    let report = |mut text: String| {
        if !saved {
            text.push('\n');
            text.push_str(message(Key::CheckHistoryNotSaved));
        }
        text
    };
    match result {
        Ok(log) if log.is_empty() => Ok(report(message(Key::Verified).into())),
        Ok(log) => Ok(report(log)),
        Err(log) => Err(report(log)),
    }
}

pub(super) enum Access {
    Allow(Option<String>),
    Confirm(ImageCheck),
    Recover,
}

pub(super) fn before_extract(
    tools: &Tools,
    image: &Path,
    stamp: ImageStamp,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<Access> {
    if tools.options.verify_before_extract {
        on_update(Update {
            output: message(Key::RunningVerify).into(),
            percent: None,
            pack: None,
        });
        let report = verify(tools, image, Some(stamp), stop, on_update)?;
        return Ok(Access::Allow(Some(report)));
    }
    let id = ImageCheck::new(tools, stamp)?;
    if let Some(confirmed) = tools.recovery {
        if confirmed != id {
            return Err(message(Key::CheckImageChanged).into());
        }
        return Ok(Access::Recover);
    }
    Ok(match tools.checks.lookup(id)? {
        Some(false) => Access::Confirm(id),
        Some(true) => Access::Allow(Some(message(Key::ImageVerifiedEarlier).into())),
        None => Access::Allow(None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_bound_to_the_file_version_and_normalized_offset() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let stamp = || ImageStamp::from_metadata(&file.as_file().metadata().unwrap());
        let mut tools = Tools::default();
        tools.options.offset = "1024".into();
        let id = ImageCheck::new(&tools, stamp()).unwrap();
        tools.options.offset = "01024".into();
        assert_eq!(id, ImageCheck::new(&tools, stamp()).unwrap());
        tools.options.offset.clear();
        assert_ne!(id, ImageCheck::new(&tools, stamp()).unwrap());
        tools.options.offset = "1024".into();
        file.as_file().set_len(10).unwrap();
        assert_ne!(id, ImageCheck::new(&tools, stamp()).unwrap());
    }

    #[test]
    fn windows_merge_results_and_a_failed_write_cannot_discard_a_known_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("integrity.json");
        let open = || History {
            path: Some(path.clone()),
            ..Default::default()
        };
        let first = open();
        let second = open();
        let a = ImageCheck([1; 32]);
        let b = ImageCheck([2; 32]);
        first.record(a, true).unwrap();
        second.record(b, false).unwrap();
        assert_eq!(open().lookup(a).unwrap(), Some(true));
        assert_eq!(first.lookup(b).unwrap(), Some(false));
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::write(&path, "invalid").unwrap();
        assert!(first.record(a, false).is_err());
        assert_eq!(first.lookup(a).unwrap(), Some(false));
        assert!(open().lookup(a).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "invalid");
    }
}
