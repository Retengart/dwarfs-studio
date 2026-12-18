//! Worker startup, cancellation, progress and completion.
use super::*;
use crate::operations::Update;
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

    pub(super) fn launch(&mut self, operation: Operation) {
        let tools = match self.for_operation(&operation) {
            Ok(t) => t,
            Err(e) => return self.fail(e),
        };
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
            for queue in rx.try_iter() {
                self.queue = queue;
            }
        }
        if !job.editing_queue
            && let Some(pack) = &mut self.packing
        {
            pack.elapsed = pack.started.elapsed();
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
        if let Some(level) = &job.auto_level
            && result.is_ok()
        {
            if stopped {
                result = Err(self.language.text(Key::Cancelled).into());
            } else if let Ok(level) = level.try_recv() {
                self.fields[Field::Level as usize] = level.to_string();
            } else {
                result = Err(self.language.text(Key::Disconnected).into());
            }
        }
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
        if let Some(rx) = self.tree.take()
            && result.is_ok()
            && let Ok(browser) = rx.try_recv()
        {
            self.browser = browser;
        }
        self.percent = None;

        match result {
            Ok(report) => {
                if let Some(image) = report.image
                    && let Ok(path) = image.into_os_string().into_string()
                {
                    self.used_image = Some(path.clone());
                    self.open_image(path);
                }
                if !self.draining {
                    self.details = report.details;
                }
                self.output = report.output;
                self.status = if report.partial {
                    Status::Partial
                } else {
                    Status::Done
                };
            }
            Err(error) if stopped => {
                self.status = Status::Cancelled;
                self.output = error;
            }
            Err(error) => self.fail(error),
        }
        let success = matches!(self.status, Status::Done | Status::Partial);
        if !success {
            self.packing = None;
        }
        if let Some(run) = report {
            self.packing = Some(*run);
        }
        let used = self.used_image.take().filter(|_| success);
        if self.draining {
            if !self.queue_log.is_empty() {
                self.queue_log.push_str("\n\n");
            }
            if let Some(path) = &used {
                self.queue_log.push_str(path);
                self.queue_log.push('\n');
            }
            self.queue_log.push_str(&self.output);
            let start = self
                .queue_log
                .ceil_char_boundary(self.queue_log.len().saturating_sub(24 * 1024));
            self.queue_log.drain(..start);
            if !stopped && success && self.queued().next().is_some() {
                self.next();
            } else {
                self.draining = false;
                self.output = std::mem::take(&mut self.queue_log);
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
                    pack_report: None,
                    auto_level: None,
                    editing_queue: editing,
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
    pub(super) pack_report: Option<Box<PackRun>>,
    pub(super) auto_level: Option<Receiver<u8>>,
    pub(super) editing_queue: bool,
    handle: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    pub(super) cancellable: bool,
    latest: Arc<Mutex<Option<Update>>>,
    finished: Receiver<Result<Report, String>>,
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
            eprintln!("DwarFS worker did not stop within the shutdown grace period");
            return;
        }
        if let Some(handle) = self.handle.take()
            && handle.is_finished()
            && handle.join().is_err()
        {
            eprintln!("DwarFS worker panicked");
        }
    }
}
