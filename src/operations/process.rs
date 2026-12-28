//! Cancellable child processes and bounded, nonblocking output capture.
use super::{Result, Update, pack_progress::PackProgress};
use crate::locale::Key;
use crate::locale::message;
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub(super) const LIMIT: usize = 24 * 1024;

pub(super) fn tool(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null());
    command
}

// A concurrent fork may briefly retain the newly unpacked executable's
// CLOEXEC writer until exec. ETXTBSY means no command has run yet.
fn spawn(cmd: &mut Command, stop: &AtomicBool) -> Result<Child> {
    let mut delay = 1;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        match cmd.spawn() {
            Ok(child) => return Ok(child),
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && delay <= 64 => {
                thread::sleep(Duration::from_millis(delay));
                delay *= 2;
            }
            Err(e) => return Err(spawn_error(cmd.get_program(), e)),
        }
    }
}

fn spawn_error(program: &OsStr, error: io::Error) -> String {
    if program == super::BWRAP && error.kind() == io::ErrorKind::NotFound {
        return message(Key::SandboxMissing).to_owned();
    }
    format!("{}: {error}", program.to_string_lossy())
}

#[test]
fn missing_bubblewrap_guidance_is_specific_to_the_sandbox() {
    let missing = || io::Error::from(io::ErrorKind::NotFound);
    assert_eq!(
        spawn_error(OsStr::new(super::BWRAP), missing()),
        message(Key::SandboxMissing)
    );
    assert!(spawn_error(OsStr::new(super::DWARFSCK), missing()).contains(super::DWARFSCK));
    assert!(
        spawn_error(
            OsStr::new(super::BWRAP),
            io::ErrorKind::PermissionDenied.into()
        )
        .contains(super::BWRAP)
    );
}

pub(crate) fn checked(
    cmd: Command,
    stop: &AtomicBool,
    has_percent: bool,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    run_checked(cmd, stop, has_percent, None, on_update)
}

pub(super) fn checked_pack(
    cmd: Command,
    stop: &AtomicBool,
    image: &Path,
    output: &Path,
    tools: &super::Tools,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let mut pack = PackProgress::default();
    let started = Instant::now();
    let mut log = run_checked(cmd, stop, true, Some(&mut pack), on_update)?;
    pack.metrics.pack_time = started.elapsed();
    // Keep the staging inode pinned across publication. chmod and rename both
    // change ctime, so the digest report needs a stamp taken after publication.
    let pinned = std::fs::File::from(
        rustix::fs::open(
            image,
            OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            rustix::fs::Mode::empty(),
        )
        .map_err(|e| e.to_string())?,
    );
    let size = pinned.metadata().map_err(|e| e.to_string())?.len();
    if size == 0 {
        return Err(message(Key::InvalidOutput).into());
    }
    if tools.options.verify_pack {
        pack.metrics.verify = true;
        on_update(Update {
            output: format!("{}\n{log}", message(Key::RunningVerify)),
            percent: None,
            pack: Some(pack.metrics.clone()),
        });
        let result = super::inspect::run(
            &tools.pack_checker(),
            image,
            super::Inspect::Verify,
            stop,
            &mut |_| {},
        )
        .map_err(|error| {
            if error == message(Key::Cancelled) {
                message(Key::Cancelled).to_owned()
            } else {
                format!("{}\n{error}", message(Key::PackCheckFailed))
            }
        })?;
        log = format!("{}\n{log}", result.output);
    }
    if tools.options.recompress && tools.options.privacy && tools.options.remove_header {
        super::audit::verify_cleanup(&tools.pack_checker(), image, stop)?;
    }
    super::publish(image, output, stop)?;
    // Failure to obtain a stamp disables export without masking a successful publish.
    pack.metrics.published = pinned
        .metadata()
        .ok()
        .map(|m| std::sync::Arc::new((output.to_owned(), super::ImageStamp::from_metadata(&m))));
    pack.metrics.image_bytes = Some(size);
    on_update(Update {
        output: log.clone(),
        percent: pack.percent,
        pack: Some(pack.metrics),
    });
    Ok(log)
}

fn run_checked(
    cmd: Command,
    stop: &AtomicBool,
    has_percent: bool,
    pack: Option<&mut PackProgress>,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let program = Path::new(cmd.get_program())
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("DwarFS")
        .to_owned();
    let (status, bytes, truncated) = read_command(cmd, stop, has_percent, pack, on_update)?;
    let log = log_preview(&bytes, truncated, has_percent);
    if status.success() {
        Ok(log)
    } else {
        Err(format!("{program} ({status})\n{log}"))
    }
}

enum ImageFault {
    Sandbox,
    Truncated,
    Integrity,
    Signature,
    Unknown,
}

// Verification and UI guidance share the same interpretation of the bounded
// diagnostic. Never treat a wrapper exit code alone as evidence of damage.
fn image_fault(error: &str) -> Option<ImageFault> {
    let (header, log) = error.split_once('\n')?;
    let status = header
        .strip_prefix("bwrap (exit status: ")
        .or_else(|| header.strip_prefix("DwarFS (exit status: "))?
        .strip_suffix(')')?;
    if status.parse::<u8>().ok()? == 0 {
        return None;
    }

    // DwarFS can prefix an error with a timestamp and a changing source location.
    let fault = log
        .lines()
        .find_map(|line| {
            if line.starts_with("bwrap: ") {
                return Some(ImageFault::Sandbox);
            }
            let (prefix, cause) = line.split_once("dwarfs::runtime_error: ")?;
            if !prefix.is_empty() && !prefix.starts_with("E ") {
                return None;
            }
            let cause = cause.split_once("] ").map_or(cause, |(_, reason)| reason);
            if cause.starts_with("truncated section data:") {
                Some(ImageFault::Truncated)
            } else if cause.starts_with("integrity check error in section:") {
                Some(ImageFault::Integrity)
            } else if matches!(cause, "no filesystem found" | "magic not found") {
                Some(ImageFault::Signature)
            } else {
                None
            }
        })
        .unwrap_or(ImageFault::Unknown);
    Some(fault)
}

pub(crate) fn image_damaged(error: &str) -> bool {
    matches!(
        image_fault(error),
        Some(ImageFault::Integrity | ImageFault::Truncated)
    )
}

pub(crate) fn read_error(
    label: Key,
    manual_offset: bool,
    error: &str,
) -> Option<super::ReportView> {
    let fallback = match label {
        Key::RunningVerify => Key::ImageVerifyError,
        Key::RunningExtract => Key::ImageExtractError,
        Key::RunningInspect | Key::RunningExport => Key::ImageReadError,
        _ => return None,
    };
    let (title, advice) = match image_fault(error)? {
        ImageFault::Sandbox => (Key::SandboxStartError, Key::SandboxCheck),
        ImageFault::Truncated => (Key::ImageTruncated, Key::ImageCopyHelp),
        ImageFault::Integrity => (Key::ImageIntegrityError, Key::ImageIntegrityHelp),
        ImageFault::Signature if manual_offset => (Key::ImageOffsetMismatch, Key::ImageOffsetHelp),
        ImageFault::Signature => (Key::ImageNotFound, Key::ImageNotFoundHelp),
        ImageFault::Unknown => (fallback, Key::ImageReadHelp),
    };
    Some(super::ReportView::ReadError { title, advice })
}

struct RunningChild(Child);

impl Drop for RunningChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None) | Err(_)) {
            if let Err(error) = self.0.kill()
                && error.kind() != io::ErrorKind::InvalidInput
            {
                let _ = writeln!(io::stderr(), "DwarFS child kill failed: {error}");
                return;
            }
            if let Err(error) = self.0.wait() {
                let _ = writeln!(io::stderr(), "DwarFS child wait failed: {error}");
            }
        }
    }
}

fn reported_percent(output: &str) -> Option<u8> {
    output.lines().rev().find_map(|line| {
        let line = line
            .split_once("==> ")
            .map_or(line.trim(), |(_, body)| body);
        let (number, suffix) = line.split_once('%')?;
        if !suffix.is_empty() && !suffix.starts_with(" done,") {
            return None;
        }
        number.parse::<u8>().ok().filter(|percent| *percent <= 100)
    })
}

pub(super) fn log_preview(bytes: &[u8], truncated: bool, recent: bool) -> String {
    let mut log = String::from_utf8_lossy(bytes)
        .replace("\x1b[K", "")
        .replace("\r\n", "\n")
        .chars()
        .filter_map(|ch| match ch {
            '\r' => Some('\n'),
            '\n' | '\t' => Some(ch),
            ch if ch.is_control() => None,
            ch => Some(ch),
        })
        .collect::<String>()
        .trim_end()
        .to_owned();
    if truncated {
        if recent {
            log.insert_str(0, &format!("{}\n\n", message(Key::TruncatedTail)));
        } else {
            log.push_str(&format!("\n\n{}", message(Key::TruncatedHead)));
        }
    }
    log
}

fn append(bytes: &mut Vec<u8>, chunk: &[u8], recent: bool, truncated: &mut bool) -> bool {
    let excess = (bytes.len() + chunk.len()).saturating_sub(LIMIT);
    let changed = !chunk.is_empty() && (recent || bytes.len() < LIMIT || !*truncated);
    *truncated |= excess > 0;
    if recent {
        bytes.extend_from_slice(chunk);
        bytes.drain(..excess);
    } else {
        bytes.extend_from_slice(&chunk[..chunk.len().min(LIMIT - bytes.len())]);
    }
    changed
}
pub(super) fn read_command(
    mut cmd: Command,
    stop: &AtomicBool,
    recent: bool,
    mut pack: Option<&mut PackProgress>,
    on_update: &mut dyn FnMut(Update),
) -> Result<(ExitStatus, Vec<u8>, bool)> {
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    let (mut reader, writer) = io::pipe().map_err(|e| e.to_string())?;
    let flags = fcntl_getfl(&reader).map_err(|e| e.to_string())?;
    fcntl_setfl(&reader, flags | OFlags::NONBLOCK).map_err(|e| e.to_string())?;
    cmd.stderr(writer.try_clone().map_err(|e| e.to_string())?)
        .stdout(writer);
    let mut child = RunningChild(spawn(&mut cmd, stop)?);
    drop(cmd);
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut changed = false;
    let mut diagnostics = Vec::new();
    let mut next_update = Instant::now();
    let mut buffer = [0; 8192];
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        if let Some(peak) = pack.as_mut().and_then(|p| p.sample_peak_kib.as_mut())
            && let Ok(status) = std::fs::read_to_string(format!("/proc/{}/status", child.0.id()))
            && let Some(kib) = status.lines().find_map(|line| {
                line.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
        {
            *peak = (*peak).max(kib);
        }
        let mut finished = child.0.try_wait().map_err(|e| e.to_string())?;
        let mut has_data = false;
        let mut eof = false;
        for _ in 0..16 {
            match reader.read(&mut buffer) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(size) => {
                    has_data = true;
                    let chunk = if let Some(progress) = &mut pack {
                        diagnostics.clear();
                        progress.consume(&buffer[..size], &mut diagnostics);
                        changed = true;
                        diagnostics.as_slice()
                    } else {
                        &buffer[..size]
                    };
                    changed |= append(&mut bytes, chunk, recent, &mut truncated);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(format!("{}: {e}", message(Key::Reading)));
                }
            }
        }
        if eof && finished.is_none() {
            finished = child.0.try_wait().map_err(|e| e.to_string())?;
        }
        let now = Instant::now();
        if finished.is_some()
            && let Some(progress) = &mut pack
        {
            diagnostics.clear();
            progress.consume(b"\n", &mut diagnostics);
            append(&mut bytes, &diagnostics, true, &mut truncated);
        }
        if changed && now >= next_update && finished.is_none() {
            let output = log_preview(&bytes, truncated, recent);
            let percent = if let Some(progress) = &pack {
                progress.percent
            } else if recent {
                reported_percent(&output)
            } else {
                None
            };
            on_update(Update {
                output,
                percent,
                pack: pack.as_ref().map(|p| p.metrics.clone()),
            });
            next_update = now + Duration::from_millis(200);
            changed = false;
        }
        if let Some(status) = finished {
            break status;
        }
        if !has_data {
            // A fixed sleep rounds short compression trials up to the cancellation
            // interval. Wake as soon as the child writes or closes its pipe.
            if eof {
                // A helper can close both descriptors before it exits.
                thread::sleep(Duration::from_millis(1));
            } else {
                use rustix::event::{PollFd, PollFlags, Timespec, poll};
                let mut fds = [PollFd::new(&reader, PollFlags::IN)];
                let timeout = Timespec {
                    tv_sec: 0,
                    tv_nsec: 35_000_000,
                };
                match poll(&mut fds, Some(&timeout)) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
    };
    Ok((status, bytes, truncated))
}

/// Report and preview commands use separate stdout and stderr. Drain both concurrently:
/// a full diagnostic pipe must never prevent the next output write.
pub(super) fn stream_report(
    cmd: Command,
    stop: &AtomicBool,
    consume: impl FnMut(&[u8]) -> io::Result<std::ops::ControlFlow<()>>,
) -> Result<std::ops::ControlFlow<()>> {
    stream_report_until(cmd, stop, None, consume)
}

pub(super) fn stream_report_until(
    mut cmd: Command,
    stop: &AtomicBool,
    deadline: Option<Instant>,
    mut consume: impl FnMut(&[u8]) -> io::Result<std::ops::ControlFlow<()>>,
) -> Result<std::ops::ControlFlow<()>> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::{
        ops::ControlFlow,
        os::fd::{AsFd, AsRawFd},
    };

    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    let (stdout, out) = io::pipe().map_err(|e| e.to_string())?;
    let (stderr, err) = io::pipe().map_err(|e| e.to_string())?;
    cmd.stdout(out).stderr(err);
    let mut child = RunningChild(spawn(&mut cmd, stop)?);
    drop(cmd);

    let mut fds = vec![
        PollFd::new(&stdout, PollFlags::IN),
        PollFd::new(&stderr, PollFlags::IN),
    ];
    let interval = Duration::from_millis(35);
    let mut buf = [0; 8192];
    let mut diagnostics = Vec::new();
    let mut truncated = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        // Check the deadline even on continuous stderr or after both pipes
        // close. A timed-out report is incomplete, not a cancelled operation.
        let wait = deadline.map_or(interval, |end| {
            end.saturating_duration_since(Instant::now()).min(interval)
        });
        if wait.is_zero() {
            return Ok(ControlFlow::Break(()));
        }
        if fds.is_empty()
            && let Some(status) = child.0.try_wait().map_err(|e| e.to_string())?
        {
            if status.success() {
                return Ok(ControlFlow::Continue(()));
            }
            return Err(format!(
                "DwarFS ({status})\n{}",
                log_preview(&diagnostics, truncated, false)
            ));
        }
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: wait.subsec_nanos().into(),
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.to_string()),
        }
        for i in (0..fds.len()).rev() {
            if fds[i].revents().is_empty() {
                continue;
            }
            let n = match rustix::io::read(&fds[i], &mut buf[..]) {
                Ok(0) => {
                    fds.swap_remove(i);
                    continue;
                }
                Ok(n) => n,
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(format!("{}: {e}", message(Key::Reading))),
            };
            if fds[i].as_fd().as_raw_fd() == stdout.as_raw_fd() {
                if consume(&buf[..n])
                    .map_err(|e| format!("{}: {e}", message(Key::WriteReport)))?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
            } else {
                let keep = n.min(LIMIT - diagnostics.len());
                diagnostics.extend_from_slice(&buf[..keep]);
                truncated |= keep < n;
            }
        }
    }
}
