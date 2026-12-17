//! Cancellable child processes and bounded, nonblocking output capture.
use super::{Result, Update};
use crate::locale::Key;
use crate::locale::message;
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use std::{
    ffi::OsStr,
    io::{self, Read},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub(super) const LIMIT: usize = 24 * 1024;

pub(super) fn tool(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null());
    command
}

pub(super) fn checked(
    cmd: Command,
    stop: &AtomicBool,
    has_percent: bool,
    on_update: &mut dyn FnMut(Update),
) -> Result<String> {
    let program = Path::new(cmd.get_program())
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("DwarFS")
        .to_owned();
    let (status, bytes, truncated) = read_command(
        cmd,
        stop,
        Capture::Merged,
        has_percent,
        |bytes, truncated| {
            let output = log_preview(bytes, truncated, has_percent);
            let percent = if has_percent {
                reported_percent(&output)
            } else {
                None
            };
            on_update(Update { output, percent });
        },
    )?;
    let log = log_preview(&bytes, truncated, has_percent);
    if status.success() {
        Ok(log)
    } else {
        Err(format!("{program} ({status})\n{log}"))
    }
}

struct RunningChild(Child);

impl Drop for RunningChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None) | Err(_)) {
            if let Err(error) = self.0.kill()
                && error.kind() != io::ErrorKind::InvalidInput
            {
                eprintln!("DwarFS child kill failed: {error}");
                return;
            }
            if let Err(error) = self.0.wait() {
                eprintln!("DwarFS child wait failed: {error}");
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

pub(super) enum Capture {
    Merged,
    Output,
}

pub(super) fn read_command(
    mut cmd: Command,
    stop: &AtomicBool,
    capture: Capture,
    recent: bool,
    mut on_output: impl FnMut(&[u8], bool),
) -> Result<(ExitStatus, Vec<u8>, bool)> {
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    let (mut reader, writer) = io::pipe().map_err(|e| e.to_string())?;
    let flags = fcntl_getfl(&reader).map_err(|e| e.to_string())?;
    fcntl_setfl(&reader, flags | OFlags::NONBLOCK).map_err(|e| e.to_string())?;
    match capture {
        Capture::Merged => cmd
            .stderr(writer.try_clone().map_err(|e| e.to_string())?)
            .stdout(writer),
        Capture::Output => cmd.stdout(writer).stderr(Stdio::null()),
    };
    let mut child = RunningChild(
        cmd.spawn()
            .map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?,
    );
    drop(cmd);
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut changed = false;
    let mut next_update = Instant::now();
    let mut buffer = [0; 8192];
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        let finished = child.0.try_wait().map_err(|e| e.to_string())?;
        let mut has_data = false;
        for _ in 0..16 {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(size) => {
                    has_data = true;
                    if recent {
                        let excess = (bytes.len() + size).saturating_sub(LIMIT);
                        bytes.drain(..excess);
                        truncated |= excess > 0;
                    }
                    let keep = size.min(LIMIT - bytes.len());
                    bytes.extend_from_slice(&buffer[..keep]);
                    let clipped = keep < size;
                    changed |= keep > 0 || (clipped && !truncated);
                    truncated |= clipped;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(format!("{}: {e}", message(Key::Reading)));
                }
            }
        }
        if let Some(status) = finished {
            break status;
        }
        let now = Instant::now();
        if changed && now >= next_update {
            on_output(&bytes, truncated);
            next_update = now + Duration::from_millis(200);
            changed = false;
        }
        if !has_data {
            thread::sleep(Duration::from_millis(35));
        }
    };
    Ok((status, bytes, truncated))
}

/// Only report commands use separate stdout and stderr. Drain both concurrently:
/// a full diagnostic pipe must never prevent the next output write.
pub(super) fn stream_report(
    mut cmd: Command,
    stop: &AtomicBool,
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
    let mut child = RunningChild(
        cmd.spawn()
            .map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?,
    );
    drop(cmd);

    let mut fds = vec![
        PollFd::new(&stdout, PollFlags::IN),
        PollFd::new(&stderr, PollFlags::IN),
    ];
    let timeout = Timespec {
        tv_sec: 0,
        tv_nsec: 35_000_000,
    };
    let mut buf = [0; 8192];
    let mut diagnostics = Vec::new();
    let mut truncated = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        if fds.is_empty()
            && let Some(status) = child.0.try_wait().map_err(|e| e.to_string())?
        {
            if status.success() {
                return Ok(ControlFlow::Continue(()));
            }
            return Err(format!(
                "dwarfsck ({status})\n{}",
                log_preview(&diagnostics, truncated, false)
            ));
        }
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
