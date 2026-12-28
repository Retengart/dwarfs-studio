//! Typed DwarFS commands. Arguments are always passed directly to the executable.
mod attributes;
mod audit;
mod auto;
pub(crate) mod diagnostics;
pub(crate) mod duplicates;
pub(crate) mod filters;
pub use auto::Goal;
pub(crate) use auto::{benchmark, choose_level};
pub(crate) mod compare;
mod compare_views;
pub(crate) use compare_views::text_changes;
mod local_compare;
pub(crate) use compare::compare_content;
mod extract;
pub(crate) use extract::verify_manifest;
mod inspect;
mod integrity;
pub use integrity::ImageCheck;
mod mount;
pub(crate) use mount::unmount_selected;
mod pack;
mod preflight;
pub use attributes::valid_attribute_name;
use inspect::{bounded_report, inspect_input};
pub(crate) use inspect::{browse, export, original_size};
pub(crate) use preflight::analyze;
mod details;
#[cfg(test)]
mod integration;
pub use details::{DetailSection, size};
pub(crate) use details::{exact, row};
mod pack_progress;
mod pack_report;
pub(crate) mod trial;
pub use pack_progress::PackMetrics;
mod paths;
pub(crate) use paths::{batch_image, batch_output, temporary_index, temporary_sort_file};
mod preview;
pub use preview::FilePreview;
pub(crate) use preview::{MAX_FILE, export_file, read_file};
mod process;
mod tools;
pub(crate) use tools::Tools;
#[cfg(test)]
mod tests;

use crate::locale::{Key, PathKey};
use crate::locale::{message, with_path};
#[cfg(test)]
use inspect::{list_preview, write_report};
#[cfg(test)]
use paths::{destination, staging};
use paths::{publish, resolve};
use process::tool;
pub(crate) use process::{checked, image_damaged, read_error};
use rustix::fs::{Mode, OFlags, open};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

const MKDWARFS: &str = "/usr/bin/mkdwarfs";
const DWARFSCK: &str = "/usr/bin/dwarfsck";
const DWARFSEXTRACT: &str = "/usr/bin/dwarfsextract";
const DWARFS: &str = "/usr/bin/dwarfs";
const BWRAP: &str = "/usr/bin/bwrap";
#[derive(Clone, Debug)]
pub enum Export {
    Files,
    Raw,
    Json,
    Sha256,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Operation {
    Pack {
        source: PathBuf,
        output: PathBuf,
        level: u8,
    },
    Inspect {
        image: PathBuf,
        mode: Inspect,
    },
    Extract {
        image: PathBuf,
        output: PathBuf,
        pattern: String,
    },
    Mount {
        image: PathBuf,
        mountpoint: PathBuf,
    },
    Unmount {
        mountpoint: PathBuf,
    },
    EditAttribute {
        path: PathBuf,
        name: String,
        value: Option<String>,
    },
    Attributes {
        path: PathBuf,
        name: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Inspect {
    Summary,
    Raw,
    List,
    Verify,
    Sha256,
    Json,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReportView {
    Image(DetailSection),
    ReadError {
        title: Key,
        advice: Key,
    },
    Folder,
    Diagnostics,
    Queue {
        // A queue that stopped on an image error keeps the original log after the summary.
        log_start: Option<usize>,
    },
    Duplicates,
    Usage,
    Filters,
    Comparison {
        filter: Option<u8>,
        selectable: [bool; 2],
        counts: [u64; 4],
    },
    Trials,
    Lab {
        recommended: Option<Goal>,
    },
    Space,
}

#[derive(Debug, Clone)]
pub(crate) enum Publication {
    Image(PathBuf),
    RecoveryRequired(ImageCheck),
    Extraction {
        // None means extraction succeeded but the engine could not supply counts.
        skipped: Option<(u64, u64)>,
        restored: u64,
        verified: Option<u64>,
        archive_warning: bool,
        recovered: bool,
    },
    NoMatches,
}

#[derive(Debug, Clone)]
pub(crate) struct Report {
    pub(crate) details: Option<ReportView>,
    pub(crate) partial: bool,
    pub(crate) output: String,
    pub(crate) publication: Option<Publication>,
}

pub(crate) struct Update {
    pub(crate) pack: Option<PackMetrics>,
    pub(crate) output: String,
    pub(crate) percent: Option<u8>,
}

type Result<T> = std::result::Result<T, String>;

impl Operation {
    pub(crate) fn cancellable(&self) -> bool {
        !matches!(
            self,
            Self::Mount { .. } | Self::Unmount { .. } | Self::EditAttribute { .. }
        )
    }

    pub(crate) fn active_key(&self) -> Key {
        match self {
            Self::Pack { .. } => Key::RunningPack,
            Self::Inspect {
                mode: Inspect::Verify,
                ..
            } => Key::RunningVerify,
            Self::Inspect { .. } => Key::RunningInspect,
            Self::Extract { .. } => Key::RunningExtract,
            Self::Mount { .. } => Key::RunningMount,
            Self::Unmount { .. } => Key::RunningUnmount,
            Self::EditAttribute { .. } => Key::RunningWrite,
            Self::Attributes { .. } => Key::RunningRead,
        }
    }

    pub(crate) fn run(
        self,
        tools: &Tools,
        stop: &AtomicBool,
        on_update: &mut dyn FnMut(Update),
    ) -> Result<Report> {
        let mut publication = None;
        let output = match self {
            Self::Pack {
                source,
                output,
                level,
            } => {
                let (image, log) = pack::run(tools, &source, &output, level, stop, on_update)?;
                publication = Some(Publication::Image(image));
                log
            }
            Self::Inspect { image, mode } => {
                return inspect::run(tools, &image, mode, stop, on_update);
            }
            Self::Extract {
                image,
                output,
                pattern,
            } => {
                let (outcome, log) =
                    extract::run(tools, &image, &output, &pattern, stop, on_update)?;
                publication = Some(outcome);
                log
            }
            Self::Mount { image, mountpoint } => {
                mount::mount(tools, &image, &mountpoint, stop, on_update)?
            }
            Self::Unmount { mountpoint } => mount::unmount(&mountpoint, None, stop, on_update)?,
            Self::EditAttribute { path, name, value } => {
                attributes::edit(&path, &name, value.as_deref())?
            }
            Self::Attributes { path, name } => attributes::read(&path, name.as_deref())?,
        };
        Ok(Report {
            details: None,
            partial: false,
            output,
            publication,
        })
    }
}

// Identify the exact descriptor passed to the sandbox, not an earlier path lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImageStamp {
    device: u64,
    inode: u64,
    length: u64,
    changed: (i64, i64),
    modified: (i64, i64),
}

impl ImageStamp {
    pub(crate) fn from_metadata(m: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: m.dev(),
            inode: m.ino(),
            length: m.len(),
            changed: (m.ctime(), m.ctime_nsec()),
            modified: (m.mtime(), m.mtime_nsec()),
        }
    }

    pub(crate) fn verify(self, path: &Path) -> Result<()> {
        if path
            .metadata()
            .is_ok_and(|m| m.is_file() && Self::from_metadata(&m) == self)
        {
            Ok(())
        } else {
            Err(message(Key::ComparisonChanged).into())
        }
    }
}

fn sandbox(tools: &Tools, program: &str, image: &Path, writable: Option<&Path>) -> Result<Command> {
    sandbox_with_identity(tools, program, image, writable, false).map(|(cmd, _)| cmd)
}
fn sandbox_with_identity(
    tools: &Tools,
    program: &str,
    image: &Path,
    writable: Option<&Path>,
    proc_fd: bool,
) -> Result<(Command, ImageStamp)> {
    let image = resolve(image)?;
    let fd = open(
        &image,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| format!("{}: {e}", image.display()))?;
    let image_file = fs::File::from(fd);
    let metadata = image_file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err(with_path(PathKey::RegularImage, &image));
    }
    let mut cmd = tool(BWRAP);
    cmd.stdin(image_file);
    cmd.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--size",
        "33554432",
        "--tmpfs",
        "/tmp",
    ])
    .arg("--ro-bind")
    .arg(tools.path(program)?)
    .args([program, "--ro-bind-fd", "0", "/input.dwarfs"]);
    // Raw metadata needs a filename for the existing stdout pipe in the private PID namespace.
    if proc_fd {
        cmd.args(["--proc", "/proc"]);
    }
    if let Some(dir) = writable {
        cmd.arg("--bind").arg(dir).arg("/output");
    }
    cmd.arg("--").arg(program);
    Ok((cmd, ImageStamp::from_metadata(&metadata)))
}

impl Operation {
    // Show logical paths for staged outputs. The sandbox still receives private paths.
    pub(crate) fn preview(&self, tools: &Tools) -> Result<String> {
        let cmd = match self {
            Self::Pack {
                source,
                output,
                level,
            } => {
                let mut cmd = Command::new("mkdwarfs");
                pack::pack_args(&mut cmd, tools, source, output, *level)?;
                pack::input_files(&tools.options, &mut cmd, None)?;
                if tools.options.verify_pack {
                    let check = inspect::preview(&tools.pack_checker(), output, Inspect::Verify)?;
                    return Ok(format!("{cmd:?}\n{check:?}"));
                }
                cmd
            }
            Self::Inspect { mode, image } => inspect::preview(tools, image, *mode)?,
            Self::Extract {
                pattern,
                image,
                output,
            } => {
                let mut cmd = Command::new("dwarfsextract");
                extract::extract_args(&mut cmd, tools, pattern, image, output)?;
                let o = &tools.options;
                let mut preview = String::new();
                if o.verify_before_extract {
                    let check = inspect::preview(tools, image, Inspect::Verify)?;
                    preview.push_str(&format!("{check:?}\n"));
                }
                if o.archive.is_empty() && o.directories_only {
                    return Ok(format!(
                        "{preview}{}: {image:?} → {output:?} {:?}",
                        message(Key::ExtractDirectoriesOnly),
                        tools.patterns
                    ));
                }
                preview.push_str(&format!("{cmd:?}"));
                if o.archive.is_empty() {
                    for (enabled, key) in [
                        (o.verify_extract, Key::ExtractVerify),
                        (o.private_extract, Key::ExtractPrivate),
                        (o.reset_times, Key::ExtractResetTimes),
                    ] {
                        if enabled {
                            preview.push('\n');
                            preview.push_str(message(key));
                        }
                    }
                }
                return Ok(preview);
            }
            Self::Mount { image, mountpoint } => {
                let mut cmd = Command::new("dwarfs");
                cmd.arg(image)
                    .arg(mountpoint)
                    .arg("-o")
                    .arg(tools.options.mount()?);
                cmd
            }
            Self::Unmount { mountpoint } => {
                let mut cmd = Command::new("fusermount3");
                cmd.args(["-u", "--"]).arg(mountpoint);
                cmd
            }
            _ => return Ok(String::new()),
        };
        Ok(format!("{cmd:?}"))
    }
}
