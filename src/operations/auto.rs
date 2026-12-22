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

fn best(results: &[(u8, u64, Duration)]) -> Option<u8> {
    let smallest = results.iter().map(|r| r.1).min()?;
    results
        .iter()
        .filter(|r| u128::from(r.1) * 100 <= u128::from(smallest) * 103)
        .min_by_key(|r| (r.2, r.1))
        .map(|r| r.0)
}

pub(crate) fn choose_level(
    mut tools: Tools,
    source: &Path,
    stop: &AtomicBool,
    update: &mut dyn FnMut(Update),
) -> Result<(u8, Report)> {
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
    let mut output = String::new();
    super::row(&mut output, message(Key::AutoSelected), &level.to_string());
    super::row(&mut output, message(Key::AutoSample), &super::exact(bytes));
    for (preset, n, elapsed) in results {
        super::row(
            &mut output,
            &format!("{} {preset}", message(Key::AutoPreset)),
            &format!("{}, {:.3} s", super::exact(n), elapsed.as_secs_f64()),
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
        assert_eq!(best(&[]), None);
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
