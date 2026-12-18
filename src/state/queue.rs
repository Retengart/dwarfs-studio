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
                keep.memory = o.memory;
                keep.codec = o.codec;
                if o.recompress {
                    keep.remove_header = o.remove_header;
                } else {
                    keep.input_list = o.input_list;
                    keep.header = o.header;
                    keep.bits = o.bits;
                    keep.owner = o.owner;
                    keep.group = o.group;
                    keep.timestamp = o.timestamp;
                    keep.filters = o.filters;
                    keep.categories = o.categories;
                    keep.order = o.order;
                    keep.file_hash = o.file_hash;
                    keep.resolution = o.resolution;
                    keep.keep_times = o.keep_times;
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

#[derive(Clone)]
struct QueueFile {
    path: std::path::PathBuf,
    snapshot: Option<Vec<u8>>,
}

#[derive(Clone)]
pub(super) struct Queue {
    jobs: VecDeque<Pending>,
    file: Result<Option<QueueFile>, String>,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            jobs: VecDeque::new(),
            file: Ok(None),
        }
    }
}

impl Queue {
    fn save(&mut self, language: Language) -> Result<(), String> {
        self.save_until(language, &AtomicBool::new(false))
    }
    fn save_until(&mut self, language: Language, stop: &AtomicBool) -> Result<(), String> {
        if let Some(file) = self.file.as_mut().map_err(|e| e.clone())? {
            let _lock = crate::library::lock_file(&file.path).map_err(|e| e.to_string())?;
            if crate::library::read_bytes(&file.path).map_err(|e| e.to_string())? != file.snapshot {
                return Err(language.text(Key::QueueChanged).into());
            }
            file.snapshot = Some(
                crate::library::write_if(&file.path, &self.jobs, || {
                    // Commit boundary: order this decision with cancel() after all
                    // blocking preparation, immediately before atomic replacement.
                    if stop.load(std::sync::atomic::Ordering::SeqCst) {
                        return Err(std::io::Error::other(language.text(Key::Cancelled)));
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())?,
            );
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
        let mut jobs = self.decode_queue(snapshot.as_deref())?;
        if let Some(bytes) = snapshot.as_ref()
            && serde_json::to_vec(&jobs).map_err(|e| e.to_string())? != *bytes
        {
            // Re-read under the lock: another instance may have migrated,
            // added or claimed work since our first read.
            let _lock = crate::library::lock_file(&path).map_err(|e| e.to_string())?;
            let current = crate::library::read_bytes(&path).map_err(|e| e.to_string())?;
            if current != snapshot {
                jobs = self.decode_queue(current.as_deref())?;
                snapshot = current;
            }
            if let Some(bytes) = snapshot.as_ref()
                && serde_json::to_vec(&jobs).map_err(|e| e.to_string())? != *bytes
            {
                snapshot = Some(crate::library::write(&path, &jobs).map_err(|e| e.to_string())?);
            }
        }
        self.queue = Queue {
            jobs,
            file: Ok(Some(QueueFile { path, snapshot })),
        };
        Ok(())
    }

    fn decode_queue(&self, snapshot: Option<&[u8]>) -> Result<VecDeque<Pending>, String> {
        let mut jobs: VecDeque<Pending> = match snapshot {
            Some(data) => serde_json::from_slice(data).map_err(|e| e.to_string())?,
            None => Default::default(),
        };
        for job in &mut jobs {
            job.validate(self.language)?;
            #[cfg(feature = "bundled")]
            job.tools.share_directory(&self.tools);
        }
        Ok(jobs)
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
            tools: self.for_operation(&operation),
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
        if self.busy() {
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
        let (send, receive) = mpsc::sync_channel(1);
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
            queue.save_until(language, stop)?;
            send.send(queue)
                .map_err(|_| language.text(Key::Disconnected).to_owned())?;
            if let Some(job) = claim {
                job.operation.run(&job.tools, stop, update)
            } else {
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
}
