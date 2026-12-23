//! Compare representative presets of the installed engine on identical bounded input.
use super::{Key, Report, Result, Tools, Update, message, pack, paths, preflight, size};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::DirBuilderExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const LIMIT: u64 = 8 * 1024 * 1024;
const LEVELS: [u8; 3] = [1, 4, 7];

fn sample(files: Vec<File>, input: &Path, stop: &AtomicBool) -> Result<u64> {
    let mut total = 0;
    let mut buffer = vec![0; 65536];
    let count = files.len();
    let mut files = files
        .into_iter()
        .map(|file| {
            let len = file.metadata().map_err(|e| e.to_string())?.len();
            Ok((len, file))
        })
        .collect::<Result<Vec<_>>>()?;
    // Short files leave their unused allowance for larger ones.
    files.sort_by_key(|(len, _)| *len);
    for (i, (_, file)) in files.into_iter().enumerate() {
        let mut reader = file.take((LIMIT - total) / (count - i) as u64);
        let mut dest = paths::private_file(&input.join(i.to_string()))?;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(message(Key::Cancelled).into());
            }
            let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            dest.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            total += n as u64;
        }
    }
    if total == 0 {
        return Err(message(Key::AutoEmpty).into());
    }
    Ok(total)
}

fn best<T: Copy>(results: &[(T, u64, Duration)]) -> Option<T> {
    let smallest = results.iter().map(|r| r.1).min()?;
    results
        .iter()
        .filter(|r| u128::from(r.1) * 100 <= u128::from(smallest) * 103)
        .min_by_key(|r| (r.2, r.1))
        .map(|r| r.0)
}

fn prepare(
    tools: &mut Tools,
    source: &Path,
    stop: &AtomicBool,
) -> Result<(tempfile::TempDir, u64)> {
    let o = &mut tools.options;
    if source.as_os_str().is_empty()
        || o.recompress
        || o.codec != crate::advanced::CODECS[0]
        || !o.filters.is_empty()
        || !o.input_list.is_empty()
        || !o.hotness_list.is_empty()
        || !o.header.is_empty()
        || !o.categories.is_empty()
    {
        return Err(message(Key::AutoUnsupported).into());
    }
    o.privacy = true;
    o.workers = "1".into();
    o.scanner_workers = "1".into();
    o.segmenter_workers = "1".into();
    let files = preflight::sample_files(source, stop)?;
    let parent = Path::new("/dev/shm");
    paths::trusted_directory(parent, true)?;
    let stage = paths::staging(&parent.join("sample"))?;
    let input = stage.path().join("input");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&input)
        .map_err(|e| e.to_string())?;
    let bytes = sample(files, &input, stop)?;
    Ok((stage, bytes))
}

pub(crate) fn choose_level(
    mut tools: Tools,
    source: &Path,
    stop: &AtomicBool,
    update: &mut dyn FnMut(Update),
) -> Result<(u8, Report)> {
    let (stage, bytes) = prepare(&mut tools, source, stop)?;
    let input = stage.path().join("input");
    let output = stage.path().join("sample.dwarfs");
    let mut results = Vec::new();
    let mut lines = vec![format!("{}: {}", message(Key::AutoSample), size(bytes))];
    for level in LEVELS {
        update(Update {
            output: format!(
                "{}\n{}: {level}",
                lines.join("\n"),
                message(Key::FieldLevel)
            ),
            percent: Some((results.len() * 100 / LEVELS.len()) as u8),
            pack: None,
        });
        let mut cmd = tools.command(super::MKDWARFS)?;
        pack::pack_args(&mut cmd, &tools, &input, &output, level)?;
        paths::private_file(&output)?;
        cmd.arg("--force");
        let start = Instant::now();
        super::checked(cmd, stop, false, &mut |_| {})?;
        let elapsed = start.elapsed();
        let n = output.metadata().map_err(|e| e.to_string())?.len();
        if n == 0 {
            return Err(message(Key::InvalidOutput).into());
        }
        fs::remove_file(&output).map_err(|e| e.to_string())?;
        results.push((level, n, elapsed));
        lines.push(format!(
            "{} {level}: {n} B, {:.3} s",
            message(Key::FieldLevel),
            elapsed.as_secs_f64()
        ));
    }
    stage.close().map_err(|e| e.to_string())?;
    let level = best(&results).ok_or_else(|| message(Key::AutoEmpty).to_owned())?;
    let smallest = results
        .iter()
        .map(|r| r.1)
        .min()
        .ok_or_else(|| message(Key::AutoEmpty).to_owned())?;
    let mut output = String::new();
    super::row(&mut output, message(Key::AutoSelected), &level.to_string());
    super::row(&mut output, message(Key::AutoSample), &super::exact(bytes));
    if smallest > bytes {
        super::row(
            &mut output,
            message(Key::ScanCaution),
            message(Key::LabGrowth),
        );
    }
    for (preset, n, elapsed) in results {
        super::row(
            &mut output,
            &format!("{} {preset}", message(Key::AutoPreset)),
            &format!(
                "{} (+{} B), {:.2} ms",
                super::exact(n),
                n - smallest,
                elapsed.as_secs_f64() * 1000.
            ),
        );
    }
    super::row(&mut output, message(Key::AutoRule), message(Key::AutoHint));
    Ok((
        level,
        Report {
            output,
            publication: None,
            details: Some(super::ReportView::Trials),
            partial: false,
        },
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Small,
    Balanced,
    Browse,
    Fast,
    LowMemory,
}

impl Goal {
    pub const ALL: [Self; 5] = [
        Self::Small,
        Self::Balanced,
        Self::Browse,
        Self::Fast,
        Self::LowMemory,
    ];

    pub fn key(self) -> Key {
        match self {
            Self::Small => Key::GoalSmall,
            Self::Balanced => Key::GoalBalanced,
            Self::Browse => Key::GoalBrowse,
            Self::Fast => Key::GoalFast,
            Self::LowMemory => Key::GoalLowMemory,
        }
    }

    pub fn apply(self, options: &mut crate::advanced::Options) -> u8 {
        let (level, codec, bits) = match self {
            Self::Small => (9, "auto", "24"),
            Self::Balanced => (7, "auto", "22"),
            Self::Browse => (3, "lz4", "18"),
            Self::Fast => (1, "auto", "20"),
            Self::LowMemory => (1, "auto", "18"),
        };
        options.codec = codec.into();
        options.bits = bits.into();
        if self == Self::LowMemory {
            options.workers = "1".into();
            options.scanner_workers = "1".into();
            options.segmenter_workers = "1".into();
            if !matches!(options.memory.trim().parse::<u64>(), Ok(1..=128)) {
                options.memory = "128".into();
            }
        }
        level
    }
}

// Measure end-to-end reads, including sandbox startup and tar framing.
// Select a nonempty numbered file for the single-file measurement.
fn read_time(
    tools: &Tools,
    image: &Path,
    member: Option<&str>,
    stop: &AtomicBool,
) -> Result<Duration> {
    let start = Instant::now();
    let mut cmd = super::sandbox(tools, super::DWARFSEXTRACT, image, None)?;
    cmd.args([
        "--input",
        "/input.dwarfs",
        "--format=gnutar",
        "--skip-devices",
        "--skip-specials",
    ]);
    if let Some(name) = member {
        cmd.arg(format!("--pattern=:{name}"));
    }
    tools.options.read(&mut cmd)?;
    let mut data = Vec::new();
    let end = super::process::stream_report(cmd, stop, |chunk| {
        if data.len() + chunk.len() > LIMIT as usize + 1024 * 1024 {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        data.extend_from_slice(chunk);
        Ok(std::ops::ControlFlow::Continue(()))
    })?;
    let elapsed = start.elapsed();
    if end.is_break() {
        return Err(message(Key::ContentInvalid).into());
    }
    let mut archive = tar::Archive::new(data.as_slice());
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.header().entry_type().is_file()
            && entry.size() > 0
            && member.is_none_or(|name| entry.path_bytes().as_ref() == name.as_bytes())
        {
            return Ok(elapsed);
        }
    }
    Err(message(Key::ContentInvalid).into())
}

fn recommend(results: &[(Goal, u64, Duration)], output: &mut String) -> Option<Goal> {
    if results.len() < 2 {
        return None;
    }
    let winner = best(results)?;
    let (_, bytes, time) = results.iter().find(|r| r.0 == winner)?;
    let (smallest, min_bytes, min_time) = results.iter().min_by_key(|r| (r.1, r.2))?;
    super::row(
        output,
        message(Key::LabPick),
        &format!(
            "{} (+{} B, {:.2} ms)",
            message(winner.key()),
            bytes - min_bytes,
            time.as_secs_f64() * 1000.
        ),
    );
    super::row(
        output,
        message(Key::LabMinimum),
        &format!(
            "{} ({} B, {:.2} ms)",
            message(smallest.key()),
            min_bytes,
            min_time.as_secs_f64() * 1000.
        ),
    );
    super::row(output, message(Key::AutoRule), message(Key::LabRule));
    Some(winner)
}

pub(crate) fn benchmark(
    mut tools: Tools,
    source: &Path,
    selected: [bool; 5],
    stop: &AtomicBool,
    update: &mut dyn FnMut(Update),
) -> Result<Report> {
    use super::{exact, pack_progress::PackProgress, process, row};
    let count = selected.iter().filter(|v| **v).count();
    if count == 0 {
        return Err(message(Key::AutoEmpty).into());
    }
    // Each chosen goal supplies its own codec, regardless of the previous preset.
    tools.options.codec = "auto".into();
    let (stage, bytes) = prepare(&mut tools, source, stop)?;
    let input = stage.path().join("input");
    let image = stage.path().join("sample.dwarfs");
    // Draw once per comparison so every candidate sees the same read workload.
    use std::hash::{BuildHasher, RandomState};
    let order = RandomState::new();
    let mut members = (0..32)
        .map(|n| n.to_string())
        .filter(|name| input.join(name).metadata().is_ok_and(|m| m.len() > 0))
        .collect::<Vec<_>>();
    members.sort_by_cached_key(|name| order.hash_one(name));
    members.truncate(3);
    if members.is_empty() {
        return Err(message(Key::AutoEmpty).into());
    }
    let mut output = String::new();
    row(&mut output, message(Key::AutoSample), &exact(bytes));
    row(
        &mut output,
        message(Key::ScanCaution),
        message(Key::LabHint),
    );
    let mut measurements = Vec::with_capacity(count);
    for (i, (goal, _)) in Goal::ALL
        .into_iter()
        .zip(selected)
        .filter(|(_, chosen)| *chosen)
        .enumerate()
    {
        let mut candidate = tools.clone();
        let level = goal.apply(&mut candidate.options);
        update(Update {
            output: format!("{output}\n{}", message(goal.key())),
            percent: Some((i * 100 / count) as u8),
            pack: None,
        });
        let mut cmd = candidate.command(super::MKDWARFS)?;
        pack::pack_args(&mut cmd, &candidate, &input, &image, level)?;
        paths::private_file(&image)?;
        cmd.arg("--force");
        let mut progress = PackProgress::default();
        progress.sample_peak_kib = Some(0);
        let start = Instant::now();
        let (status, log, truncated) =
            process::read_command(cmd, stop, true, Some(&mut progress), &mut |_| {})?;
        let elapsed = start.elapsed();
        if !status.success() {
            return Err(format!(
                "{} ({status})\n{}",
                message(goal.key()),
                process::log_preview(&log, truncated, true)
            ));
        }
        let length = image.metadata().map_err(|e| e.to_string())?.len();
        if length == 0 {
            return Err(message(Key::InvalidOutput).into());
        }
        measurements.push((goal, length, elapsed));
        let checker = candidate.pack_checker();
        let read = read_time(&checker, &image, None, stop)?;
        let mut one = Duration::ZERO;
        for member in &members {
            one += read_time(&checker, &image, Some(member), stop)?;
        }
        one /= members.len() as u32;
        fs::remove_file(&image).map_err(|e| e.to_string())?;
        let ram = progress
            .sample_peak_kib
            .filter(|&k| k > 0)
            .map(|k| size(k.saturating_mul(1024)))
            .unwrap_or_else(|| "—".into());
        let dedup = progress.metrics.dedup_saved;
        let rate = |duration: Duration| size((bytes as f64 / duration.as_secs_f64()) as u64);
        row(
            &mut output,
            message(goal.key()),
            &format!(
                "{} {level}, {}, {}",
                message(Key::FieldLevel),
                candidate.options.codec,
                size(
                    1 << candidate
                        .options
                        .bits
                        .parse::<u32>()
                        .expect("preset block bits")
                )
            ),
        );
        row(
            &mut output,
            message(Key::PackSize),
            &format!(
                "{}, {:.1}%",
                exact(length),
                100. * length as f64 / bytes as f64
            ),
        );
        row(
            &mut output,
            message(Key::PackSpeed),
            &format!("{}/s ({:.3} s)", rate(elapsed), elapsed.as_secs_f64()),
        );
        row(
            &mut output,
            message(Key::PackMemory),
            &format!("RSS ≈ {ram}"),
        );
        row(
            &mut output,
            message(Key::PackDedupSaved),
            if dedup.is_empty() { "—" } else { &dedup },
        );
        row(
            &mut output,
            message(Key::LabRead),
            &format!("{}/s ({:.3} s)", rate(read), read.as_secs_f64()),
        );
        row(
            &mut output,
            message(Key::LabSingle),
            &format!("{:.2} ms (n={})", one.as_secs_f64() * 1000., members.len()),
        );
    }
    stage.close().map_err(|e| e.to_string())?;
    let mut summary = String::new();
    let recommended = recommend(&measurements, &mut summary);
    if measurements.iter().all(|m| m.1 > bytes) {
        row(
            &mut summary,
            message(Key::ScanCaution),
            message(Key::LabGrowth),
        );
    }
    if !summary.is_empty() {
        output = format!("{summary}\n{output}");
    }
    Ok(Report {
        output,
        publication: None,
        details: Some(super::ReportView::Lab { recommended }),
        partial: false,
    })
}

#[test]
fn compression_lab_runs_chosen_goals_and_reports_full_and_single_reads() -> Result<()> {
    let source = tempfile::tempdir().unwrap();
    for name in ["a", "b", "c", "d"] {
        fs::write(source.path().join(name), vec![32u8; 8192]).unwrap();
    }
    let mut tools = Tools::default();
    tools.options.memory = " 96 ".into();
    Goal::LowMemory.apply(&mut tools.options);
    assert_eq!(tools.options.memory.trim(), "96");
    assert_eq!(tools.options.workers, "1");
    let report = benchmark(
        Tools::default(),
        source.path(),
        [true; 5],
        &AtomicBool::new(false),
        &mut |_| {},
    )?;
    for goal in Goal::ALL {
        assert!(report.output.contains(message(goal.key())));
    }
    assert_eq!(report.output.matches("ms (n=3)").count(), 5);
    assert!(!report.output.lines().any(|line| {
        line.split_once('\t')
            .is_some_and(|(key, _)| key == message(Key::ActionReadAttribute))
    }));
    for label in [
        Key::LabSingle,
        Key::PackMemory,
        Key::PackDedupSaved,
        Key::PackSpeed,
        Key::LabRead,
    ] {
        assert_eq!(
            report
                .output
                .matches(&format!("\n{}\t", message(label)))
                .count(),
            5
        );
    }
    assert!(matches!(
        report.details,
        Some(super::ReportView::Lab {
            recommended: Some(_)
        })
    ));
    assert!(report.output.contains("Recommended profile"));
    assert!(report.output.contains("3%"));
    assert!(
        benchmark(
            tools,
            source.path(),
            [true; 5],
            &AtomicBool::new(true),
            &mut |_| {}
        )
        .is_err()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fastest_is_eligible_only_within_three_percent_of_smallest_image() {
        assert_eq!(
            best(&[
                (1, 104, Duration::ZERO),
                (4, 103, Duration::from_secs(2)),
                (7, 100, Duration::from_secs(4))
            ]),
            Some(4)
        );
        assert_eq!(best::<u8>(&[]), None);
    }
    #[test]
    fn recommend_only_measured_profiles_and_explain_the_size_cost() {
        let ms = Duration::from_millis;
        let measurements = [
            (Goal::Small, 100, ms(100)),
            (Goal::Fast, 104, ms(1)),
            (Goal::Balanced, 103, ms(20)),
        ];
        let mut out = String::new();
        assert_eq!(recommend(&measurements, &mut out), Some(Goal::Balanced));
        assert!(out.contains("+3 B") && out.contains("20.00 ms"), "{out}");
        assert_eq!(recommend(&measurements[..1], &mut String::new()), None);
        assert_eq!(recommend(&[], &mut String::new()), None);
        assert_eq!(
            best(&[
                (Goal::Fast, u64::MAX, ms(1)),
                (Goal::Small, u64::MAX - 1, ms(1))
            ]),
            Some(Goal::Small)
        );
    }
    #[test]
    fn sampling_caps_input_and_never_follows_links() -> Result<()> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let source = root.path().join("source");
        fs::create_dir(&source).unwrap();
        let stop = AtomicBool::new(false);
        std::os::unix::fs::symlink("/proc/self/status", source.join("link")).unwrap();
        assert!(preflight::sample_files(&source, &stop)?.is_empty());
        for i in 0..40 {
            File::create(source.join(i.to_string()))
                .unwrap()
                .set_len(LIMIT)
                .unwrap();
        }
        let files = preflight::sample_files(&source, &stop)?;
        assert_eq!(files.len(), 32);
        assert_eq!(sample(files, root.path(), &stop)?, LIMIT);
        assert!(preflight::sample_files(&source, &AtomicBool::new(true)).is_err());
        Ok(())
    }
}
