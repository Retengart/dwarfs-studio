//! Worker startup, cancellation, progress and completion.
use super::*;
use crate::operations::Update;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

impl State {
    pub(super) fn prepare_operation(&mut self, operation: &Operation) -> Option<PackRun> {
        if let Operation::Mount { mountpoint, .. } = operation {
            *self.field_mut(Field::Mountpoint) = mountpoint.display().to_string();
        }
        self.used_image = match operation {
            Operation::Inspect { image, .. }
            | Operation::Extract { image, .. }
            | Operation::Mount { image, .. } => Some(image.display().to_string()),
            _ => None,
        };
        match operation {
            Operation::Pack { output, .. } => Some(PackRun {
                destination: output.display().to_string(),
                metrics: Default::default(),
                elapsed: std::time::Duration::ZERO,
                started: std::time::Instant::now(),
            }),
            _ => None,
        }
    }

    pub(super) fn launch(
        &mut self,
        operation: Operation,
        recovery: Option<operations::ImageCheck>,
    ) {
        let mut tools = match self.for_operation(&operation) {
            Ok(t) => t,
            Err(e) => return self.fail(e),
        };
        tools.recovery = recovery;
        let packing = self.prepare_operation(&operation);
        self.start(
            operation.active_key(),
            operation.cancellable(),
            move |stop, update| operation.run(&tools, stop, update),
        );
        if self.busy() {
            self.packing = packing;
        }
    }

    pub fn cancel(&mut self) {
        if matches!(self.status, Status::RecoveryRequired(_)) {
            self.status = Status::Cancelled;
            self.output = self.language.text(Key::Cancelled).into();
            return;
        }
        if let Some(job) = &self.job
            && job.cancellable
        {
            job.stop.store(true, Ordering::SeqCst);
            self.status = Status::Cancelling;
        }
    }

    pub fn poll(&mut self) -> Option<String> {
        let job = self.job.as_ref()?;
        // Receive completion first so the final counters cannot arrive between polls and be lost.
        let result = job.finished.try_recv();
        // A claimed operation may keep running after its queue update is durable.
        if let Some(rx) = &self.queue_commit {
            for commit in rx.try_iter() {
                match commit {
                    queue::Commit::Updated(queue) => self.queue = queue,
                    queue::Commit::Requeued(queue) => {
                        self.queue = queue;
                        if let Some(run) = &mut self.queue_run {
                            run.requeued = true;
                        }
                    }
                    queue::Commit::Failed(error) => {
                        if let Some(run) = &mut self.queue_run {
                            run.acknowledgement_error = Some(error);
                        }
                    }
                }
            }
        }
        if job.label != Key::Queue
            && job.pack_report.is_none()
            && let Some(pack) = &mut self.packing
        {
            pack.elapsed = pack.started.elapsed();
        }
        if self.draining
            && let Some(run) = &mut self.queue_run
        {
            run.tick();
        }
        let pending = job.latest.lock().ok().and_then(|mut slot| slot.take());

        if let Some(update) = pending {
            self.percent = update.percent.or(self.percent);
            if let (Some(pack), Some(metrics)) = (&mut self.packing, update.pack) {
                pack.metrics = metrics;
            }
            self.output = update.output;
        }
        let mut result = match result {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(self.language.text(Key::Disconnected).into()),
            Err(TryRecvError::Empty) => return None,
        };
        let stopped = job.stop.load(Ordering::Relaxed);
        let cancelled = job.language.text(Key::Cancelled);
        // Discard read-only results if Cancel arrived between worker completion
        // and this poll. Never reinterpret errors or already published outputs.
        if stopped
            && let Ok(report) = &result
            && (self
                .packing
                .as_ref()
                .is_some_and(|run| run.metrics.is_trial())
                || matches!(
                    report.details,
                    Some(operations::ReportView::Trials | operations::ReportView::Lab { .. })
                )
                || job.read_only_comparison
                || matches!(
                    report.publication,
                    Some(
                        operations::Publication::NoMatches
                            | operations::Publication::RecoveryRequired(_)
                    )
                )
                || self.tree.is_some()
                || self.pending_comparison.is_some()
                || matches!(
                    report.details,
                    Some(
                        operations::ReportView::Diagnostics
                            | operations::ReportView::Duplicates
                            | operations::ReportView::Space
                            | operations::ReportView::Usage
                            | operations::ReportView::Folder
                            | operations::ReportView::Filters
                    )
                ))
        {
            result = Err(cancelled.into());
        }
        if let Some(level) = &job.auto_level
            && result.is_ok()
        {
            if stopped {
                result = Err(cancelled.into());
            } else if let Ok(level) = level.try_recv() {
                self.fields[Field::Level as usize] = level.to_string();
            } else {
                result = Err(self.language.text(Key::Disconnected).into());
            }
        }
        let label = job.label;
        let manual_offset = job.manual_offset;
        let editing = self.editing_queue();
        let report = self.job.take().and_then(|mut job| job.pack_report.take());
        self.queue_commit = None;
        if editing {
            self.queue_error = result.err();
            if self.status == Status::Running(Key::Queue) {
                self.status = if self.queue_error.is_some() {
                    Status::Failed
                } else {
                    Status::Done
                };
            }
            return None;
        }
        if let Some((right, rx)) = self.pending_selection.take()
            && result.is_ok()
        {
            if stopped {
                result = Err(cancelled.into());
            } else if let Err(error) = rx
                .try_recv()
                .map_err(|e| e.to_string())
                .and_then(|tree| self.commit_selection(right, tree))
            {
                result = Err(error);
            }
        }
        if let Some(rx) = self.pending_comparison.take() {
            self.comparison = result.is_ok().then(|| rx.try_recv().ok()).flatten();
        }
        if let Some(rx) = self.tree.take()
            && result.is_ok()
            && let Ok(browser) = rx.try_recv()
        {
            self.browser = browser;
        }
        self.percent = None;

        let mut publication = None;
        match result {
            Ok(report) => {
                publication = report.publication;
                if let Some(operations::Publication::Image(image)) = &publication
                    && let Some(path) = image.to_str()
                {
                    self.used_image = Some(path.to_owned());
                    self.open_image(path.to_owned());
                }
                if !self.draining {
                    self.details = report.details;
                }
                self.output = report.output;
                self.status = match publication {
                    Some(operations::Publication::RecoveryRequired(_)) if self.draining => {
                        Status::Failed
                    }
                    Some(operations::Publication::RecoveryRequired(id)) => {
                        Status::RecoveryRequired(id)
                    }
                    Some(operations::Publication::Extraction {
                        recovered: true, ..
                    }) => Status::Warnings,
                    Some(operations::Publication::NoMatches) => Status::NoMatches,
                    _ if report.partial => Status::Partial,
                    _ => Status::Done,
                };
            }
            Err(error) if self.comparison.is_some() => {
                let key = if stopped && error == cancelled {
                    self.status = Status::Cancelled;
                    Key::Cancelled
                } else {
                    self.status = Status::Failed;
                    Key::StatusFailed
                };
                self.output = format!("{}\t{error:?}\n{}", self.language.text(key), self.output);
            }
            Err(error) if stopped && error == cancelled => {
                self.status = Status::Cancelled;
                self.output = error;
            }
            Err(error) => {
                self.fail(error);
                self.details = operations::read_error(label, manual_offset, &self.output);
            }
        }
        let success = matches!(
            self.status,
            Status::Done | Status::Warnings | Status::Partial | Status::NoMatches
        );
        if !success {
            self.packing = None;
        }
        if let Some(run) = report
            && !(success && run.metrics.is_trial())
        {
            self.packing = Some(*run);
        }
        let used = self.used_image.take().filter(|_| success);
        if self.draining {
            self.queue_outcome(publication);
            if !stopped
                && success
                && self.unfinished_job().is_none()
                && self.queued().next().is_some()
            {
                self.next();
            } else {
                self.finish_queue();
            }
        }
        used
    }

    pub fn fail(&mut self, error: String) {
        if !self.busy() {
            self.packing = None;
        }
        self.details = None;
        self.status = Status::Failed;
        self.output = error;
    }

    pub(super) fn start(
        &mut self,
        label: Key,
        cancellable: bool,
        run: impl FnOnce(&AtomicBool, &mut dyn FnMut(Update)) -> Result<Report, String> + Send + 'static,
    ) {
        let editing = label == Key::Queue;
        if !editing {
            self.comparison = None;
            self.packing = None;
            self.details = None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        let worker_stop = Arc::clone(&stop);
        let worker_latest = Arc::clone(&latest);
        let (sender, finished) = mpsc::sync_channel(1);
        let language = self.language;
        let worker = thread::Builder::new()
            .name("dwarfs-command".into())
            .spawn(move || {
                locale::set_worker_language(language);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(&worker_stop, &mut |update| {
                        if let Ok(mut pending) = worker_latest.lock() {
                            *pending = Some(update);
                        }
                    })
                }))
                .unwrap_or_else(|_| Err(language.text(Key::Panic).into()));
                let _ = sender.send(result);
            });
        match worker {
            Ok(handle) => {
                self.job = Some(Job {
                    language,
                    pack_report: None,
                    auto_level: None,
                    read_only_comparison: false,
                    label,
                    manual_offset: !self.options.offset.is_empty(),
                    handle: Some(handle),
                    stop,
                    cancellable,
                    latest,
                    finished,
                });
                // An edit is independent of the displayed report and its completion state.
                if !editing
                    || (self.output.is_empty() && self.details.is_none() && self.packing.is_none())
                {
                    self.status = Status::Running(label);
                }
                self.percent = None;
                if !editing {
                    self.output.clear();
                }
            }
            Err(error) => {
                self.tree = None;
                self.pending_comparison = None;
                self.draining = false;
                self.used_image = None;
                let error = format!("{}: {error}", self.language.text(Key::Spawn));
                if editing {
                    self.queue_error = Some(error);
                } else {
                    self.fail(error);
                }
            }
        }
    }
}
pub(super) struct Job {
    language: Language,
    pub(super) pack_report: Option<Box<PackRun>>,
    pub(super) auto_level: Option<Receiver<u8>>,
    pub(super) read_only_comparison: bool,
    pub(super) label: Key,
    pub(super) manual_offset: bool,
    handle: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    pub(super) cancellable: bool,
    latest: Arc<Mutex<Option<Update>>>,
    finished: Receiver<Result<Report, String>>,
}

#[cfg(test)]
impl Job {
    pub(super) fn finish_before_poll(&mut self) {
        self.handle.take().unwrap().join().unwrap();
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.cancellable {
            self.stop.store(true, Ordering::SeqCst);
        }
        // A filesystem or FUSE operation can stall in the kernel. A timed-out
        // worker must never hold up window teardown indefinitely.
        if matches!(
            self.finished
                .recv_timeout(std::time::Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = writeln!(
                std::io::stderr(),
                "DwarFS worker did not stop within the shutdown grace period"
            );
            return;
        }
        if let Some(handle) = self.handle.take()
            && handle.is_finished()
            && handle.join().is_err()
        {
            let _ = writeln!(std::io::stderr(), "DwarFS worker panicked");
        }
    }
}

#[test]
fn cancel_after_reservation_failure_preserves_the_error_and_failure_total() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = State::new(Some("/sample.dwarfs".into()));
    state.load_queue(dir.path().join("queue.json")).unwrap();
    state.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
    let _holder = crate::library::sibling_lock(&dir.path().join("queue-run.lock")).unwrap();
    state.next();
    // Complete the worker, then click cancel before the UI observes its result.
    state
        .job
        .as_mut()
        .unwrap()
        .handle
        .take()
        .unwrap()
        .join()
        .unwrap();
    state.cancel();
    state.poll();
    assert_eq!(state.status, Status::Failed);
    assert!(state.output.contains(state.language.text(Key::QueueActive)));
    assert!(state.queue_summary().unwrap().contains("Failed: 1"));
    assert_eq!(state.queued().len(), 1);
}

#[test]
fn late_cancel_discards_only_unpublished_comparison_results() {
    let (dir, mut state) = super::images::compared_images();
    let original = state.output.clone();
    let view = state.details;
    let finish_then_cancel = |state: &mut State| {
        state
            .job
            .as_mut()
            .unwrap()
            .handle
            .take()
            .unwrap()
            .join()
            .unwrap();
        state.cancel();
        state.poll();
    };
    state.filter_comparison(Some(1), None);
    finish_then_cancel(&mut state);
    assert_eq!(state.status, Status::Cancelled);
    assert_eq!(state.details, view);
    assert!(state.output.ends_with(&original));
    assert!(state.has_comparison());

    let output = dir.path().join("saved.json");
    state.filter_comparison(None, Some((output.to_str().unwrap().into(), true)));
    finish_then_cancel(&mut state);
    assert_eq!(state.status, Status::Done);
    assert!(output.is_file());
    assert!(state.output.contains("saved.json"));
}
