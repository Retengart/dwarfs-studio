use super::paths::{destination, publish, staging};
use super::{
    DWARFSCK, DWARFSEXTRACT, ImageStamp, Key, PathKey, Publication, Result, Tools, Update, checked,
    inspect_input, message, row, sandbox_with_identity, with_path,
};
use std::{fs, path::Path, process::Command, sync::atomic::AtomicBool};

pub(super) fn run(
    tools: &Tools,
    image: &Path,
    output: &Path,
    pattern: &str,
    stop: &AtomicBool,
    on_update: &mut dyn FnMut(Update),
) -> Result<(Publication, String)> {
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
    // DwarFS 0.15.10 exits successfully even for an empty match set and
    // writes a valid archive header. Progress can immediately precede the warning.
    if (!pattern.is_empty() || !tools.patterns.is_empty())
        && log.lines().any(|line| {
            let line = line.rsplit_once('%').map_or(line, |(_, tail)| tail);
            line.starts_with("W ") && line.ends_with(" no matching files found")
        })
    {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        if let Some(expected) = tools.selected_image {
            expected.verify(image)?;
        }
        return Ok((
            Publication::NoMatches,
            message(Key::ExtractNoMatches).into(),
        ));
    }
    let metadata = data.symlink_metadata().map_err(|e| e.to_string())?;
    if !(if tools.options.archive.is_empty() {
        metadata.is_dir()
    } else {
        metadata.is_file() && metadata.len() > 0
    }) {
        return Err(message(Key::InvalidOutput).into());
    }
    let skipped = skipped_counts(tools, image, stamp, stop);
    if let Some(expected) = tools.selected_image {
        expected.verify(image)?;
    }
    publish(&data, &output, stop)?;
    let mut report = with_path(PathKey::Extracted, &output);
    report.push('\n');
    if let Some((devices, specials)) = skipped {
        report.push_str(message(Key::ExtractSkippedScope));
        row(
            &mut report,
            message(Key::ExtractSkippedDevices),
            &devices.to_string(),
        );
        row(
            &mut report,
            message(Key::ExtractSkippedSpecials),
            &specials.to_string(),
        );
    } else {
        report.push_str(message(Key::ExtractSkippedUnavailable));
    }
    Ok((
        Publication::Extraction(skipped),
        format!("{report}\n\n{log}"),
    ))
}

// dwarfsextract skips these inodes before matching paths. Ask only for
// metadata counters, never a second tree or a trace containing private names.
fn skipped_counts(
    tools: &Tools,
    image: &Path,
    stamp: ImageStamp,
    stop: &AtomicBool,
) -> Option<(u64, u64)> {
    use std::time::{Duration, Instant};

    // Optional counters must not hold up an otherwise complete extraction.
    let deadline = Instant::now() + Duration::from_secs(2);
    let (mut cmd, current) = sandbox_with_identity(tools, DWARFSCK, image, None, false).ok()?;
    if current != stamp {
        return None;
    }
    inspect_input(&mut cmd, tools, Path::new("/input.dwarfs")).ok()?;
    cmd.args(["--json", "--detail=metadata_details"]);
    let bytes =
        super::inspect::bounded_report_until(cmd, stop, 64 * 1024, Some(deadline)).ok()??;
    stamp.verify(image).ok()?;
    excluded_inodes(&bytes)
}

fn excluded_inodes(bytes: &[u8]) -> Option<(u64, u64)> {
    #[derive(serde::Deserialize)]
    struct Metadata {
        meta: Counters,
    }
    #[derive(serde::Deserialize)]
    struct Counters {
        inodes: u64,
        dev_inode_offset: u64,
        devices: u64,
        entry_table_v2_2: u64,
    }
    let m = serde_json::from_slice::<Metadata>(bytes).ok()?.meta;
    // Older entry tables can contain multiple names for one inode. In
    // current tables, devices and other special files form the final ranges.
    if m.entry_table_v2_2 != 0 || m.dev_inode_offset == 0 {
        return None;
    }
    let excluded = m.inodes.checked_sub(m.dev_inode_offset)?;
    Some((m.devices, excluded.checked_sub(m.devices)?))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_guess_skipped_counts_from_missing_legacy_or_inconsistent_metadata() {
        let counts = |inodes: u64, offset: u64, devices: u64, legacy: u64| {
            let json = serde_json::json!({"meta": {
                "inodes": inodes, "dev_inode_offset": offset,
                "devices": devices, "entry_table_v2_2": legacy
            }});
            excluded_inodes(json.to_string().as_bytes())
        };
        assert_eq!(counts(9, 4, 2, 0), Some((2, 3)));
        assert_eq!(counts(4, 4, 0, 0), Some((0, 0)));
        assert_eq!(counts(9, 4, 2, 1), None);
        assert_eq!(counts(3, 4, 0, 0), None);
        assert_eq!(counts(5, 4, 2, 0), None);
        assert_eq!(counts(5, 0, 2, 0), None);
        assert_eq!(excluded_inodes(br#"{"meta":{"inodes":4}}"#), None);
    }

    #[test]
    fn extraction_reports_image_wide_exclusions_without_disclosing_paths()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("input");
        fs::create_dir(&source)?;
        fs::write(source.join("keep"), b"keep")?;
        fs::hard_link(source.join("keep"), source.join("alias"))?;
        rustix::fs::mkfifoat(
            rustix::fs::CWD,
            source.join("private-fifo"),
            rustix::fs::Mode::RUSR,
        )?;
        let _socket = std::os::unix::net::UnixListener::bind(source.join("private-socket"))?;
        let image = root.path().join("test.dwarfs");
        let stop = AtomicBool::new(false);
        let mut tools = Tools::default();
        let mut cmd = tools.command(crate::operations::MKDWARFS)?;
        cmd.arg("--with-specials")
            .arg("-i")
            .arg(&source)
            .arg("-o")
            .arg(&image);
        checked(cmd, &stop, false, &mut |_| {})?;

        for (format, pattern, name) in [("", "", "files"), ("pax", "keep", "selected.tar")] {
            tools.options.archive = format.into();
            let output = root.path().join(name);
            let (counts, report) = run(&tools, &image, &output, pattern, &stop, &mut |_| {})?;
            assert!(matches!(counts, Publication::Extraction(Some((0, 2)))));
            assert!(report.contains(message(Key::ExtractSkippedScope)));
            assert!(report.contains(&format!("{}\t0", message(Key::ExtractSkippedDevices))));
            assert!(report.contains(&format!("{}\t2", message(Key::ExtractSkippedSpecials))));
            assert!(!report.contains("private-fifo") && !report.contains("private-socket"));
            if format.is_empty() {
                assert_eq!(fs::read(output.join("keep"))?, b"keep");
                assert!(!output.join("private-fifo").try_exists()?);
                assert!(!output.join("private-socket").try_exists()?);
            } else {
                let mut archive = tar::Archive::new(fs::File::open(output)?);
                let mut entries = archive.entries()?;
                let entry = entries.next().expect("selected file missing")?;
                assert_eq!(entry.path()?.as_ref(), Path::new("keep"));
                assert!(entries.next().is_none());
            }
        }
        let stamp = ImageStamp::from_metadata(&image.metadata()?);
        fs::rename(&image, root.path().join("original.dwarfs"))?;
        fs::copy(root.path().join("original.dwarfs"), &image)?;
        assert_eq!(skipped_counts(&tools, &image, stamp, &stop), None);
        Ok(())
    }
}
