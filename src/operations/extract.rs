mod directory;
mod manifest;

use super::integrity::{self, Access};
use super::paths::{destination, publish, staging};
use super::{
    DWARFSCK, DWARFSEXTRACT, ImageStamp, Key, PathKey, Publication, Result, Tools, Update, checked,
    inspect_input, message, row, sandbox_with_identity, with_path,
};
pub(crate) use manifest::verify_manifest;
use std::{fs, path::Path, process::Command, sync::atomic::AtomicBool};

// Both tree extraction and saving a preview must read the exact image that
// supplied the selection. Check the descriptor that will enter the sandbox.
pub(super) fn pinned_command(
    tools: &Tools,
    image: &Path,
    writable: Option<&Path>,
) -> Result<(Command, ImageStamp)> {
    let (cmd, stamp) = sandbox_with_identity(tools, DWARFSEXTRACT, image, writable, false)?;
    if tools
        .selected_image
        .is_some_and(|expected| expected != stamp)
    {
        return Err(message(Key::ComparisonChanged).into());
    }
    Ok((cmd, stamp))
}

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
    let folder = tools.options.archive.is_empty();
    let directories_only = folder && tools.options.directories_only;
    let writable = if folder {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(if directories_only { 0o700 } else { 0o777 })
            .create(&data)
            .map_err(|e| format!("{}: {e}", message(Key::TemporaryFolder)))?;
        &data
    } else {
        super::paths::private_file(&data)?;
        stage.path()
    };
    let (mut cmd, stamp) = pinned_command(tools, image, Some(writable))?;
    let target = if folder { "/output" } else { "/output/data" };
    extract_args(
        &mut cmd,
        tools,
        pattern,
        Path::new("/input.dwarfs"),
        Path::new(target),
    )?;
    let access = integrity::before_extract(tools, image, stamp, stop, on_update)?;
    if let Access::Confirm(id) = access {
        return Ok((
            Publication::RecoveryRequired(id),
            message(Key::RecoveryWarning).into(),
        ));
    }
    let log = if directories_only {
        String::new()
    } else {
        checked(cmd, stop, true, on_update)?
    };
    let restored =
        if folder && (directories_only || tools.patterns.iter().any(|p| p.ends_with("/**"))) {
            directory::restore(tools, image, stamp, &data, stop)?
        } else {
            0
        };
    // DwarFS 0.15.10 exits successfully even for an empty match set and
    // writes a valid archive header. Progress can immediately precede the warning.
    let unmatched = (!pattern.is_empty() || !tools.patterns.is_empty())
        && log.lines().any(|line| {
            let line = line.rsplit_once('%').map_or(line, |(_, tail)| tail);
            line.starts_with("W ") && line.ends_with(" no matching files found")
        });
    if restored == 0 && (directories_only || unmatched) {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        if let Some(expected) = tools.selected_image {
            expected.verify(image)?;
        }
        let reason = if directories_only {
            Key::ExtractNoFolders
        } else if folder {
            Key::ExtractNoMatches
        } else {
            Key::ExtractNoArchiveMatches
        };
        return Ok((Publication::NoMatches, message(reason).into()));
    }
    let metadata = data.symlink_metadata().map_err(|e| e.to_string())?;
    if !(if folder {
        metadata.is_dir()
    } else {
        metadata.is_file() && metadata.len() > 0
    }) {
        return Err(message(Key::InvalidOutput).into());
    }
    let verify = folder && !directories_only && tools.options.verify_extract;
    let private = folder && !directories_only && tools.options.private_extract;
    let reset = folder && !directories_only && tools.options.reset_times;
    // Private mode makes unreadable entries accessible to verification. Apply
    // requested access times after the last content read.
    if private || (reset && !verify) {
        directory::normalize(private, reset && !verify, &data, stop)?;
    }
    let verified = if verify {
        Some(directory::verify(
            tools, image, stamp, &data, pattern, stop,
        )?)
    } else {
        None
    };
    if reset && verify {
        directory::normalize(false, true, &data, stop)?;
    }
    let skipped = skipped_counts(tools, image, stamp, stop);
    stamp.verify(image)?;
    publish(&data, &output, stop)?;
    let mut report = String::new();
    match &access {
        Access::Recover => {
            report.push_str(message(Key::RecoveredFiles));
            report.push('\n');
        }
        Access::Allow(Some(text)) => {
            report.push_str(text);
            report.push('\n');
        }
        _ => {}
    }
    report.push_str(&with_path(PathKey::Extracted, &output));
    report.push('\n');
    if restored > 0 {
        row(
            &mut report,
            message(Key::ExtractCreated),
            &restored.to_string(),
        );
        report.push('\n');
    }
    if let Some(count) = verified {
        row(
            &mut report,
            message(Key::ExtractCompared),
            &count.to_string(),
        );
        report.push('\n');
    }
    let archive_warning = !folder
        && (tools.patterns.iter().any(|p| p.ends_with("/**"))
            || (tools.patterns.is_empty() && !pattern.is_empty()));
    if archive_warning {
        report.push_str(message(Key::ExtractArchiveWarning));
        report.push('\n');
    }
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
        Publication::Extraction {
            skipped,
            restored,
            verified,
            archive_warning,
            recovered: matches!(access, Access::Recover),
        },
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
    if tools.options.archive.is_empty() && tools.options.directories_only {
        if tools.patterns.iter().any(|p| !p.ends_with("/**"))
            || (tools.patterns.is_empty() && !pattern.is_empty())
        {
            return Err(message(Key::ExtractDirectorySelection).into());
        }
        // Only the tree reader runs here. Disk writer settings are hidden.
        return tools.options.read(cmd);
    }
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
    fn selected_empty_tree_is_published_without_extracting_unselected_data()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("input");
        fs::create_dir_all(source.join("a[*]/inside/empty"))?;
        fs::create_dir_all(source.join("other/empty"))?;
        fs::write(source.join("other/secret"), b"secret")?;
        let image = root.path().join("test.dwarfs");
        let stop = AtomicBool::new(false);
        let mut tools = Tools::default();
        let mut cmd = tools.command(crate::operations::MKDWARFS)?;
        cmd.arg("-i").arg(&source).arg("-o").arg(&image);
        checked(cmd, &stop, false, &mut |_| {})?;
        let mut tree = super::super::browse(&tools, &image, &stop)?;
        tree.update(crate::browser::Action::Select(0));
        tools.patterns = tree.patterns()?;
        assert_eq!(tools.patterns, [r":a\[\*\]/**"]);
        tools.selected_image = tree.image_stamp;
        let output = root.path().join("output");
        let (publication, _) = run(&tools, &image, &output, "", &stop, &mut |_| {})?;
        assert!(matches!(
            publication,
            Publication::Extraction { restored: 3, .. }
        ));
        assert!(output.join("a[*]/inside/empty").is_dir());
        assert!(!output.join("other").try_exists()?);
        tools.patterns.clear();
        tools.options.directories_only = true;
        tools.options.disk_writers = "257".into();
        let folders = root.path().join("folders");
        run(&tools, &image, &folders, "", &stop, &mut |_| {})?;
        assert!(folders.join("a[*]/inside/empty").is_dir());
        assert!(folders.join("other/empty").is_dir());
        assert!(!folders.join("other/secret").try_exists()?);
        let invalid = root.path().join("filtered");
        assert!(run(&tools, &image, &invalid, "*.txt", &stop, &mut |_| {}).is_err());
        assert!(!invalid.try_exists()?);
        Ok(())
    }

    #[test]
    fn private_selection_restores_an_empty_child_below_a_search_only_folder()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir()?;
        let source = root.path().join("input");
        fs::create_dir_all(source.join("a/empty"))?;
        fs::write(source.join("a/file"), b"keep")?;
        let list = root.path().join("list");
        fs::write(&list, "a\na/file\na/empty\n")?;
        let image = root.path().join("image.dwarfs");
        let stop = AtomicBool::new(false);
        let mut tools = Tools::default();
        let mut cmd = tools.command(crate::operations::MKDWARFS)?;
        cmd.arg("-i")
            .arg(&source)
            .arg("-o")
            .arg(&image)
            .arg("--input-list")
            .arg(list);
        fs::set_permissions(source.join("a"), fs::Permissions::from_mode(0o111))?;
        let packed = checked(cmd, &stop, false, &mut |_| {});
        fs::set_permissions(source.join("a"), fs::Permissions::from_mode(0o700))?;
        packed?;
        tools.options.private_extract = true;
        tools.options.verify_extract = true;
        tools.patterns = vec![":a/**".into()];
        let dest = root.path().join("restored");
        run(&tools, &image, &dest, "", &stop, &mut |_| {})?;
        assert_eq!(fs::read(dest.join("a/file"))?, b"keep");
        for name in ["a", "a/empty"] {
            assert_eq!(
                dest.join(name).metadata()?.permissions().mode() & 0o7777,
                0o700
            );
        }
        Ok(())
    }

    #[test]
    fn verified_selection_preserves_empty_children_and_detects_same_size_edits()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        fs::create_dir_all(source.join("folder/empty"))?;
        fs::write(source.join("folder/item"), b"good")?;
        fs::write(source.join("elsewhere"), b"skip")?;
        fs::hard_link(source.join("folder/item"), source.join("folder/alias"))?;
        fs::set_permissions(
            source.join("folder/item"),
            fs::Permissions::from_mode(0o755),
        )?;
        fs::File::open(source.join("folder/item"))?.set_modified(std::time::UNIX_EPOCH)?;
        let image = root.path().join("test.dwarfs");
        let stop = AtomicBool::new(false);
        let mut tools = Tools::default();
        let mut cmd = tools.command(crate::operations::MKDWARFS)?;
        cmd.arg("-i").arg(&source).arg("-o").arg(&image);
        checked(cmd, &stop, false, &mut |_| {})?;
        tools.options.verify_extract = true;
        tools.options.private_extract = true;
        tools.options.reset_times = true;
        tools.patterns = vec![":folder/**".into()];
        let stamp = ImageStamp::from_metadata(&image.metadata()?);
        tools.selected_image = Some(stamp);
        let output = root.path().join("verified");
        let (_, report) = run(&tools, &image, &output, "elsewhere", &stop, &mut |_| {})?;
        assert!(report.contains(&format!("{}\t2", message(Key::ExtractCompared))));
        assert!(!output.join("elsewhere").try_exists()?);
        assert!(output.join("folder/empty").is_dir());
        assert_eq!(
            output.join("folder").metadata()?.permissions().mode() & 0o7777,
            0o700
        );
        let item = output.join("folder/item");
        assert_eq!(item.metadata()?.permissions().mode() & 0o7777, 0o600);
        assert!(item.metadata()?.modified()? > std::time::UNIX_EPOCH);
        fs::write(&item, b"evil")?;
        assert!(directory::verify(&tools, &image, stamp, &output, "", &stop).is_err());
        fs::remove_file(&item)?;
        assert!(directory::verify(&tools, &image, stamp, &output, "", &stop).is_err());
        Ok(())
    }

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
            assert!(matches!(
                counts,
                Publication::Extraction {
                    skipped: Some((0, 2)),
                    ..
                }
            ));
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
