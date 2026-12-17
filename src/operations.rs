//! Typed DwarFS commands. Arguments are always passed directly to the executable.
#[cfg(test)]
mod integration;
mod paths;
mod process;
#[cfg(test)]
mod tests;

use crate::locale::{Key, PathKey};
use crate::locale::{message, with_path};
use paths::{destination, existing, publish, resolve, staging, trusted_directory, trusted_owner};
use process::{Capture, checked, log_preview, read_command, tool};
use rustix::fs::{Mode, OFlags, XattrFlags, fremovexattr, fsetxattr, open};
use std::{
    fs,
    io::Write,
    ops::ControlFlow,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

const MKDWARFS: &str = "/usr/bin/mkdwarfs";
const DWARFSCK: &str = "/usr/bin/dwarfsck";
const DWARFSEXTRACT: &str = "/usr/bin/dwarfsextract";
const DWARFS: &str = "/usr/bin/dwarfs";
const PXATTR: &str = "/usr/bin/pxattr";
const BWRAP: &str = "/usr/bin/bwrap";
#[derive(Clone, Debug)]
pub enum Export {
    Files,
    Json,
    Sha256,
}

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

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Inspect {
    Summary,
    List,
    Verify,
    Sha256,
    Json,
}

#[derive(Debug, Clone)]
pub(crate) struct Report {
    pub(crate) partial: bool,
    pub(crate) output: String,
    pub(crate) image: Option<PathBuf>,
}

pub(crate) struct Update {
    pub(crate) output: String,
    pub(crate) percent: Option<u8>,
}

type Result<T> = std::result::Result<T, String>;

pub(crate) fn valid_attribute_name(name: &str) -> bool {
    name.strip_prefix("user.")
        .is_some_and(|suffix| !suffix.is_empty())
        && name.len() <= 255
        && !name.chars().any(char::is_control)
}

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
        stop: &AtomicBool,
        on_update: &mut dyn FnMut(Update),
    ) -> Result<Report> {
        let mut published_image = None;
        let output = match self {
            Self::Pack {
                source,
                output,
                level,
            } => {
                // Refuse shared or replaceable components before resolving the input.
                let source = std::path::absolute(source).map_err(|e| e.to_string())?;
                trusted_directory(&source, false)?;
                let source = existing(&source, true)?;
                let output = destination(&output)?;
                if output.starts_with(&source) {
                    return Err(message(Key::OutsideSource).into());
                }
                let stage = staging(&output)?;
                let image = stage.path().join("image.dwarfs");
                let mut cmd = tool(MKDWARFS);
                cmd.arg("--input")
                    .arg(source)
                    .arg("--output")
                    .arg(&image)
                    .arg("--compress-level")
                    .arg(level.to_string())
                    .args(["--progress", "simple"]);
                let log = checked(cmd, stop, true, on_update)?;
                publish(&image, &output, stop)?;
                let log = format!("{}\n\n{log}", with_path(PathKey::Saved, &output));
                published_image = Some(output);
                log
            }
            Self::Inspect { image, mode } => {
                let cmd = inspect_command(&image, mode)?;
                if matches!(mode, Inspect::List) {
                    return list_preview(cmd, stop);
                }
                let log = checked(cmd, stop, false, on_update)?;
                if log.is_empty() {
                    match mode {
                        Inspect::List => message(Key::EmptyImage).into(),
                        Inspect::Verify => message(Key::Verified).into(),
                        Inspect::Json | Inspect::Sha256 | Inspect::Summary => {
                            message(Key::ImageRead).into()
                        }
                    }
                } else {
                    log
                }
            }
            Self::Extract {
                image,
                output,
                pattern,
            } => {
                let output = destination(&output)?;
                let stage = staging(&output)?;
                let data = stage.path().join("data");
                fs::create_dir(&data)
                    .map_err(|e| format!("{}: {e}", message(Key::TemporaryFolder)))?;
                let mut cmd = sandbox(DWARFSEXTRACT, &image, Some(&data))?;
                cmd.args([
                    "--input",
                    "/input.dwarfs",
                    "--output",
                    "/output",
                    "--skip-devices",
                    "--skip-specials",
                    "--cache-size",
                    "128m",
                    "--stdout-progress",
                ]);
                if !pattern.is_empty() {
                    cmd.arg(format!("--pattern={pattern}"));
                }
                let log = checked(cmd, stop, true, on_update)?;
                publish(&data, &output, stop)?;
                format!("{}\n\n{log}", with_path(PathKey::Extracted, &output))
            }
            Self::Mount { image, mountpoint } => {
                let image = existing(&image, false)?;
                let mountpoint = existing(&mountpoint, true)?;
                if let Some(parent) = image.parent() {
                    trusted_directory(parent, true)?;
                }
                let info = image.symlink_metadata().map_err(|e| e.to_string())?;
                if !info.is_file() || !trusted_owner(&info) || info.mode() & 0o022 != 0 {
                    return Err(message(Key::ProtectedImage).into());
                }
                if let Some(parent) = mountpoint.parent() {
                    trusted_directory(parent, false)?;
                }
                trusted_directory(&mountpoint, false)?;
                if mount_type(&mountpoint, stop)?.is_some() {
                    return Err(message(Key::BusyMount).into());
                }
                if fs::read_dir(&mountpoint)
                    .map_err(|e| format!("{}: {e}", message(Key::MountPoint)))?
                    .next()
                    .is_some()
                {
                    return Err(message(Key::EmptyMount).into());
                }
                let mut cmd = tool(DWARFS);
                cmd.arg(image)
                    .arg(&mountpoint)
                    .args(["-o", "ro,nosuid,nodev,noexec"]);
                checked(cmd, stop, false, on_update)?;
                if mount_type(&mountpoint, stop)?.as_deref() != Some("fuse.dwarfs") {
                    return Err(message(Key::MissingMount).into());
                }
                with_path(PathKey::Mounted, &mountpoint)
            }
            Self::Unmount { mountpoint } => {
                let mountpoint = existing(&mountpoint, true)?;
                if let Some(parent) = mountpoint.parent() {
                    trusted_directory(parent, false)?;
                }
                if mount_type(&mountpoint, stop)?.as_deref() != Some("fuse.dwarfs") {
                    return Err(message(Key::SingleMount).into());
                }
                let mut cmd = tool("/usr/bin/fusermount3");
                cmd.args(["-u", "--"]).arg(&mountpoint);
                checked(cmd, stop, false, on_update)?;
                with_path(PathKey::Unmounted, &mountpoint)
            }
            Self::EditAttribute { path, name, value } => {
                if !valid_attribute_name(&name) {
                    return Err(message(Key::UserOnly).into());
                }
                let path = std::path::absolute(path).map_err(|e| e.to_string())?;
                trusted_directory(
                    path.parent().ok_or_else(|| path.display().to_string())?,
                    false,
                )?;
                let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
                if !(meta.is_dir() || meta.is_file()) || !trusted_owner(&meta) {
                    return Err(message(Key::OwnFile).into());
                }
                // Keep values out of the system-wide process argument list. Pin the
                // checked inode so a late path change cannot redirect an edit.
                let fd = open(
                    &path,
                    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|e| e.to_string())?;
                let file = fs::File::from(fd);
                let actual = file.metadata().map_err(|e| e.to_string())?;
                if (meta.dev(), meta.ino()) != (actual.dev(), actual.ino())
                    || !trusted_owner(&actual)
                {
                    return Err(message(Key::OwnFile).into());
                }
                if let Some(value) = value {
                    fsetxattr(&file, name.as_str(), value.as_bytes(), XattrFlags::empty())
                } else {
                    fremovexattr(&file, name.as_str())
                }
                .map_err(|e| e.to_string())?;
                message(Key::Updated).into()
            }
            Self::Attributes { path, name } => {
                let path = resolve(&path)?;
                let mut cmd = tool(PXATTR);
                cmd.arg("--path").arg(path);
                if let Some(name) = name {
                    if name.is_empty() {
                        return Err(message(Key::NameRequired).into());
                    }
                    cmd.arg(format!("--get={name}"));
                } else {
                    cmd.arg("--list");
                }
                let log = checked(cmd, stop, false, on_update)?;
                if log.is_empty() {
                    message(Key::NoOutput).into()
                } else {
                    log
                }
            }
        };
        Ok(Report {
            partial: false,
            output,
            image: published_image,
        })
    }
}

fn sandbox(program: &str, image: &Path, writable: Option<&Path>) -> Result<Command> {
    let image = resolve(image)?;
    let fd = open(
        &image,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| format!("{}: {e}", image.display()))?;
    let image_file = fs::File::from(fd);
    if !image_file.metadata().map_err(|e| e.to_string())?.is_file() {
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
    .args([
        "--ro-bind",
        program,
        program,
        "--ro-bind-fd",
        "0",
        "/input.dwarfs",
    ]);
    if let Some(dir) = writable {
        cmd.arg("--bind").arg(dir).arg("/output");
    }
    cmd.arg("--").arg(program);
    Ok(cmd)
}

fn inspect_command(image: &Path, mode: Inspect) -> Result<Command> {
    let mut cmd = sandbox(DWARFSCK, image, None)?;
    cmd.args([
        "--input",
        "/input.dwarfs",
        "--num-workers",
        "4",
        "--cache-size",
        "128m",
    ]);
    match mode {
        Inspect::Summary => {}
        Inspect::Json => {
            cmd.arg("--json");
        }
        Inspect::Sha256 => {
            cmd.args(["--checksum", "sha256", "--quiet"]);
        }
        Inspect::List => {
            cmd.args(["--list", "--quiet"]);
        }
        Inspect::Verify => {
            cmd.args(["--check-integrity", "--quiet"]);
        }
    }

    Ok(cmd)
}

fn list_preview(cmd: Command, stop: &AtomicBool) -> Result<Report> {
    let mut bytes = Vec::new();
    let partial = process::stream_report(cmd, stop, |chunk| {
        let keep = chunk.len().min(process::LIMIT - bytes.len());
        bytes.extend_from_slice(&chunk[..keep]);
        Ok(if keep < chunk.len() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        })
    })?
    .is_break();
    let output = if bytes.is_empty() {
        message(Key::EmptyImage).to_owned()
    } else {
        log_preview(&bytes, partial, false)
    };
    Ok(Report {
        partial,
        output,
        image: None,
    })
}

fn write_report(cmd: Command, stop: &AtomicBool, writer: &mut impl Write) -> Result<()> {
    let _ = process::stream_report(cmd, stop, |chunk| {
        writer.write_all(chunk)?;
        Ok(ControlFlow::Continue(()))
    })?;
    writer
        .flush()
        .map_err(|e| format!("{}: {e}", message(Key::WriteReport)))
}

pub(crate) fn export(image: &Path, kind: Export, path: &Path, stop: &AtomicBool) -> Result<Report> {
    let output = destination(path)?;
    let stage = staging(&output)?;
    let file = stage.path().join("report");
    let mode = match kind {
        Export::Files => Inspect::List,
        Export::Json => Inspect::Json,
        Export::Sha256 => Inspect::Sha256,
    };
    let cmd = inspect_command(image, mode)?;
    let mut report = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&file)
        .map_err(|e| e.to_string())?;
    write_report(cmd, stop, &mut report)?;
    report
        .sync_all()
        .map_err(|e| format!("{}: {e}", message(Key::WriteReport)))?;
    drop(report);
    publish(&file, &output, stop)?;
    Ok(Report {
        partial: false,
        image: None,
        output: with_path(PathKey::Exported, &output),
    })
}

fn mount_type(path: &Path, stop: &AtomicBool) -> Result<Option<String>> {
    let mut cmd = tool("/usr/bin/findmnt");
    cmd.args([
        "--noheadings",
        "--raw",
        "--output",
        "FSTYPE",
        "--mountpoint",
    ])
    .arg(path);
    let (status, bytes, truncated) = read_command(cmd, stop, Capture::Merged, false, |_, _| {})?;
    let log = log_preview(&bytes, truncated, false);
    if status.success() {
        Ok(Some(log))
    } else if status.code() == Some(1) && log.is_empty() {
        Ok(None)
    } else {
        Err(format!("findmnt ({status}): {log}"))
    }
}

pub(crate) fn pick_path(
    option: &str,
    initial: &str,
    filter: Option<&str>,
    stop: &AtomicBool,
) -> Result<Option<String>> {
    let start = if initial.is_empty() {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"))
    } else {
        std::path::absolute(initial).map_err(|e| format!("{}: {e}", message(Key::InitialFolder)))?
    };
    let mut cmd = Command::new("/usr/bin/kdialog");
    cmd.stdin(Stdio::null());
    cmd.args(["--title", "DwarFS", option]).arg(start);
    if let Some(filter) = filter {
        cmd.arg(filter);
    }
    let (status, bytes, truncated) = read_command(cmd, stop, Capture::Output, false, |_, _| {})?;
    if status.code() == Some(1) && bytes.is_empty() {
        return Ok(None);
    }
    if !status.success() || truncated {
        return Err(format!("{} ({status}).", message(Key::PickerError)));
    }
    let text = String::from_utf8(bytes).map_err(|_| message(Key::Utf8).to_owned())?;
    let path = text.strip_suffix('\n').unwrap_or(&text);
    Ok((!path.is_empty()).then(|| path.to_owned()))
}
