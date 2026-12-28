//! Tool selection is fixed at build time. Never fall back to a binary from PATH.
use super::{Result, tool};
use std::{path::PathBuf, process::Command};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Tools {
    pub(crate) options: crate::advanced::Options,
    pub(crate) patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) selected_image: Option<super::ImageStamp>,
    #[serde(skip)]
    pub(crate) checks: super::integrity::History,
    // Only the foreground confirmation can authorize one specific extraction.
    #[serde(skip)]
    pub(crate) recovery: Option<super::ImageCheck>,
    #[cfg(feature = "bundled")]
    #[serde(skip)]
    directory: std::sync::Arc<std::sync::OnceLock<Result<tempfile::TempDir>>>,
}

impl Tools {
    // The open image's offset, cache and checksum settings do not describe the new image.
    pub(super) fn pack_checker(&self) -> Self {
        let mut checker = self.clone();
        // Packaging verifies a temporary file before renaming it.
        checker.checks = Default::default();
        checker.recovery = None;
        checker.options = crate::advanced::Options {
            workers: self.options.workers.clone(),
            ..Default::default()
        };
        checker
    }
    #[cfg(feature = "bundled")]
    pub(crate) fn share_directory(&mut self, tools: &Self) {
        self.directory = tools.directory.clone();
    }

    #[cfg(not(feature = "bundled"))]
    pub(super) fn path(&self, program: &str) -> Result<PathBuf> {
        Ok(PathBuf::from(program))
    }

    #[cfg(feature = "bundled")]
    pub(super) fn path(&self, _program: &str) -> Result<PathBuf> {
        self.directory
            .get_or_init(unpack)
            .as_ref()
            .map(|dir| dir.path().join("dwarfs-universal"))
            .map_err(Clone::clone)
    }

    pub(crate) fn command(&self, program: &str) -> Result<Command> {
        use std::os::unix::process::CommandExt;
        // Universal dispatches by argv[0]. The sandbox bind uses the same name.
        let mut cmd = tool(self.path(program)?);
        cmd.arg0(program);
        Ok(cmd)
    }
}

#[cfg(feature = "bundled")]
fn unpack() -> Result<tempfile::TempDir> {
    use std::{fs, io::Write, os::unix::fs::PermissionsExt};
    let parent = std::env::temp_dir()
        .canonicalize()
        .map_err(|e| e.to_string())?;
    super::paths::trusted_directory(&parent, true)?;
    let dir = tempfile::Builder::new()
        .prefix("dwarfs-studio-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let mut file =
        fs::File::create_new(dir.path().join("dwarfs-universal")).map_err(|e| e.to_string())?;
    file.write_all(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/dwarfs-universal"
    )))
    .map_err(|e| e.to_string())?;
    file.set_permissions(fs::Permissions::from_mode(0o500))
        .map_err(|e| e.to_string())?;
    Ok(dir)
}

#[cfg(all(test, feature = "bundled"))]
#[test]
fn failed_unpack_still_reports_other_diagnostics() {
    let tools = Tools::default();
    assert!(tools.directory.set(Err("unpack failed".into())).is_ok());
    let report = super::diagnostics::run(
        &tools,
        Some(("sample GPU".into(), false)),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert!(report.partial);
    assert!(report.output.contains("Sandbox test\tUnavailable"));
    assert!(report.output.contains("FUSE device access\t"));
    assert!(report.output.contains("sample GPU"));
}
