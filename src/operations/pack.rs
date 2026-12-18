use super::paths::{destination, existing, staging, trusted_directory};
use super::{Key, MKDWARFS, PathKey, Result, Tools, Update, message, process, sandbox, with_path};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

pub(super) fn run(
    tools: &Tools,
    source: &Path,
    output: &Path,
    level: u8,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<(PathBuf, String)> {
    // Refuse shared or replaceable components before resolving the input.
    let source = std::path::absolute(source).map_err(|e| e.to_string())?;
    if !tools.options.recompress {
        trusted_directory(&source, false)?;
    }
    let source = existing(&source, !tools.options.recompress)?;
    let output = destination(output)?;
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
    input_files(&tools.options, &mut cmd, Some((input, stage.path(), stop)))?;
    // Only the exclusively created file in our private staging directory can be overwritten.
    // The destination still goes through RENAME_NOREPLACE.
    super::paths::private_file(&image)?;
    cmd.arg("--force");
    let log = process::checked_pack(cmd, stop, &image, &output, tools, on_update)?;
    let log = format!("{}\n\n{log}", with_path(PathKey::Saved, &output));
    Ok((output, log))
}
pub(super) fn pack_args(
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

const MAX_AUX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 1_000_000;

fn auxiliary(path: &Path) -> Result<std::fs::File> {
    use rustix::fs::{Mode, OFlags, open};
    use std::{
        fs::File,
        os::{fd::AsRawFd, unix::fs::MetadataExt},
    };
    trusted_directory(
        path.parent()
            .ok_or_else(|| message(Key::AdvPathError).to_owned())?,
        true,
    )?;
    // Pin without opening a device or waiting for a FIFO writer. Reopen only
    // the validated inode, even if the original path has since been replaced.
    let pinned = File::from(
        open(
            path,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| format!("{}: {e}", path.display()))?,
    );
    let meta = pinned.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || !super::paths::trusted_owner(&meta) || meta.mode() & 0o022 != 0 {
        return Err(message(Key::AuxUnsafe).into());
    }
    if meta.len() > MAX_AUX_BYTES {
        return Err(message(Key::AuxLimit).into());
    }
    File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd())).map_err(|e| e.to_string())
}

fn check_stop(stop: &AtomicBool) -> Result<()> {
    if stop.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    Ok(())
}

fn auxiliary_snapshot(
    mut source: std::fs::File,
    stage: &Path,
    name: &str,
    stop: &AtomicBool,
) -> Result<PathBuf> {
    use std::io::{Read, Write};
    let path = stage.join(name);
    let mut output = super::paths::private_file(&path)?;
    let mut bytes = [0; 16384];
    let mut total = 0;
    loop {
        check_stop(stop)?;
        let n = source.read(&mut bytes).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_AUX_BYTES {
            return Err(message(Key::AuxLimit).into());
        }
        output.write_all(&bytes[..n]).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

fn list_snapshot(source: std::fs::File, root: &Path, stop: &AtomicBool) -> Result<std::fs::File> {
    use std::io::{BufRead, BufReader, Read, Seek, Write};
    let mut snapshot = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(source);
    let mut record = String::new();
    let mut total = 0;
    let mut entries = 0;
    loop {
        check_stop(stop)?;
        record.clear();
        // One Linux pathname plus a possible CRLF. Bound allocations before validation.
        let n = reader
            .by_ref()
            .take(4098)
            .read_line(&mut record)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        entries += 1;
        total += n as u64;
        if entries > MAX_ENTRIES || total > MAX_AUX_BYTES {
            return Err(message(Key::AuxLimit).into());
        }
        let line = record
            .strip_suffix('\n')
            .map_or(record.as_str(), |s| s.strip_suffix('\r').unwrap_or(s));
        let rel = Path::new(line);
        if line.len() >= 4096
            || line.is_empty()
            || line.contains('\0')
            || !rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            || !root
                .join(rel)
                .parent()
                .is_some_and(|p| p.canonicalize().is_ok_and(|real| real.starts_with(root)))
        {
            return Err(message(Key::AdvListError).into());
        }
        snapshot
            .write_all(line.as_bytes())
            .map_err(|e| e.to_string())?;
        if record.ends_with('\n') {
            snapshot.write_all(b"\n").map_err(|e| e.to_string())?;
        }
    }
    snapshot.rewind().map_err(|e| e.to_string())?;
    Ok(snapshot)
}

// Preview uses the selected names. Execution passes only private snapshots.
pub(super) fn input_files(
    options: &crate::advanced::Options,
    cmd: &mut Command,
    execution: Option<(&Path, &Path, &AtomicBool)>,
) -> Result<()> {
    if options.recompress {
        return Ok(());
    }
    if !options.hotness_list.is_empty() {
        let categories = if options.categories.is_empty() {
            "hotness".to_owned()
        } else {
            format!("hotness,{}", options.categories)
        };
        cmd.arg(format!("--categorize={categories}"));
    }
    for (name, value) in [
        ("--hotness-list", &options.hotness_list),
        ("--header", &options.header),
        ("--input-list", &options.input_list),
    ] {
        if value.is_empty() {
            continue;
        }
        let path = Path::new(value);
        if !path.is_absolute() {
            return Err(format!("{name}: {}", message(Key::AdvPathError)));
        }
        cmd.arg(name);
        if let Some((root, stage, stop)) = execution {
            check_stop(stop)?;
            let source = auxiliary(path)?;
            if name == "--input-list" {
                cmd.arg("-").stdin(list_snapshot(source, root, stop)?);
            } else {
                cmd.arg(auxiliary_snapshot(source, stage, name, stop)?);
            }
        } else {
            cmd.arg(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn auxiliary_inputs_reject_links_shared_files_and_fifos_without_waiting() -> std::io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("input");
        fs::write(&file, b"ordinary")?;
        let link = dir.path().join("link");
        symlink(&file, &link)?;
        assert!(auxiliary(&link).is_err());
        let parent = dir.path().join("alias");
        symlink(dir.path(), &parent)?;
        assert!(auxiliary(&parent.join("input")).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o666))?;
        assert!(auxiliary(&file).is_err());
        let fifo = dir.path().join("fifo");
        rustix::fs::mkfifoat(rustix::fs::CWD, &fifo, rustix::fs::Mode::RUSR)?;
        assert!(auxiliary(&fifo).is_err());
        Ok(())
    }

    #[test]
    fn replacing_an_input_after_open_cannot_redirect_either_snapshot() -> Result<()> {
        use std::io::Read;
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("input");
        fs::write(&path, b"first\n").map_err(|e| e.to_string())?;
        let list = auxiliary(&path)?;
        let header = auxiliary(&path)?;
        fs::remove_file(&path).map_err(|e| e.to_string())?;
        fs::write(&path, b"second\n").map_err(|e| e.to_string())?;
        let stop = AtomicBool::new(false);
        let mut bytes = Vec::new();
        list_snapshot(list, dir.path(), &stop)?
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        assert_eq!(bytes, b"first\n");
        let copy = auxiliary_snapshot(header, dir.path(), "header", &stop)?;
        assert_eq!(fs::read(copy).map_err(|e| e.to_string())?, b"first\n");
        Ok(())
    }

    #[test]
    fn snapshot_preserves_final_record_without_charging_an_extra_newline() -> Result<()> {
        use std::io::Read;
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("list");
        fs::write(&path, b"first\r\nlast").map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        list_snapshot(auxiliary(&path)?, dir.path(), &AtomicBool::new(false))?
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        assert_eq!(bytes, b"first\nlast");
        Ok(())
    }

    #[test]
    fn oversized_input_is_rejected_before_copying() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("large-list");
        fs::File::create(&path)?.set_len(MAX_AUX_BYTES + 1)?;
        assert_eq!(auxiliary(&path).unwrap_err(), message(Key::AuxLimit));
        Ok(())
    }
}
