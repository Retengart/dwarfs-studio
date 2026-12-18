use super::paths::{destination, publish, staging};
use super::process::log_preview;
use super::{
    DWARFSCK, DetailSection, Export, Inspect, Key, PathKey, Report, Result, Tools, Update, checked,
    message, process, sandbox_command, with_path,
};
use std::{io::Write, ops::ControlFlow, path::Path, process::Command, sync::atomic::AtomicBool};

pub(super) fn run(
    tools: &Tools,
    image: &Path,
    mode: Inspect,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<Report> {
    if matches!(mode, Inspect::Summary) {
        return DetailSection::Overview.load(tools, image, stop);
    }
    let cmd = inspect_command(tools, image, mode)?;
    if matches!(mode, Inspect::List | Inspect::Raw) {
        return list_preview(cmd, stop);
    }
    let log = checked(cmd, stop, false, on_update)?;
    let output = if log.is_empty() {
        match mode {
            Inspect::List => message(Key::EmptyImage).into(),
            Inspect::Verify => message(Key::Verified).into(),
            Inspect::Raw | Inspect::Json | Inspect::Sha256 | Inspect::Summary => {
                message(Key::ImageRead).into()
            }
        }
    } else {
        log
    };
    Ok(Report {
        output,
        details: None,
        image: None,
        partial: false,
    })
}
fn inspect_command(tools: &Tools, image: &Path, mode: Inspect) -> Result<Command> {
    let mut cmd = sandbox_command(tools, DWARFSCK, image, None, mode == Inspect::Raw)?;
    inspect_args(&mut cmd, tools, mode, Path::new("/input.dwarfs"))?;
    Ok(cmd)
}
pub(super) fn inspect_input(cmd: &mut Command, tools: &Tools, image: &Path) -> Result<()> {
    cmd.arg("--input").arg(image);
    tools.options.inspect(cmd)
}
pub(super) fn inspect_args(
    cmd: &mut Command,
    tools: &Tools,
    mode: Inspect,
    image: &Path,
) -> Result<()> {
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

pub(super) fn list_preview(cmd: Command, stop: &AtomicBool) -> Result<Report> {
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

pub(super) fn write_report(cmd: Command, stop: &AtomicBool, writer: &mut impl Write) -> Result<()> {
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
    let cmd = match kind {
        Export::Files => inspect_command(tools, image, Inspect::List)?,
        Export::Raw => inspect_command(tools, image, Inspect::Raw)?,
        Export::Json => DetailSection::Json.command(tools, image)?,
        Export::Sha256 => inspect_command(tools, image, Inspect::Sha256)?,
    };
    let mut report = super::paths::private_file(&file)?;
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

pub(crate) fn browse(
    tools: &Tools,
    image: &Path,
    stop: &AtomicBool,
) -> Result<crate::browser::Browser> {
    let mut cmd = inspect_command(tools, image, Inspect::Json)?;
    cmd.arg("--detail=4");
    match bounded_report(cmd, stop, 64 * 1024 * 1024)? {
        Some(bytes) => crate::browser::Browser::parse(&bytes),
        None => Ok(crate::browser::Browser::limited()),
    }
}
pub(crate) fn original_size(tools: &Tools, image: &Path, stop: &AtomicBool) -> Result<u64> {
    #[derive(serde::Deserialize)]
    struct Summary {
        original_filesystem_size: u64,
    }
    let bytes = bounded_report(
        inspect_command(tools, image, Inspect::Json)?,
        stop,
        64 * 1024 * 1024,
    )?
    .ok_or_else(|| message(Key::DetailLimit).to_owned())?;
    serde_json::from_slice::<Summary>(&bytes)
        .map(|s| s.original_filesystem_size)
        .map_err(|e| e.to_string())
}
pub(super) fn bounded_report(
    cmd: Command,
    stop: &AtomicBool,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    if process::stream_report(cmd, stop, |chunk| {
        if bytes.len() + chunk.len() > max_bytes {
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
