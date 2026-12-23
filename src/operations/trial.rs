//! A measured image remains private until the user accepts this exact inode.
use super::{
    ImageStamp, Key, Operation, PackMetrics, PathKey, Publication, Report, Result, Tools, Update,
    compare::Files, filters, local_compare, message, pack, pack_progress::SourceChecks, paths,
    with_path,
};
use rustix::fs::{FileType, Stat};
use std::{
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Debug)]
pub(super) struct Trial {
    stage: tempfile::TempDir,
    target: PathBuf,
    stamp: ImageStamp,
}

fn changed() -> String {
    message(Key::ComparisonChanged).to_owned()
}

fn identity(stat: &Stat) -> String {
    format!(
        "{}:{}:{}:{}:{}",
        stat.st_dev, stat.st_ino, stat.st_size, stat.st_ctime, stat.st_ctime_nsec
    )
}

// Record the source before packing. Only hash regular files included by the engine.
// The comparison table and manifest both live in the same bounded scratch index.
fn manifest(tools: &Tools, source: &Path, stop: &AtomicBool) -> Result<Files> {
    let files = Files::new()?;
    files.db.execute_batch("CREATE TABLE expected(path BLOB PRIMARY KEY, stamp TEXT, seen INTEGER DEFAULT 0, mode INTEGER, uid INTEGER, gid INTEGER, mtime INTEGER) WITHOUT ROWID")
        .map_err(|e| e.to_string())?;
    let filter = if tools.options.filters.trim().is_empty() {
        None
    } else {
        let db = filters::index(tools, source, stop)?;
        // Validate every regular file, including those beneath a pruned tree.
        filters::list(&db, stop, None)?;
        Some(db)
    };
    local_compare::walk_entries(source, stop, |path, stat, _| {
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return Ok(());
        }
        let included = match &filter {
            Some(db) => db
                .prepare_cached("SELECT included IS 1 FROM input WHERE path=? AND size IS NOT NULL")
                .and_then(|mut q| {
                    q.query_row([path.to_str().unwrap_or_default()], |row| {
                        row.get::<_, bool>(0)
                    })
                })
                .map_err(|_| changed())?,
            None => true,
        };
        files
            .db
            .prepare_cached(
                "INSERT INTO expected(path,stamp,mode,uid,gid,mtime) VALUES(?,?,?,?,?,?)",
            )
            .and_then(|mut q| {
                q.execute(rusqlite::params![
                    path.as_os_str().as_bytes(),
                    included.then(|| identity(stat)),
                    stat.st_mode & 0o7777,
                    stat.st_uid,
                    stat.st_gid,
                    stat.st_mtime
                ])
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    })?;
    Ok(files)
}

fn verify(
    mut files: Files,
    tools: &Tools,
    source: &Path,
    image: &Path,
    stop: &AtomicBool,
) -> Result<SourceChecks> {
    files.image(&tools.pack_checker(), image, stop)?;
    files.right = true;
    local_compare::walk_selected(
        source,
        stop,
        |_| Ok(true),
        |path, stat| {
            files
                .db
                .prepare_cached(
                    "UPDATE expected SET seen=1 WHERE path=? AND (stamp IS NULL OR stamp=?)
                 RETURNING stamp IS NOT NULL",
                )
                .and_then(|mut q| {
                    q.query_row(
                        rusqlite::params![path.as_os_str().as_bytes(), identity(stat)],
                        |r| r.get::<_, bool>(0),
                    )
                })
                .map_err(|_| changed())
        },
        |path, digest, size| files.insert_sized(path, digest, Some(size)),
    )?;
    let mismatch = files
        .db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM expected WHERE stamp IS NOT NULL AND seen=0)
        OR EXISTS(SELECT 1 FROM files WHERE a IS NOT b)",
            [],
            |r| r.get::<_, bool>(0),
        )
        .map_err(|e| e.to_string())?;
    if mismatch {
        return Err(format!(
            "{}\n{}",
            message(Key::PackCheckFailed),
            message(Key::ContentScope)
        ));
    }
    files
        .db
        .query_row(
            "SELECT count(*), count(*) FILTER(WHERE f.mode IS NOT e.mode),
          count(*) FILTER(WHERE f.uid IS NOT e.uid), count(*) FILTER(WHERE f.gid IS NOT e.gid),
          count(*) FILTER(WHERE f.mtime IS NOT e.mtime)
         FROM files f JOIN expected e USING(path)",
            [],
            |r| {
                Ok(SourceChecks {
                    regular_files: r.get(0)?,
                    mode_differences: r.get(1)?,
                    uid_differences: r.get(2)?,
                    gid_differences: r.get(3)?,
                    mtime_differences: r.get(4)?,
                })
            },
        )
        .map_err(|e| e.to_string())
}

pub(crate) fn build(
    mut tools: Tools,
    operation: Operation,
    verify_source: bool,
    stop: &AtomicBool,
    update: &mut dyn FnMut(Update),
) -> Result<Report> {
    let Operation::Pack {
        source,
        output,
        level,
    } = operation
    else {
        return Err(message(Key::InvalidOutput).into());
    };
    let target = paths::destination(&output)?;
    let source = std::path::absolute(source).map_err(|e| e.to_string())?;
    if !tools.options.recompress {
        paths::trusted_directory(&source, false)?;
    }
    let source = paths::existing(&source, !tools.options.recompress)?;
    if target.starts_with(&source) {
        return Err(message(Key::OutsideSource).into());
    }
    let expected = if verify_source {
        if tools.options.recompress || !tools.options.input_list.is_empty() {
            return Err(message(Key::AdvListFilter).into());
        }
        tools.options.verify_pack = true;
        Some(manifest(&tools, &source, stop)?)
    } else {
        None
    };
    let stage = paths::staging(&target)?;
    let image = stage.path().join("trial.dwarfs");
    let mut final_metrics = None;
    pack::run(&tools, &source, &image, level, stop, &mut |event| {
        if event.pack.as_ref().is_some_and(|m| m.image_bytes.is_some()) {
            final_metrics = event.pack;
        } else {
            update(event);
        }
    })?;
    let mut metrics = final_metrics.ok_or_else(changed)?;
    let stamp = metrics.published.take().ok_or_else(changed)?.1;
    stamp.verify(&image)?;
    if let Some(files) = expected {
        metrics.checking_source = true;
        update(Update {
            pack: Some(metrics.clone()),
            percent: None,
            output: message(Key::ContentRunning).into(),
        });
        metrics.source_checks = Some(verify(files, &tools, &source, &image, stop)?);
        stamp.verify(&image)?;
        metrics.checking_source = false;
    }
    if stop.load(Ordering::Relaxed) {
        return Err(message(Key::Cancelled).into());
    }
    metrics.trial = Some(Arc::new(Trial {
        stage,
        target,
        stamp,
    }));
    let output = message(Key::TrialReady).to_owned();
    update(Update {
        pack: Some(metrics),
        percent: Some(100),
        output: output.clone(),
    });
    Ok(Report {
        output,
        publication: None,
        details: None,
        partial: false,
    })
}

impl PackMetrics {
    pub fn is_trial(&self) -> bool {
        self.trial.is_some()
    }

    pub(crate) fn accept(
        mut self,
        stop: &AtomicBool,
        update: &mut dyn FnMut(Update),
    ) -> Result<Report> {
        let trial = self.trial.take().ok_or_else(changed)?;
        let image = trial.stage.path().join("trial.dwarfs");
        let target = paths::destination(&trial.target)?;
        if target != trial.target {
            return Err(changed());
        }
        paths::trusted_directory(trial.stage.path(), false)?;
        let pinned = rustix::fs::open(
            &image,
            rustix::fs::OFlags::PATH | rustix::fs::OFlags::CLOEXEC | rustix::fs::OFlags::NOFOLLOW,
            rustix::fs::Mode::empty(),
        )
        .map(std::fs::File::from)
        .map_err(|_| changed())?;
        let meta = pinned.metadata().map_err(|_| changed())?;
        if !meta.is_file() || ImageStamp::from_metadata(&meta) != trial.stamp {
            return Err(changed());
        }
        paths::publish(&image, &target, stop)?;
        self.published = pinned
            .metadata()
            .ok()
            .map(|m| Arc::new((target.clone(), ImageStamp::from_metadata(&m))));
        let output = with_path(PathKey::Saved, &target);
        update(Update {
            pack: Some(self),
            percent: Some(100),
            output: output.clone(),
        });
        Ok(Report {
            output,
            publication: Some(Publication::Image(target)),
            details: None,
            partial: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::MetadataExt};

    #[test]
    fn trial_publish_preserves_the_measured_inode_and_rejects_conflicts() -> Result<()> {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("input");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("keep.txt"), b"keep").unwrap();
        fs::write(source.join("other"), b"exclude").unwrap();
        let target = root.path().join("archive.dwarfs");
        let operation = Operation::Pack {
            source: source.clone(),
            output: target.clone(),
            level: 1,
        };
        let stop = AtomicBool::new(false);
        let mut tools = Tools::default();
        tools.options.filters = "+ keep.txt; - *".into();
        tools.options.timestamp = "1".into();
        let mut done = None;
        let result = build(tools, operation, true, &stop, &mut |u| done = u.pack)?;
        assert!(result.publication.is_none());
        assert!(!target.exists());
        let metrics = done.unwrap();
        assert!(metrics.verify && metrics.published.is_none());
        let checks = metrics.source_checks.as_ref().unwrap();
        assert_eq!(checks.regular_files, 1);
        assert_eq!(checks.mtime_differences, 1);
        let staged = metrics
            .trial
            .as_ref()
            .unwrap()
            .stage
            .path()
            .join("trial.dwarfs");
        let ino = staged.metadata().unwrap().ino();
        fs::write(&target, b"preserve").unwrap();
        assert!(metrics.clone().accept(&stop, &mut |_| {}).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"preserve");
        fs::remove_file(&target).unwrap();
        assert!(
            metrics
                .clone()
                .accept(&AtomicBool::new(true), &mut |_| {})
                .is_err()
        );
        assert!(!target.exists());
        fs::remove_dir_all(&source).unwrap();
        let mut saved = None;
        metrics.accept(&stop, &mut |u| saved = u.pack)?;
        assert_eq!(target.metadata().unwrap().ino(), ino);
        assert!(!staged.exists());
        let report = root.path().join("report.json");
        saved
            .unwrap()
            .export_report(&report, std::time::Duration::ZERO, &stop)?;
        let json: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        assert_eq!(json["regular_file_sha256_check_passed"], true);
        assert_eq!(json["source_checks"]["mtime_differences"], 1);
        Ok(())
    }

    #[test]
    fn trial_rejects_a_modified_image_and_cleans_up_on_discard() -> Result<()> {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("input");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("one"), b"123").unwrap();
        let target = root.path().join("archive.dwarfs");
        let op = Operation::Pack {
            source: source.clone(),
            output: target.clone(),
            level: 1,
        };
        let stop = AtomicBool::new(false);
        let tools = Tools::default();
        let before = manifest(&tools, &source, &stop)?;
        let mut done = None;
        build(tools.clone(), op, false, &stop, &mut |u| done = u.pack)?;
        let metrics = done.unwrap();
        let staged = metrics
            .trial
            .as_ref()
            .unwrap()
            .stage
            .path()
            .join("trial.dwarfs");
        fs::write(source.join("one"), b"changed").unwrap();
        assert!(verify(before, &tools, &source, &staged, &stop).is_err());
        let current = manifest(&tools, &source, &stop)?;
        assert!(verify(current, &tools, &source, &staged, &stop).is_err());
        fs::write(&staged, b"replacement").unwrap();
        assert!(metrics.accept(&stop, &mut |_| {}).is_err());
        assert!(!staged.exists());
        assert!(!target.exists());
        Ok(())
    }
}
