use super::paths::{destination, publish, staging};
use super::{
    DWARFSEXTRACT, Key, PathKey, Result, Tools, Update, checked, message, sandbox_with_identity,
    with_path,
};
use std::{fs, path::Path, process::Command, sync::atomic::AtomicBool};

pub(super) fn run(
    tools: &Tools,
    image: &Path,
    output: &Path,
    pattern: &str,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let output = destination(output)?;
    let stage = staging(&output)?;
    let data = stage.path().join("data");
    let writable = if tools.options.archive.is_empty() {
        fs::create_dir(&data).map_err(|e| format!("{}: {e}", message(Key::TemporaryFolder)))?;
        &data
    } else {
        super::paths::private_file(&data)?;
        stage.path()
    };
    let (mut cmd, stamp) =
        sandbox_with_identity(tools, DWARFSEXTRACT, image, Some(writable), false)?;
    if tools
        .selected_image
        .is_some_and(|expected| expected != stamp)
    {
        return Err(message(Key::ComparisonChanged).into());
    }
    let target = if tools.options.archive.is_empty() {
        "/output"
    } else {
        "/output/data"
    };
    extract_args(
        &mut cmd,
        tools,
        pattern,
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
    if let Some(expected) = tools.selected_image {
        expected.verify(image)?;
    }
    publish(&data, &output, stop)?;
    Ok(format!(
        "{}\n\n{log}",
        with_path(PathKey::Extracted, &output)
    ))
}
pub(super) fn extract_args(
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
