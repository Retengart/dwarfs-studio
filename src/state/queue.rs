//! Persist only operation inputs. A worker commits a claim before dispatching it.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Pending {
    operation: Operation,
    #[serde(serialize_with = "serialize_options")]
    tools: operations::Tools,
    #[serde(skip)]
    title: String,
}
impl Pending {
    // Rebuild every title from the validated job, never from saved display text.
    fn validate(&mut self, language: Language) -> Result<(), String> {
        fn absolute(path: &mut std::path::PathBuf) -> Result<(), String> {
            if path.as_os_str().is_empty() {
                return Err(locale::message(Key::DestinationRequired).into());
            }
            if path.is_relative() {
                *path = std::env::current_dir()
                    .map_err(|e| e.to_string())?
                    .join(&*path);
            }
            Ok(())
        }
        let invalid = || language.text(Key::Queue).to_owned();
        self.title = match &mut self.operation {
            Operation::Pack {
                source,
                output,
                level,
            } if *level <= 9 => {
                absolute(source)?;
                absolute(output)?;
                output.display().to_string()
            }
            Operation::Extract { image, output, .. } => {
                absolute(image)?;
                absolute(output)?;
                format!("{} → {}", image.display(), output.display())
            }
            Operation::Inspect { image, .. } => {
                absolute(image)?;
                image.display().to_string()
            }
            _ => return Err(invalid()),
        };
        self.minimize();
        self.title.push_str(" — ");
        self.title.push_str(&self.operation.preview(&self.tools)?);
        Ok(())
    }
}

impl Pending {
    fn minimize(&mut self) {
        let o = std::mem::take(&mut self.tools.options);
        let writes_blocks = o.writes_blocks();
        let writes_metadata = o.writes_metadata();
        let custom_metadata = o.custom_metadata();
        let mut keep = Options {
            workers: o.workers,
            ..Options::default()
        };
        if !matches!(self.operation, Operation::Extract { .. }) {
            self.tools.patterns.clear();
        }
        match &mut self.operation {
            Operation::Pack { .. } => {
                keep.recompress = o.recompress;
                keep.privacy = o.privacy;
                keep.verify_pack = o.verify_pack;
                if writes_blocks {
                    keep.codec = o.codec;
                }
                if writes_metadata {
                    keep.metadata_codec = o.metadata_codec;
                    keep.schema_codec = o.schema_codec;
                }
                if custom_metadata {
                    keep.owner = o.owner;
                    keep.group = o.group;
                    keep.timestamp = o.timestamp;
                    keep.resolution = o.resolution;
                    keep.keep_times = o.keep_times;
                    keep.normalize_permissions = o.normalize_permissions;
                    keep.pack_metadata = o.pack_metadata;
                }
                if !o.recompress || o.change_block_size {
                    keep.bits = o.bits;
                }
                keep.memory = o.memory;
                keep.niceness = o.niceness;
                if o.recompress {
                    keep.remove_header = o.remove_header;
                    keep.recompress_mode = o.recompress_mode;
                    keep.recompress_categories = o.recompress_categories;
                    keep.rebuild_metadata = o.rebuild_metadata;
                    keep.change_block_size = o.change_block_size;
                } else {
                    keep.scanner_workers = o.scanner_workers;
                    keep.segmenter_workers = o.segmenter_workers;
                    keep.remove_empty = o.remove_empty;
                    keep.window_size = o.window_size;
                    keep.window_step = o.window_step;
                    keep.lookback = o.lookback;
                    keep.hotness_list = o.hotness_list;
                    keep.no_sparse = o.no_sparse;
                    keep.input_list = o.input_list;
                    keep.header = o.header;
                    keep.filters = o.filters;
                    keep.categories = o.categories;
                    keep.order = o.order;
                    keep.file_hash = o.file_hash;
                }
            }
            Operation::Inspect { mode, .. } => {
                keep.cache = o.cache;
                keep.offset = o.offset;
                if *mode == Inspect::Sha256 {
                    keep.checksum = o.checksum;
                }
            }
            Operation::Extract { pattern, .. } => {
                if !self.tools.patterns.is_empty() {
                    pattern.clear();
                }
                keep.cache = o.cache;
                keep.offset = o.offset;
                if o.archive.is_empty() {
                    keep.disk_writers = o.disk_writers;
                } else {
                    keep.archive = o.archive;
                    keep.archive_filter = o.archive_filter;
                    keep.archive_level = o.archive_level;
                }
            }
            _ => unreachable!("only validated queue operations"),
        }
        self.tools.options = keep;
    }
}

// Preserve the existing queue schema. The deserializer supplies omitted defaults.
fn serialize_options<S: serde::Serializer>(
    tools: &operations::Tools,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::{Serialize, ser::Error};
    let mut options = serde_json::to_value(&tools.options).map_err(S::Error::custom)?;
    let defaults = serde_json::to_value(Options::default()).map_err(S::Error::custom)?;
    if let Some(fields) = options.as_object_mut() {
        fields.retain(|name, value| defaults.get(name) != Some(value));
    }
    #[derive(Serialize)]
    struct Snapshot<'a> {
        options: serde_json::Value,
        patterns: &'a [String],
    }
    Snapshot {
        options,
        patterns: &tools.patterns,
    }
    .serialize(serializer)
}

// A legacy reader must reject an active claim instead of replaying it.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Stored<J, P> {
    Idle(J),
    Active { running: P, jobs: J },
}
struct Reservation(std::fs::File);
impl Drop for Reservation {
    fn drop(&mut self) {
        // A forked helper may still hold a duplicate descriptor until exec.
        let _ = self.0.unlock();
    }
}
fn run_lock(path: &std::path::Path, language: Language) -> Result<Reservation, String> {
    crate::library::sibling_lock(&path.with_file_name("queue-run.lock"))
        .map(Reservation)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                language.text(Key::QueueActive).to_owned()
            } else {
                error.to_string()
            }
        })
}
#[derive(Clone)]
struct QueueFile {
    path: std::path::PathBuf,
    snapshot: Option<Vec<u8>>,
}

#[derive(Clone)]
pub(super) struct Queue {
    running: Option<Box<Pending>>,
    jobs: VecDeque<Pending>,
    file: Result<Option<QueueFile>, String>,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            jobs: VecDeque::new(),
            running: None,
            file: Ok(None),
        }
    }
}

impl Queue {
    fn stored(&self) -> Stored<&VecDeque<Pending>, &Pending> {
        match self.running.as_deref() {
            None => Stored::Idle(&self.jobs),
            Some(running) => Stored::Active {
                running,
                jobs: &self.jobs,
            },
        }
    }
    // Held across dispatch and completion. Do not lock the settings directory
    // for the lifetime of a potentially long-running operation.
    fn reserve(&self, language: Language) -> Result<Option<Reservation>, String> {
        let Some(file) = self.file.as_ref().map_err(Clone::clone)? else {
            return Ok(None);
        };
        if let Some(dir) = file.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        run_lock(&file.path, language).map(Some)
    }
    fn save(&mut self, language: Language) -> Result<(), String> {
        let _reservation = self.reserve(language)?;
        self.save_until(language, &AtomicBool::new(false))
    }
    fn save_until(&mut self, language: Language, stop: &AtomicBool) -> Result<(), String> {
        if let Some(file) = self.file.as_ref().map_err(|e| e.clone())? {
            let _lock = crate::library::lock_file(&file.path).map_err(|e| e.to_string())?;
            if crate::library::read_bytes(&file.path).map_err(|e| e.to_string())? != file.snapshot {
                return Err(language.text(Key::QueueChanged).into());
            }
            let snapshot = crate::library::write_if(&file.path, &self.stored(), || {
                // Commit boundary: order this decision with cancel() after all
                // blocking preparation, immediately before atomic replacement.
                if stop.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err(std::io::Error::other(language.text(Key::Cancelled)));
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
            if let Ok(Some(file)) = &mut self.file {
                file.snapshot = Some(snapshot);
            }
        }
        Ok(())
    }
}

impl State {
    pub fn restore_queue(&mut self) {
        if self.busy() {
            return;
        }
        let path = crate::library::location().map(|p| p.with_file_name("queue.json"));
        if let Err(error) = path
            .map_err(|e| e.to_string())
            .and_then(|path| self.load_queue(path))
        {
            let message = format!("{}: {error}", self.language.text(Key::Queue));
            self.queue.file = Err(message.clone());
            self.fail(message);
        }
    }

    pub(super) fn load_queue(&mut self, path: std::path::PathBuf) -> Result<(), String> {
        let snapshot = crate::library::read_bytes(&path).map_err(|e| e.to_string())?;
        self.install_queue(path, snapshot)
    }

    fn install_queue(
        &mut self,
        path: std::path::PathBuf,
        mut snapshot: Option<Vec<u8>>,
    ) -> Result<(), String> {
        let mut queue = self.decode_queue(snapshot.as_deref())?;
        if let Some(bytes) = snapshot.as_ref()
            && serde_json::to_vec(&queue.stored()).map_err(|e| e.to_string())? != *bytes
        {
            // Re-read under the lock: another instance may have migrated,
            // added or claimed work since our first read.
            let _lock = crate::library::lock_file(&path).map_err(|e| e.to_string())?;
            let current = crate::library::read_bytes(&path).map_err(|e| e.to_string())?;
            if current != snapshot {
                queue = self.decode_queue(current.as_deref())?;
                snapshot = current;
            }
            if let Some(bytes) = snapshot.as_ref()
                && serde_json::to_vec(&queue.stored()).map_err(|e| e.to_string())? != *bytes
            {
                let _reservation = run_lock(&path, self.language)?;
                snapshot =
                    Some(crate::library::write(&path, &queue.stored()).map_err(|e| e.to_string())?);
            }
        }
        queue.file = Ok(Some(QueueFile { path, snapshot }));
        self.queue = queue;
        Ok(())
    }

    fn decode_queue(&self, snapshot: Option<&[u8]>) -> Result<Queue, String> {
        let mut queue = Queue::default();
        if let Some(data) = snapshot {
            match serde_json::from_slice(data).map_err(|e| e.to_string())? {
                Stored::Idle(jobs) => queue.jobs = jobs,
                Stored::Active { running, jobs } => {
                    queue.jobs = jobs;
                    queue.running = Some(running);
                }
            }
        }
        for job in queue.jobs.iter_mut().chain(queue.running.as_deref_mut()) {
            job.validate(self.language)?;
            #[cfg(feature = "bundled")]
            job.tools.share_directory(&self.tools);
        }
        Ok(queue)
    }
    pub fn reload_queue(&mut self) {
        if self.busy() {
            return;
        }
        let path = match &self.queue.file {
            Ok(Some(file)) => Ok(file.path.clone()),
            _ => crate::library::location().map(|p| p.with_file_name("queue.json")),
        };
        let language = self.language;
        let tools = self.tools.clone();
        let (send, receive) = mpsc::sync_channel(1);
        self.start(Key::Queue, false, move |_, _| {
            let mut reader = State::new(None);
            reader.language = language;
            reader.tools = tools;
            reader.load_queue(path.map_err(|e| e.to_string())?)?;
            send.send(reader.queue)
                .map_err(|_| language.text(Key::Disconnected).to_owned())?;
            Ok(Report {
                image: None,
                details: None,
                partial: false,
                output: String::new(),
            })
        });
        if self.busy() {
            self.queue_commit = Some(receive);
        }
    }
    pub fn unfinished_job(&self) -> Option<&str> {
        self.queue.running.as_ref().map(|job| job.title.as_str())
    }
    pub fn resolve_unfinished(&mut self, requeue: bool) {
        if self.busy() {
            return;
        }
        let mut queue = self.queue.clone();
        if let Some(job) = queue.running.take() {
            if requeue {
                queue.jobs.push_front(*job);
            }
            self.commit_queue(queue, None);
        }
    }

    pub fn editing_queue(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.editing_queue)
    }

    pub fn take_queue_error(&mut self) -> Option<String> {
        self.queue_error.take()
    }

    pub fn queued(&self) -> impl ExactSizeIterator<Item = &str> {
        self.queue.jobs.iter().map(|p| p.title.as_str())
    }

    fn with_job(&self, action: Action) -> Result<Queue, String> {
        let operation = self.operation(action)?;
        let mut job = Pending {
            tools: self.for_operation(&operation)?,
            operation,
            title: String::new(),
        };
        job.validate(self.language)?;
        let mut queue = self.queue.clone();
        queue.jobs.push_back(job);
        Ok(queue)
    }

    pub fn enqueue(&mut self, action: Action) -> Result<(), String> {
        if self.busy() {
            return Err(self.language.text(Key::Queue).into());
        }
        let mut queue = self.with_job(action)?;
        queue.save(self.language)?;
        self.queue = queue;
        Ok(())
    }

    pub fn dequeue(&mut self, i: usize) -> bool {
        if self.busy() {
            return false;
        }
        let mut queue = self.queue.clone();
        if queue.jobs.remove(i).is_none() {
            return false;
        }
        if let Err(error) = queue.save(self.language) {
            self.fail(error);
            return false;
        }
        self.queue = queue;
        true
    }

    pub fn enqueue_async(&mut self, action: Action) {
        if self.busy() {
            return;
        }
        match self.with_job(action) {
            Ok(queue) => self.commit_queue(queue, None),
            Err(e) => self.queue_error = Some(e),
        }
    }

    pub fn dequeue_async(&mut self, i: usize) {
        if self.busy() {
            return;
        }
        let mut queue = self.queue.clone();
        if queue.jobs.remove(i).is_some() {
            self.commit_queue(queue, None);
        }
    }

    pub fn next(&mut self) {
        if self.busy() || self.queue.running.is_some() {
            return;
        }
        if !self.draining {
            self.queue_log.clear();
        }
        self.draining = false;
        let mut queue = self.queue.clone();
        if let Some(job) = queue.jobs.pop_front() {
            self.commit_queue(queue, Some(job));
        }
    }

    fn commit_queue(&mut self, mut queue: Queue, claim: Option<Pending>) {
        let language = self.language;
        let (send, receive) = mpsc::sync_channel(2);
        let (label, cancellable, packing) = match &claim {
            Some(job) => (
                job.operation.active_key(),
                job.operation.cancellable(),
                self.prepare_operation(&job.operation),
            ),
            None => (Key::Queue, false, None),
        };
        self.draining = claim.is_some();
        // Keep the original queue untouched on spawn failure, failed save or stale snapshot.
        self.start(label, cancellable, move |stop, update| {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(language.text(Key::Cancelled).into());
            }
            let _reservation = queue.reserve(language)?;
            let disconnected = |_| language.text(Key::Disconnected).to_owned();
            if let Some(job) = claim {
                queue.running = Some(Box::new(job));
                queue.save_until(language, stop)?;
                send.send(queue.clone()).map_err(disconnected)?;
                let job = queue.running.take().expect("just claimed");
                let result = job.operation.run(&job.tools, stop, update);
                // Even a cancelled operation has finished and must not be replayed.
                queue.save_until(language, &AtomicBool::new(false))?;
                send.send(queue).map_err(disconnected)?;
                result
            } else {
                queue.save_until(language, stop)?;
                send.send(queue).map_err(disconnected)?;
                Ok(Report {
                    image: None,
                    details: None,
                    partial: false,
                    output: String::new(),
                })
            }
        });
        if self.busy() {
            if self.draining {
                self.packing = packing;
            }
            self.queue_commit = Some(receive);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_reloads_a_concurrently_updated_queue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut first = State::new(Some("/image".into()));
        first.load_queue(path.clone()).unwrap();
        first.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
        let mut old = std::fs::read(&path).unwrap();
        old.push(b' ');
        first.enqueue(Action::Inspect(Inspect::Summary)).unwrap();
        let current = std::fs::read(&path).unwrap();
        let mut second = State::new(None);
        second.install_queue(path.clone(), Some(old)).unwrap();
        assert!(second.queued().eq(first.queued()));
        assert_eq!(std::fs::read(&path).unwrap(), current);
    }

    #[test]
    fn cancellation_before_commit_keeps_the_waiting_job_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut state = State::new(Some("/image".into()));
        state.load_queue(path.clone()).unwrap();
        state.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
        let current = std::fs::read(&path).unwrap();
        let mut claim = state.queue.clone();
        claim.jobs.pop_front();
        let stop = AtomicBool::new(true);
        assert!(claim.save_until(state.language, &stop).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), current);
        stop.store(false, std::sync::atomic::Ordering::SeqCst);
        claim.save_until(state.language, &stop).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"[]");
    }
    #[test]
    fn interrupted_claim_requires_explicit_recovery_and_never_steals_a_live_job() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut first = State::new(Some("/sample.dwarfs".into()));
        first.load_queue(path.clone()).unwrap();
        first.enqueue(Action::Inspect(Inspect::Summary)).unwrap();
        first.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
        let mut second = State::new(None);
        second.load_queue(path.clone()).unwrap();
        second.output = "prior report".into();

        // Simulate exit after recording the claim, before recording the result.
        let mut queue = first.queue.clone();
        let lease = queue.reserve(first.language).unwrap();
        queue.running = queue.jobs.pop_front().map(Box::new);
        queue
            .save_until(first.language, &AtomicBool::new(false))
            .unwrap();
        second.reload_queue();
        super::super::tests::wait(&mut second);
        assert_eq!(second.output, "prior report");
        assert_eq!(second.unfinished_job(), first.queued().next());
        assert!(second.queued().eq(first.queued().skip(1)));
        second.next();
        assert!(!second.busy());
        second.resolve_unfinished(true);
        super::super::tests::wait(&mut second);
        assert_eq!(
            second.take_queue_error().unwrap(),
            second.language.text(Key::QueueActive)
        );
        assert!(second.unfinished_job().is_some());
        drop(lease);
        second.resolve_unfinished(true);
        super::super::tests::wait(&mut second);
        assert!(second.take_queue_error().is_none());
        assert!(second.unfinished_job().is_none());
        assert!(second.queued().eq(first.queued()));
        assert_eq!(second.output, "prior report");
        first.load_queue(path).unwrap();
        assert!(first.queued().eq(second.queued()));
        assert!(first.unfinished_job().is_none());
    }
}
