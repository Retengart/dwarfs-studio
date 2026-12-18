//! Typed DwarFS commands. Arguments are always passed directly to the executable.
mod details;
#[cfg(test)]
mod integration;
pub use details::{DetailSection, size};
mod pack_progress;
pub use pack_progress::PackMetrics;
mod paths;
mod preview;
pub use preview::FilePreview;
pub(crate) use preview::read_file;
mod process;
mod tools;
pub(crate) use tools::Tools;
#[cfg(test)]
mod tests;

use crate::locale::{Key, PathKey};
use crate::locale::{message, with_path};
use paths::{destination, existing, publish, resolve, staging, trusted_directory, trusted_owner};
pub(crate) use process::checked;
use process::{log_preview, read_command, tool};
use rustix::fs::{Mode, OFlags, XattrFlags, fremovexattr, fsetxattr, open};
use std::{
    fs,
    io::Write,
    ops::ControlFlow,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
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

#[derive(serde::Serialize, serde::Deserialize)]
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

#[derive(Debug, Clone)]
pub(crate) struct Report {
    pub(crate) details: Option<DetailSection>,
    pub(crate) partial: bool,
    pub(crate) output: String,
    pub(crate) image: Option<PathBuf>,
}

pub(crate) struct Update {
    pub(crate) pack: Option<PackMetrics>,
    pub(crate) output: String,
    pub(crate) percent: Option<u8>,
}

type Result<T> = std::result::Result<T, String>;

pub fn valid_attribute_name(name: &str) -> bool {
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
        tools: &Tools,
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
                if !tools.options.recompress {
                    trusted_directory(&source, false)?;
                }
                let source = existing(&source, !tools.options.recompress)?;
                let output = destination(&output)?;
                if output.starts_with(&source) {
                    return Err(message(Key::OutsideSource).into());
                }
                let stage = staging(&output)?;
                let image = stage.path().join("image.dwarfs");
                let mut cmd = if tools.options.recompress {
                    sandbox(tools, MKDWARFS, &source, Some(stage.path()))?
                } else {
                    tools.command(MKDWARFS)?
                };
                if cfg!(feature = "bundled") && Path::new(cmd.get_program()).starts_with(&source) {
                    return Err(message(Key::OutsideSource).into());
                }
                let (input, target) = if tools.options.recompress {
                    (
                        Path::new("/input.dwarfs"),
                        Path::new("/output/image.dwarfs"),
                    )
                } else {
                    (source.as_path(), image.as_path())
                };
                pack_args(&mut cmd, tools, input, target, level)?;
                tools.options.input_files(&mut cmd, Some((input, stop)))?;
                let log = process::checked_pack(cmd, stop, &image, &output, on_update)?;
                let log = format!("{}\n\n{log}", with_path(PathKey::Saved, &output));
                published_image = Some(output);
                log
            }
            Self::Inspect { image, mode } => {
                if matches!(mode, Inspect::Summary) {
                    return DetailSection::Overview.load(tools, &image, stop);
                }
                let cmd = inspect_command(tools, &image, mode)?;
                if matches!(mode, Inspect::List | Inspect::Raw) {
                    return list_preview(cmd, stop);
                }
                let log = checked(cmd, stop, false, on_update)?;
                if log.is_empty() {
                    match mode {
                        Inspect::List => message(Key::EmptyImage).into(),
                        Inspect::Verify => message(Key::Verified).into(),
                        Inspect::Raw | Inspect::Json | Inspect::Sha256 | Inspect::Summary => {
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
                let writable = if tools.options.archive.is_empty() {
                    fs::create_dir(&data)
                        .map_err(|e| format!("{}: {e}", message(Key::TemporaryFolder)))?;
                    &data
                } else {
                    stage.path()
                };
                let mut cmd = sandbox(tools, DWARFSEXTRACT, &image, Some(writable))?;
                let target = if tools.options.archive.is_empty() {
                    "/output"
                } else {
                    "/output/data"
                };
                extract_args(
                    &mut cmd,
                    tools,
                    &pattern,
                    Path::new("/input.dwarfs"),
                    Path::new(target),
                )?;
                let log = checked(cmd, stop, true, on_update)?;
                let metadata = data.symlink_metadata().map_err(|e| e.to_string())?;
                if !(if tools.options.archive.is_empty() {
                    metadata.is_dir()
                } else {
                    metadata.is_file() && metadata.len() > 0
                }) {
                    return Err(message(Key::InvalidOutput).into());
                }
                publish(&data, &output, stop)?;
                format!("{}\n\n{log}", with_path(PathKey::Extracted, &output))
            }
            Self::Mount { image, mountpoint } => {
                let image = existing(&image, false)?;
                if let Some(parent) = image.parent() {
                    trusted_directory(parent, true)?;
                }
                let info = image.symlink_metadata().map_err(|e| e.to_string())?;
                if !info.is_file() || !trusted_owner(&info) || info.mode() & 0o022 != 0 {
                    return Err(message(Key::ProtectedImage).into());
                }
                let flags = tools.options.mount()?;
                let mountpoint = paths::mount_directory(&mountpoint)?;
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
                let mut cmd = tools.command(DWARFS)?;
                cmd.arg(image).arg(&mountpoint).arg("-o").arg(flags);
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
                // Linux limits both the name list and a single value to 64 KiB.
                let mut bytes = vec![0; 65536];
                let n = if let Some(name) = name {
                    if name.is_empty() {
                        return Err(message(Key::NameRequired).into());
                    }
                    rustix::fs::getxattr(&path, name.as_str(), &mut bytes[..])
                } else {
                    let n =
                        rustix::fs::listxattr(&path, &mut bytes[..]).map_err(|e| e.to_string())?;
                    for b in &mut bytes[..n] {
                        if *b == 0 {
                            *b = b'\n';
                        }
                    }
                    Ok(n)
                }
                .map_err(|e: rustix::io::Errno| e.to_string())?;
                let log = log_preview(&bytes[..n.min(process::LIMIT)], n > process::LIMIT, false);
                if log.is_empty() {
                    message(Key::NoOutput).into()
                } else {
                    log
                }
            }
        };
        Ok(Report {
            details: None,
            partial: false,
            output,
            image: published_image,
        })
    }
}

fn sandbox(tools: &Tools, program: &str, image: &Path, writable: Option<&Path>) -> Result<Command> {
    sandbox_command(tools, program, image, writable, false)
}
fn sandbox_command(
    tools: &Tools,
    program: &str,
    image: &Path,
    writable: Option<&Path>,
    proc_fd: bool,
) -> Result<Command> {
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
    Ok(cmd)
}

fn inspect_command(tools: &Tools, image: &Path, mode: Inspect) -> Result<Command> {
    let mut cmd = sandbox_command(tools, DWARFSCK, image, None, mode == Inspect::Raw)?;
    inspect_args(&mut cmd, tools, mode, Path::new("/input.dwarfs"))?;
    Ok(cmd)
}
fn inspect_input(cmd: &mut Command, tools: &Tools, image: &Path) -> Result<()> {
    cmd.arg("--input").arg(image);
    tools.options.inspect(cmd)
}
fn inspect_args(cmd: &mut Command, tools: &Tools, mode: Inspect, image: &Path) -> Result<()> {
    inspect_input(cmd, tools, image)?;
    match mode {
        Inspect::Raw => {
            cmd.args(["--export-metadata", "/proc/self/fd/1", "--quiet"]);
        }
        Inspect::Summary => DetailSection::Overview.args(cmd),
        Inspect::Json => {
            cmd.arg("--json");
        }
        Inspect::Sha256 => {
            cmd.args(["--checksum", tools.options.checksum.as_str(), "--quiet"]);
        }
        Inspect::List => {
            cmd.args(["--list", "--quiet"]);
        }
        Inspect::Verify => {
            cmd.args(["--check-integrity", "--quiet"]);
        }
    }

    Ok(())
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
        details: None,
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

pub(crate) fn export(
    tools: &Tools,
    image: &Path,
    kind: Export,
    path: &Path,
    stop: &AtomicBool,
) -> Result<Report> {
    let output = destination(path)?;
    let stage = staging(&output)?;
    let file = stage.path().join("report");
    let mode = match kind {
        Export::Files => Inspect::List,
        Export::Raw => Inspect::Raw,
        Export::Json => Inspect::Json,
        Export::Sha256 => Inspect::Sha256,
    };
    let cmd = inspect_command(tools, image, mode)?;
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
        details: None,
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
    let (status, bytes, truncated) = read_command(cmd, stop, false, None, &mut |_| {})?;
    let log = log_preview(&bytes, truncated, false);
    if status.success() {
        Ok(Some(log))
    } else if status.code() == Some(1) && log.is_empty() {
        Ok(None)
    } else {
        Err(format!("findmnt ({status}): {log}"))
    }
}

fn pack_args(
    cmd: &mut Command,
    tools: &Tools,
    source: &Path,
    output: &Path,
    level: u8,
) -> Result<()> {
    cmd.arg("--input")
        .arg(source)
        .arg("--output")
        .arg(output)
        .arg("--compress-level")
        .arg(level.to_string())
        .args(["--progress", "ascii"]);
    tools.options.pack(cmd)
}

fn extract_args(
    cmd: &mut Command,
    tools: &Tools,
    pattern: &str,
    image: &Path,
    output: &Path,
) -> Result<()> {
    cmd.arg("--input").arg(image).arg("--output").arg(output);
    if tools.options.archive.is_empty() {
        cmd.arg("--stdout-progress");
    }
    cmd.args(["--skip-devices", "--skip-specials"]);
    tools.options.extract(cmd)?;
    if !tools.patterns.is_empty() {
        for p in &tools.patterns {
            cmd.arg(format!("--pattern={p}"));
        }
    } else if !pattern.is_empty() {
        cmd.arg(format!("--pattern={pattern}"));
    }
    Ok(())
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
                pack_args(&mut cmd, tools, source, output, *level)?;
                tools.options.input_files(&mut cmd, None)?;
                cmd
            }
            Self::Inspect { mode, image } => {
                let mut cmd = Command::new("dwarfsck");
                inspect_args(&mut cmd, tools, *mode, image)?;
                cmd
            }
            Self::Extract {
                pattern,
                image,
                output,
            } => {
                let mut cmd = Command::new("dwarfsextract");
                extract_args(&mut cmd, tools, pattern, image, output)?;
                cmd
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

pub(crate) fn browse(
    tools: &Tools,
    image: &Path,
    stop: &AtomicBool,
) -> Result<crate::browser::Browser> {
    let mut cmd = inspect_command(tools, image, Inspect::Json)?;
    cmd.arg("--detail=4");
    match bounded_report(cmd, stop)? {
        Some(bytes) => crate::browser::Browser::parse(&bytes),
        None => Ok(crate::browser::Browser::limited()),
    }
}
pub(crate) fn original_size(tools: &Tools, image: &Path, stop: &AtomicBool) -> Result<u64> {
    #[derive(serde::Deserialize)]
    struct Summary {
        original_filesystem_size: u64,
    }
    let bytes = bounded_report(inspect_command(tools, image, Inspect::Json)?, stop)?
        .ok_or_else(|| message(Key::DetailLimit).to_owned())?;
    serde_json::from_slice::<Summary>(&bytes)
        .map(|s| s.original_filesystem_size)
        .map_err(|e| e.to_string())
}
fn bounded_report(cmd: Command, stop: &AtomicBool) -> Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    if process::stream_report(cmd, stop, |chunk| {
        if bytes.len() + chunk.len() > 64 * 1024 * 1024 {
            return Ok(ControlFlow::Break(()));
        }
        bytes.extend_from_slice(chunk);
        Ok(ControlFlow::Continue(()))
    })?
    .is_break()
    {
        return Ok(None);
    }
    Ok(Some(bytes))
}
