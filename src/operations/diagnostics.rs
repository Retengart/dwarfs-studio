//! Probe only the executables used by this build, without mounting an image.
use super::{
    BWRAP, DWARFS, DWARFSCK, DWARFSEXTRACT, Key, MKDWARFS, Report, ReportView, Result, Tools,
    bounded_report, exact, message, paths, row, tool,
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn probe(tools: &Tools, binary: &str, stop: &AtomicBool) -> Result<String> {
    let mut cmd = tools.command(binary)?;
    cmd.arg(if binary == MKDWARFS { "-H" } else { "-h" });
    let bytes = bounded_report(cmd, stop, 256 * 1024)?
        .ok_or_else(|| message(Key::DetailLimit).to_owned())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn index_writable(db: &rusqlite::Connection) -> bool {
    db.execute_batch("CREATE TABLE probe(value INTEGER); INSERT INTO probe VALUES (1);")
        .is_ok()
}

pub(crate) fn run(tools: &Tools, gpu: Option<(String, bool)>, stop: &AtomicBool) -> Result<Report> {
    let mut output = String::new();
    let mut partial = false;
    let mut add = |name: &str, value: Option<String>| {
        if value.is_none() {
            partial = true;
        }
        row(
            &mut output,
            name,
            value.as_deref().unwrap_or(message(Key::DiagUnavailable)),
        );
    };
    let ok = || message(Key::DiagAvailable).to_owned();
    add(
        message(Key::DiagTools),
        Some(
            message(if cfg!(feature = "bundled") {
                Key::EditionBundled
            } else {
                Key::EditionSystem
            })
            .into(),
        ),
    );
    for program in [MKDWARFS, DWARFSCK, DWARFSEXTRACT, DWARFS] {
        let name = program.rsplit('/').next().unwrap_or(program);
        let help = probe(tools, program, stop).ok();
        if stop.load(Ordering::Relaxed) {
            return Err(message(Key::Cancelled).into());
        }
        let version = help.as_deref().and_then(|s| {
            s.lines()
                .find(|line| line.starts_with(name) && line.contains("(v"))
        });
        add(name, version.map(str::to_owned));
        if program == MKDWARFS {
            let codecs = help
                .as_deref()
                .and_then(|s| s.split_once("Compression algorithms:"))
                .map(|(_, text)| {
                    text.lines()
                        .skip(1)
                        .take_while(|line| line.starts_with(' '))
                        .filter_map(|line| {
                            line.strip_prefix("  ")
                                .filter(|s| s.starts_with(char::is_alphanumeric))
                        })
                        .filter_map(|s| s.split_whitespace().next())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .filter(|s| !s.is_empty());
            add(message(Key::DiagCodecs), codecs);
        }
    }
    let sandbox = tools.path(DWARFSCK).is_ok_and(|binary| {
        let mut cmd = tool(BWRAP);
        cmd.args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
        ])
        .arg(binary)
        .args([DWARFSCK, "--", DWARFSCK, "-h"]);
        bounded_report(cmd, stop, 256 * 1024)
            .ok()
            .flatten()
            .is_some_and(|v| !v.is_empty())
    });
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    add(message(Key::DiagSandbox), sandbox.then(ok));
    if !sandbox {
        let hint = if matches!(Path::new(BWRAP).try_exists(), Ok(false)) {
            Key::SandboxMissing
        } else {
            Key::SandboxCheck
        };
        add("Bubblewrap", Some(message(hint).to_owned()));
    }
    add(
        message(Key::DiagFuse),
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/fuse")
            .ok()
            .map(|_| ok()),
    );
    let shm = Path::new("/dev/shm");
    add(
        message(Key::DiagScratch),
        paths::trusted_directory(shm, true)
            .ok()
            .and_then(|_| paths::staging(&shm.join("probe")).ok())
            .and_then(|_| crate::advanced::space(shm).ok())
            .map(exact),
    );
    add(
        message(Key::DiagCache),
        paths::temporary_index()
            .ok()
            .filter(index_writable)
            .and_then(|_| paths::cache_directory().ok())
            .and_then(|p| crate::advanced::space(&p).ok())
            .map(exact),
    );
    if let Some((device, software)) = gpu {
        add(
            message(Key::DiagGraphics),
            Some(if software {
                format!("{} ({device})", message(Key::DiagSoftware))
            } else {
                device
            }),
        );
    }
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    Ok(Report {
        publication: None,
        details: Some(ReportView::Diagnostics),
        output,
        partial,
    })
}

#[test]
fn configured_programs_and_sandbox_run_without_touching_user_images() {
    let report = run(&Tools::default(), None, &AtomicBool::new(false)).unwrap();
    for tool in ["mkdwarfs", "dwarfsck", "dwarfsextract", "dwarfs"] {
        assert!(
            report.output.contains(&format!("{tool}\t{tool} (v")),
            "{}",
            report.output
        );
    }
    assert!(report.output.contains("zstd"));
    assert!(report.output.contains("Sandbox test\tAvailable"));
    assert!(run(&Tools::default(), None, &AtomicBool::new(true)).is_err());
}

#[test]
fn opening_an_index_is_not_enough_if_the_first_write_fails() {
    let db = paths::temporary_index().unwrap();
    db.execute_batch("PRAGMA max_page_count=1").unwrap();
    assert!(!index_writable(&db));
    assert!(index_writable(&paths::temporary_index().unwrap()));
}
