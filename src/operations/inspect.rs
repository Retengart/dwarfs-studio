use super::paths::{destination, publish, staging};
use super::process::log_preview;
use super::{
    DWARFSCK, DetailSection, Export, ImageStamp, Inspect, Key, PathKey, Report, Result, Tools,
    Update, checked, message, process, sandbox_with_identity, with_path,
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
    let log = if mode == Inspect::Verify {
        super::integrity::verify(tools, image, None, stop, on_update)?
    } else {
        let cmd = inspect_command(tools, image, mode)?;
        if matches!(mode, Inspect::List | Inspect::Raw) {
            return list_preview(cmd, stop);
        }
        checked(cmd, stop, false, on_update)?
    };
    let output = if log.is_empty() {
        match mode {
            Inspect::List => message(Key::EmptyImage).into(),
            Inspect::Raw | Inspect::Json | Inspect::Sha256 | Inspect::Summary | Inspect::Verify => {
                message(Key::ImageRead).into()
            }
        }
    } else {
        log
    };
    Ok(Report {
        output,
        details: None,
        publication: None,
        partial: false,
    })
}
fn inspect_command(tools: &Tools, image: &Path, mode: Inspect) -> Result<Command> {
    pinned_command(tools, image, mode).map(|(cmd, _)| cmd)
}

pub(super) fn pinned_command(
    tools: &Tools,
    image: &Path,
    mode: Inspect,
) -> Result<(Command, ImageStamp)> {
    let (mut cmd, stamp) =
        sandbox_with_identity(tools, DWARFSCK, image, None, mode == Inspect::Raw)?;
    inspect_args(&mut cmd, tools, mode, Path::new("/input.dwarfs"))?;
    Ok((cmd, stamp))
}

pub(super) fn preview(tools: &Tools, image: &Path, mode: Inspect) -> Result<Command> {
    let mut cmd = Command::new("dwarfsck");
    inspect_args(&mut cmd, tools, mode, image)?;
    Ok(cmd)
}
pub(super) fn inspect_input(cmd: &mut Command, tools: &Tools, image: &Path) -> Result<()> {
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
        publication: None,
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
    let cmd = match kind {
        Export::Files => inspect_command(tools, image, Inspect::List)?,
        Export::Raw => inspect_command(tools, image, Inspect::Raw)?,
        Export::Json => DetailSection::Json.command(tools, image)?,
        Export::Sha256 => inspect_command(tools, image, Inspect::Sha256)?,
    };
    save_report(path, stop, |report| write_report(cmd, stop, report))
}

pub(super) fn save_report(
    path: &Path,
    stop: &AtomicBool,
    write: impl FnOnce(&mut std::fs::File) -> Result<()>,
) -> Result<Report> {
    let output = destination(path)?;
    let stage = staging(&output)?;
    let file = stage.path().join("report");
    let mut report = super::paths::private_file(&file)?;
    write(&mut report)?;
    report
        .sync_all()
        .map_err(|e| format!("{}: {e}", message(Key::WriteReport)))?;
    drop(report);
    publish(&file, &output, stop)?;
    Ok(Report {
        details: None,
        partial: false,
        publication: None,
        output: with_path(PathKey::Exported, &output),
    })
}

pub(crate) fn browse(
    tools: &Tools,
    image: &Path,
    stop: &AtomicBool,
) -> Result<crate::browser::Browser> {
    let (mut cmd, stamp) = pinned_command(tools, image, Inspect::Json)?;
    cmd.arg("--detail=4");
    let mut tree = stream_tree(cmd, stop)?;
    stamp.verify(image)?;
    tree.image_stamp = Some(stamp);
    Ok(tree)
}

fn stream_tree(cmd: Command, stop: &AtomicBool) -> Result<crate::browser::Browser> {
    use std::io::{self, BufReader};
    // Keep draining diagnostics and checking cancellation while serde pulls
    // stdout. A bounded pipe provides backpressure, even on very large trees.
    let (reader, mut writer) = io::pipe().map_err(|e| e.to_string())?;
    std::thread::scope(|scope| {
        let language = crate::locale::worker_language();
        let parser = scope.spawn(move || {
            crate::locale::set_worker_language(language);
            crate::browser::Browser::read_tree(BufReader::new(reader), stop)
        });
        let mut guard = JsonGuard::default();
        let status = process::stream_report(cmd, stop, |chunk| {
            if !guard.accept(chunk) {
                return Ok(ControlFlow::Break(()));
            }
            match writer.write_all(chunk) {
                Ok(()) => Ok(ControlFlow::Continue(())),
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(ControlFlow::Break(())),
                Err(e) => Err(e),
            }
        });
        drop(writer);
        let _ = status?;
        let tree = parser
            .join()
            .map_err(|_| message(Key::BrowserInvalid).to_owned())?;
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        if guard.exceeded {
            return Ok(crate::browser::Browser::limited());
        }
        tree
    })
}

// Bound individual tokens and nesting, including ignored metadata. serde_json
// otherwise grows its scratch buffers before a visitor can reject a value.
#[derive(Default)]
struct JsonGuard {
    quoted: bool,
    escaped: bool,
    length: usize,
    depth: usize,
    exceeded: bool,
}

impl JsonGuard {
    fn accept(&mut self, chunk: &[u8]) -> bool {
        for &byte in chunk {
            if self.quoted {
                if self.escaped {
                    self.escaped = false;
                } else if byte == b'\\' {
                    self.escaped = true;
                } else if byte == b'"' {
                    self.quoted = false;
                }
            } else {
                match byte {
                    b'"' => self.quoted = true,
                    b'[' | b'{' => self.depth += 1,
                    b']' | b'}' => self.depth = self.depth.saturating_sub(1),
                    _ => {}
                }
                if byte.is_ascii_whitespace() || b"[]{}:,".contains(&byte) {
                    self.length = 0;
                }
            }
            self.length += 1;
            if self.length > 1024 * 1024 || self.depth >= 128 {
                self.exceeded = true;
                return false;
            }
        }
        true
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
    bounded_report_until(cmd, stop, max_bytes, None)
}

pub(super) fn bounded_report_until(
    cmd: Command,
    stop: &AtomicBool,
    max_bytes: usize,
    deadline: Option<std::time::Instant>,
) -> Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    if process::stream_report_until(cmd, stop, deadline, |chunk| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::Action;
    use std::time::{Duration, Instant};

    #[test]
    fn optional_report_discards_partial_output_and_reaps_stalled_helpers() {
        let root = tempfile::tempdir().unwrap();
        let pid = root.path().join("pid");
        for script in [
            r#"echo $$ > "$1"; exec /usr/bin/sleep 3"#,
            r#"echo $$ > "$1"; printf report; exec 1>&- 2>&-; exec /usr/bin/sleep 3"#,
        ] {
            let mut cmd = process::tool("/usr/bin/sh");
            cmd.args(["-c", script, "report"]).arg(&pid);
            let stop = AtomicBool::new(false);
            let start = Instant::now();
            let result = bounded_report_until(
                cmd,
                &stop,
                64 * 1024,
                Some(start + Duration::from_millis(350)),
            );
            assert_eq!(result, Ok(None));
            assert!(start.elapsed() < Duration::from_secs(2));
            assert!(!stop.load(std::sync::atomic::Ordering::Relaxed));
            let id = std::fs::read_to_string(&pid)
                .unwrap()
                .trim()
                .parse::<u32>()
                .unwrap();
            assert!(!Path::new(&format!("/proc/{id}")).exists());
            std::fs::remove_file(&pid).unwrap();
        }
    }

    #[test]
    fn optional_report_deadline_also_applies_to_continuous_diagnostics() {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            // Independent escape hatch if the deadline regresses.
            let (done, guard) = std::sync::mpsc::channel::<()>();
            let cancel = &stop;
            scope.spawn(move || {
                if guard.recv_timeout(Duration::from_secs(3)).is_err() {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            });
            let mut cmd = process::tool("/usr/bin/sh");
            cmd.args(["-c", "exec /usr/bin/yes >&2"]);
            let deadline = Instant::now() + Duration::from_millis(100);
            let result = bounded_report_until(cmd, &stop, 64 * 1024, Some(deadline));
            let _ = done.send(());
            assert_eq!(result, Ok(None));
        });
    }

    #[test]
    fn optional_report_respects_byte_limit_and_distinguishes_cancellation() {
        let report = |script: &str, cancelled| {
            let mut cmd = process::tool("/usr/bin/sh");
            cmd.args(["-c", script]);
            bounded_report_until(
                cmd,
                &AtomicBool::new(cancelled),
                64 * 1024,
                Some(Instant::now() + Duration::from_secs(2)),
            )
        };
        assert_eq!(report("printf valid", false), Ok(Some(b"valid".to_vec())));
        assert!(matches!(
            report("exec /usr/bin/head -c 65536 /dev/zero", false),
            Ok(Some(bytes)) if bytes.len() == 64 * 1024
        ));
        assert_eq!(
            report("exec /usr/bin/head -c 65537 /dev/zero", false),
            Ok(None)
        );
        assert_eq!(
            report("printf valid", true),
            Err(message(Key::Cancelled).into())
        );
    }

    #[test]
    fn tree_stream_keeps_search_and_extraction_beyond_64_mib() {
        // Generate a million rows (>80 MiB) without storing a large fixture in memory or on disk.
        let mut command = Command::new("awk");
        command.arg(r#"BEGIN {
            printf "{\"root\":{\"inodes\":["
            for (i=0;i<1000000;i++)
                printf "{\"type\":\"file\",\"name\":\"long-filename-in-a-large-archive-%d.jpg\",\"inode\":%d,\"size\":12345,\"modestring\":\"-rw-r--r--\"},", i, i
            print "{\"inodes\":[{\"type\":\"file\",\"name\":\"last*\"}],\"name\":\"end\",\"type\":\"directory\"}],\"type\":\"directory\"}}"
        }"#);
        let mut tree = stream_tree(command, &AtomicBool::new(false)).unwrap();
        assert!(tree.disk_backed());
        assert_eq!(tree.visible_count(), 1_000_001);
        tree.update(Action::Search("end/last".into()));
        assert_eq!(tree.visible_count(), 1);
        tree.update(Action::Select(tree.row(0).unwrap().unwrap().index));
        assert_eq!(tree.patterns().unwrap(), [r":end/last\*"]);
    }

    #[test]
    fn incomplete_or_failed_commands_never_supply_partial_rows() {
        let stop = AtomicBool::new(false);
        for script in [
            r#"printf '%s' '{"root":{"type":"directory","inodes":['"#,
            r#"printf '%s' '{"root":{"type":"directory","inodes":[]}}'; exit 1"#,
            r#"printf '%s' '{"root":{"type":"directory","inodes":[]}} garbage'"#,
        ] {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            assert!(stream_tree(command, &stop).is_err());
        }
        let stopped = AtomicBool::new(true);
        assert!(stream_tree(Command::new("true"), &stopped).is_err());
    }

    #[test]
    fn cancelling_while_waiting_for_more_json_releases_the_parser() {
        let stop = AtomicBool::new(false);
        let mut command = Command::new("sh");
        command.args(["-c", r#"printf '%s' '{"root":'; exec sleep 10"#]);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            assert_eq!(
                stream_tree(command, &stop).unwrap_err(),
                message(Key::Cancelled)
            );
        });
    }

    #[test]
    fn ignored_metadata_cannot_force_unbounded_parser_scratch_space() {
        let mut guard = JsonGuard::default();
        assert!(guard.accept(b"\"escape\\"));
        assert!(guard.accept(b"\"[[["));
        assert_eq!(guard.depth, 0);
        assert!(!guard.accept(&vec![b'a'; 1024 * 1024]));
        assert!(!JsonGuard::default().accept(&[b'['; 128]));
    }
}
