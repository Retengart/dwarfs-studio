//! Persist only operation inputs. A worker commits a claim before dispatching it.
use super::*;
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Pending {
    operation: Operation,
    #[serde(serialize_with = "serialize_options")]
    tools: operations::Tools,
    #[serde(skip)]
    title: String,
}
impl Pending {
    fn target(&self) -> Option<PathBuf> {
        let output = match &self.operation {
            Operation::Pack { output, .. } | Operation::Extract { output, .. } => output,
            _ => return None,
        };
        // The output does not exist yet, but two paths may share the same parent.
        Some(
            output
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .zip(output.file_name())
                .map_or_else(|| output.clone(), |(dir, name)| dir.join(name)),
        )
    }

    // Rebuild every title from the validated job, never from saved display text.
    fn validate(&mut self, language: Language) -> Result<(), String> {
        let absolute = |path: &mut PathBuf| -> Result<(), String> {
            if path.as_os_str().is_empty() {
                return Err(language.text(Key::DestinationRequired).into());
            }
            if path.is_relative() {
                *path = std::env::current_dir()
                    .map_err(|e| e.to_string())?
                    .join(&*path);
            }
            Ok(())
        };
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
        let preview = locale::with_language(language, || self.operation.preview(&self.tools))?;
        self.title.push_str(&preview);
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
        if self.tools.patterns.is_empty() {
            self.tools.selected_image = None;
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
                keep.verify_before_extract = o.verify_before_extract;
                if o.archive.is_empty() {
                    keep.directories_only = o.directories_only;
                    if !o.directories_only {
                        keep.disk_writers = o.disk_writers;
                        keep.verify_extract = o.verify_extract;
                        keep.private_extract = o.private_extract;
                        keep.reset_times = o.reset_times;
                    }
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

// Store only operation-specific options. The deserializer supplies omitted defaults.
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
        #[serde(skip_serializing_if = "Option::is_none")]
        selected_image: Option<operations::ImageStamp>,
    }
    Snapshot {
        options,
        patterns: &tools.patterns,
        selected_image: tools.selected_image,
    }
    .serialize(serializer)
}

// Old array-only readers silently ignore options they don't recognize. Use an
// envelope for *every* queue so they cannot run a pack without verification.
const VERSION: u8 = 1;
// 1.0 readers must never extract file contents for a directories-only job.
const RESTORE_VERSION: u8 = 2;
// Older versions ignore unknown options and would silently skip this check.
const INTEGRITY_VERSION: u8 = 3;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<J, C> {
    version: u8,
    jobs: J,
    active: C,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    id: String,
    job: Pending,
}
impl Claim {
    fn new(job: Pending) -> Result<Box<Self>, String> {
        use std::io::Read;
        let mut bytes = [0; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut source| source.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        Ok(Box::new(Self {
            id: format!("{:032x}", u128::from_le_bytes(bytes)),
            job,
        }))
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum OnDisk {
    Versioned(Stored<VecDeque<Pending>, Option<Box<Claim>>>),
    Legacy(VecDeque<Pending>),
    Interrupted {
        running: Box<Pending>,
        jobs: VecDeque<Pending>,
    },
}
struct Reservation(std::fs::File);
impl Drop for Reservation {
    fn drop(&mut self) {
        // A forked helper may still hold a duplicate descriptor until exec.
        crate::library::unlock(&self.0);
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
    needs_reduction: bool,
}

#[derive(Clone)]
pub(super) struct Queue {
    running: Option<Box<Claim>>,
    jobs: VecDeque<Pending>,
    file: Result<Option<QueueFile>, String>,
}

pub(super) enum Commit {
    Updated(Queue),
    Requeued(Queue),
    Failed(String),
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
    fn targets(&self) -> impl Iterator<Item = PathBuf> {
        self.jobs
            .iter()
            .chain(self.running.iter().map(|c| &c.job))
            .filter_map(Pending::target)
    }

    fn append(mut self, job: Pending, language: Language) -> Result<Self, String> {
        if let Some(output) = job.target()
            && self.targets().any(|target| target == output)
        {
            return Err(format!(
                "{}: {}",
                language.text(Key::BatchConflict),
                output.display()
            ));
        }
        self.jobs.push_back(job);
        self.save(language)?;
        Ok(self)
    }

    fn stored(&self) -> Stored<&VecDeque<Pending>, Option<&Claim>> {
        // Keep compatible queues byte-for-byte unchanged across an upgrade.
        let mut version = VERSION;
        for job in self.jobs.iter().chain(self.running.iter().map(|c| &c.job)) {
            let o = &job.tools.options;
            if o.verify_before_extract {
                version = INTEGRITY_VERSION;
                break;
            }
            if o.directories_only
                || o.verify_extract
                || o.private_extract
                || o.reset_times
                || job.tools.patterns.iter().any(|p| p.ends_with("/**"))
            {
                version = RESTORE_VERSION;
            }
        }
        Stored {
            version,
            jobs: &self.jobs,
            active: self.running.as_deref(),
        }
    }
    // A claim adds a fixed-width identifier. Check the largest active snapshot
    // for both individual and batch edits, before replacing the waiting queue.
    fn fits_claim(&self) -> Result<bool, String> {
        if self.running.is_none()
            && let Some(first) = self.jobs.front()
        {
            let active = Stored {
                version: VERSION,
                jobs: self.jobs.iter().skip(1).collect::<Vec<_>>(),
                active: Some(Claim {
                    id: "0".repeat(32),
                    job: first.clone(),
                }),
            };
            return Ok(serde_json::to_vec(&active)
                .map_err(|e| e.to_string())?
                .len()
                <= crate::library::LIMIT);
        }
        Ok(true)
    }

    fn execute(
        mut self,
        claim: Option<Pending>,
        language: Language,
        stop: &AtomicBool,
        update: &mut dyn FnMut(operations::Update),
        send: mpsc::SyncSender<Commit>,
    ) -> Result<Report, String> {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(language.text(Key::Cancelled).into());
        }
        let _reservation = self.reserve(language)?;
        let disconnected = |_| language.text(Key::Disconnected).to_owned();
        if let Some(job) = claim {
            self.running = Some(Claim::new(job)?);
            self.save_until(language, stop)?;
            send.send(Commit::Updated(self.clone()))
                .map_err(disconnected)?;
            let job = self.running.take().expect("just claimed").job;
            let mut result = job.operation.clone().run(&job.tools, stop, update);
            let blocked = match &mut result {
                Ok(report)
                    if matches!(
                        report.publication,
                        Some(operations::Publication::RecoveryRequired(_))
                    ) =>
                {
                    report.output = format!(
                        "{}\n{}",
                        language.text(Key::RecoveryQueue),
                        language.text(Key::RecoveryManual)
                    );
                    true
                }
                Err(error) => {
                    matches!(job.operation, Operation::Extract { .. })
                        && job.tools.options.verify_before_extract
                        && operations::image_damaged(error)
                }
                _ => false,
            };
            if blocked {
                // Neither a recorded failure nor a fresh one authorizes recovery.
                self.jobs.push_front(job);
            }
            // Even a cancelled operation has finished and must not be replayed.
            let acknowledged = match self.save_until(language, &AtomicBool::new(false)) {
                Ok(()) if blocked => Commit::Requeued(self),
                Ok(()) => Commit::Updated(self),
                Err(error) => Commit::Failed(error),
            };
            send.send(acknowledged).map_err(disconnected)?;
            result
        } else {
            self.save_until(language, stop)?;
            send.send(Commit::Updated(self)).map_err(disconnected)?;
            Ok(Report {
                publication: None,
                details: None,
                partial: false,
                output: String::new(),
            })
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
        if !self.fits_claim()? {
            return Err(language.text(Key::QueueLimit).into());
        }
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
                file.needs_reduction = false;
            }
        }
        Ok(())
    }
}

pub(super) struct QueueRun {
    pub(super) acknowledgement_error: Option<String>,
    pub(super) requeued: bool,
    started: std::time::Instant,
    pub(super) elapsed: u64,
    total: usize,
    done: usize,
    no_matches: usize,
    partial: usize,
    failed: usize,
    cancelled: usize,
    waiting: usize,
    current: String,
    outcomes: String,
}

impl QueueRun {
    fn new(total: usize) -> Self {
        Self {
            acknowledgement_error: None,
            requeued: false,
            started: std::time::Instant::now(),
            elapsed: 0,
            total,
            done: 0,
            no_matches: 0,
            partial: 0,
            failed: 0,
            cancelled: 0,
            waiting: total,
            current: String::new(),
            outcomes: String::new(),
        }
    }
    pub(super) fn tick(&mut self) {
        self.elapsed = self.started.elapsed().as_secs();
    }
    fn counts(&self) -> [(Key, usize); 6] {
        [
            (Key::StatusDone, self.done),
            (Key::NoMatches, self.no_matches),
            (Key::StatusPartial, self.partial),
            (Key::StatusFailed, self.failed),
            (Key::StatusCancelled, self.cancelled),
            (Key::QueueWaiting, self.waiting),
        ]
    }

    fn current_number(&self) -> usize {
        self.done + self.no_matches + self.partial + 1
    }
    fn clock(&self) -> String {
        format!(
            "{:02}:{:02}:{:02}",
            self.elapsed / 3600,
            self.elapsed / 60 % 60,
            self.elapsed % 60
        )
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
        self.tools.checks.path = Some(path.with_file_name("integrity.json"));
        let snapshot = crate::library::read_bytes(&path).map_err(|e| e.to_string())?;
        self.install_queue(path, snapshot)
    }

    fn install_queue(
        &mut self,
        path: std::path::PathBuf,
        mut snapshot: Option<Vec<u8>>,
    ) -> Result<(), String> {
        let mut queue = self.decode_queue(snapshot.as_deref())?;
        let mut needs_reduction = !queue.fits_claim()?;
        if let Some(bytes) = snapshot.as_ref()
            && serde_json::to_vec(&queue.stored()).map_err(|e| e.to_string())? != *bytes
        {
            // Re-read under the lock: another instance may have migrated,
            // added or claimed work since our first read.
            let _lock = crate::library::lock_file(&path).map_err(|e| e.to_string())?;
            let current = crate::library::read_bytes(&path).map_err(|e| e.to_string())?;
            if current != snapshot {
                queue = self.decode_queue(current.as_deref())?;
                needs_reduction = !queue.fits_claim()?;
                snapshot = current;
            }
            // Keep the original snapshot for conflict-checked edits if migrating
            // would leave too little room to persist the first running job.
            if !needs_reduction
                && let Some(bytes) = snapshot.as_ref()
                && serde_json::to_vec(&queue.stored()).map_err(|e| e.to_string())? != *bytes
            {
                let _reservation = run_lock(&path, self.language)?;
                snapshot =
                    Some(crate::library::write(&path, &queue.stored()).map_err(|e| e.to_string())?);
            }
        }
        queue.file = Ok(Some(QueueFile {
            path,
            snapshot,
            needs_reduction,
        }));
        self.queue = queue;
        Ok(())
    }

    fn decode_queue(&self, snapshot: Option<&[u8]>) -> Result<Queue, String> {
        let mut queue = Queue::default();
        if let Some(data) = snapshot {
            match serde_json::from_slice(data).map_err(|e| e.to_string())? {
                OnDisk::Versioned(stored) => {
                    if !matches!(
                        stored.version,
                        VERSION | RESTORE_VERSION | INTEGRITY_VERSION
                    ) {
                        return Err(self.language.text(Key::QueueVersion).into());
                    }
                    if let Some(claim) = &stored.active
                        && (claim.id.len() != 32
                            || !claim.id.bytes().all(|b| b.is_ascii_hexdigit()))
                    {
                        return Err(self.language.text(Key::QueueChanged).into());
                    }
                    queue.jobs = stored.jobs;
                    queue.running = stored.active;
                }
                OnDisk::Legacy(jobs) => queue.jobs = jobs,
                OnDisk::Interrupted { running, jobs } => {
                    queue.jobs = jobs;
                    queue.running = Some(Claim::new(*running)?);
                }
            }
        }
        for job in queue
            .jobs
            .iter_mut()
            .chain(queue.running.as_mut().map(|c| &mut c.job))
        {
            job.validate(self.language)?;
            job.tools.checks = self.tools.checks.clone();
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
        self.read_queue_async(move || {
            let mut reader = State::new(None);
            reader.language = language;
            reader.tools = tools;
            reader.load_queue(path.map_err(|e| e.to_string())?)?;
            Ok(reader.queue)
        });
    }
    // A folder batch targets one chosen directory. Without a destination the picker
    // supplied image files for verification. Validate the entire batch before saving.
    pub fn enqueue_batch(&mut self, sources: Vec<PathBuf>, destination: Option<PathBuf>) {
        if self.busy() || sources.is_empty() {
            return;
        }
        let mut queue = self.queue.clone();
        let mut tools = self.configured();
        if destination.is_none() {
            // The offset belongs to the active tab, not to freshly selected images.
            tools.options.offset.clear();
        }
        let language = self.language;
        let level = self
            .field(Field::Level)
            .parse::<u8>()
            .ok()
            .filter(|v| *v <= 9);
        self.read_queue_async(move || {
            let mut targets = HashSet::new();
            if let Some(dir) = &destination {
                if tools.options.recompress {
                    return Err(language.text(Key::BatchCreationOnly).into());
                }
                if !dir.is_absolute() || dir.to_str().is_none() {
                    return Err(language.text(Key::PickerError).into());
                }
                targets.extend(queue.targets());
            }
            // Charge each snapshot as we build it: an oversized filter or input
            // list must not be copied thousands of times before the final save.
            let mut bytes = serde_json::to_vec(&queue.stored())
                .map_err(|e| e.to_string())?
                .len();
            let mut images = HashSet::new();
            for source in sources {
                if !source.is_absolute() || source.to_str().is_none() {
                    return Err(language.text(Key::PickerError).into());
                }
                let operation = if let Some(dir) = &destination {
                    let output = operations::batch_output(&source, dir)?;
                    if !targets.insert(output.clone()) {
                        return Err(format!(
                            "{}: {}",
                            language.text(Key::BatchConflict),
                            output.display()
                        ));
                    }
                    let level = level.ok_or_else(|| language.text(Key::InvalidLevel).to_owned())?;
                    Operation::Pack {
                        source,
                        output,
                        level,
                    }
                } else {
                    let image = operations::batch_image(&source)?;
                    if !images.insert(image.clone()) {
                        continue;
                    }
                    Operation::Inspect {
                        image,
                        mode: Inspect::Verify,
                    }
                };
                let mut job = Pending {
                    operation,
                    tools: tools.clone(),
                    title: String::new(),
                };
                job.validate(language)?;
                bytes += serde_json::to_vec(&job).map_err(|e| e.to_string())?.len()
                    + usize::from(!queue.jobs.is_empty());
                if bytes > crate::library::LIMIT {
                    return Err(language.text(Key::QueueLimit).into());
                }
                queue.jobs.push_back(job);
            }
            queue.save(language)?;
            Ok(queue)
        });
    }
    fn read_queue_async(&mut self, read: impl FnOnce() -> Result<Queue, String> + Send + 'static) {
        let language = self.language;
        let (send, receive) = mpsc::sync_channel(1);
        self.start(Key::Queue, false, move |_, _| {
            send.send(Commit::Updated(read()?))
                .map_err(|_| language.text(Key::Disconnected).to_owned())?;
            Ok(Report {
                publication: None,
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
        self.queue
            .running
            .as_ref()
            .map(|claim| claim.job.title.as_str())
    }
    pub fn resolve_unfinished(&mut self, requeue: bool) {
        if self.busy() {
            return;
        }
        let mut queue = self.queue.clone();
        if let Some(claim) = queue.running.take() {
            if requeue {
                queue.jobs.push_front(claim.job);
            }
            self.commit_queue(queue, None);
        }
    }

    pub fn editing_queue(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.label == Key::Queue)
    }

    pub fn take_queue_error(&mut self) -> Option<String> {
        self.queue_error.take()
    }

    pub fn queue_needs_reduction(&self) -> bool {
        matches!(&self.queue.file, Ok(Some(file)) if file.needs_reduction)
    }

    pub fn queued(&self) -> impl ExactSizeIterator<Item = &str> {
        self.queue.jobs.iter().map(|p| p.title.as_str())
    }

    fn pending_job(&self, action: Action) -> Result<Pending, String> {
        let operation = self.operation(action)?;
        let mut job = Pending {
            tools: self.for_operation(&operation)?,
            operation,
            title: String::new(),
        };
        job.validate(self.language)?;
        Ok(job)
    }

    #[cfg(test)]
    fn with_job(&self, action: Action) -> Result<Queue, String> {
        let job = self.pending_job(action)?;
        let mut queue = self.queue.clone();
        queue.jobs.push_back(job);
        Ok(queue)
    }

    pub fn enqueue(&mut self, action: Action) -> Result<(), String> {
        if self.busy() {
            return Err(self.language.text(Key::Queue).into());
        }
        let job = self.pending_job(action)?;
        self.queue = self.queue.clone().append(job, self.language)?;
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
        match self.pending_job(action) {
            Ok(job) => {
                let queue = self.queue.clone();
                let language = self.language;
                self.read_queue_async(move || queue.append(job, language));
            }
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

    pub fn queue_seconds(&self) -> Option<u64> {
        self.queue_run
            .as_ref()
            .filter(|_| self.draining)
            .map(|run| run.elapsed)
    }
    pub fn queue_progress(&self) -> Option<String> {
        let run = self.queue_run.as_ref().filter(|_| self.draining)?;
        Some(format!(
            "{} {}/{}  {}",
            self.language.text(Key::Queue),
            run.current_number(),
            run.total,
            run.clock()
        ))
    }
    // Only localized labels, totals and elapsed time may be sent to a desktop notifier.
    pub fn queue_summary(&self) -> Option<String> {
        let run = self.queue_run.as_ref().filter(|_| !self.draining)?;
        let l = self.language;
        let mut lines = vec![format!(
            "{} ({})  {}",
            l.text(Key::Queue),
            run.total,
            run.clock()
        )];
        for (key, n) in run.counts() {
            if n > 0 || key == Key::StatusDone {
                lines.push(format!("{}: {n}", l.text(key)));
            }
        }
        if run.acknowledgement_error.is_some() {
            lines.push(l.text(Key::QueueAckFailed).into());
        }
        Some(lines.join("\n"))
    }
    pub(super) fn queue_outcome(&mut self, publication: Option<operations::Publication>) {
        let Some(run) = &mut self.queue_run else {
            return;
        };
        run.tick();
        run.waiting = self.queue.jobs.len();
        let number = run.current_number();
        let key = match self.status {
            // A late Cancel can replace the report after the worker put the job back.
            _ if run.requeued => Key::QueueWaiting,
            Status::Done => {
                run.done += 1;
                Key::StatusDone
            }
            Status::NoMatches => {
                run.no_matches += 1;
                Key::NoMatches
            }
            Status::Partial => {
                run.partial += 1;
                Key::StatusPartial
            }
            Status::Cancelled => {
                run.cancelled += 1;
                Key::StatusCancelled
            }
            _ => {
                run.failed += 1;
                Key::StatusFailed
            }
        };
        operations::row(
            &mut run.outcomes,
            &format!("#{number}  {}", self.language.text(key)),
            &run.current.escape_debug().to_string(),
        );
        // Keep the explanation and extraction outcome even if the rolling log fills up.
        if let Some(operations::ReportView::ReadError { title, advice }) = self.details {
            operations::row(
                &mut run.outcomes,
                self.language.text(title),
                self.language.text(advice),
            );
            if run.requeued {
                operations::row(
                    &mut run.outcomes,
                    self.language.text(Key::RecoveryQueue),
                    self.language.text(Key::RecoveryManual),
                );
            }
        }
        if let Some(operations::Publication::Extraction {
            skipped,
            restored,
            verified,
            archive_warning,
            ..
        }) = publication
        {
            let mut add = |key, value: &str| {
                operations::row(
                    &mut run.outcomes,
                    &format!("#{number}  {}", self.language.text(key)),
                    value,
                );
            };
            if restored > 0 {
                add(Key::ExtractCreated, &restored.to_string());
            }
            if let Some(count) = verified {
                add(Key::ExtractCompared, &count.to_string());
            }
            if archive_warning {
                add(
                    Key::ScanCaution,
                    self.language.text(Key::ExtractArchiveWarning),
                );
            }
            if let Some((devices, specials)) = skipped {
                add(
                    Key::ActionExtract,
                    self.language.text(Key::ExtractSkippedScope),
                );
                add(Key::ExtractSkippedDevices, &devices.to_string());
                add(Key::ExtractSkippedSpecials, &specials.to_string());
            } else {
                add(
                    Key::ActionExtract,
                    self.language.text(Key::ExtractSkippedUnavailable),
                );
            }
        }
        use std::fmt::Write;
        if !self.queue_log.is_empty() {
            self.queue_log.push_str("\n\n");
        }
        let _ = writeln!(
            self.queue_log,
            "{}/{}  {}  {}",
            number,
            run.total,
            self.language.text(key),
            run.current
        );
        self.queue_log.push_str(&self.output);
        let start = self
            .queue_log
            .ceil_char_boundary(self.queue_log.len().saturating_sub(24 * 1024));
        self.queue_log.drain(..start);
    }
    pub(super) fn finish_queue(&mut self) {
        self.draining = false;
        let Some(run) = &mut self.queue_run else {
            return;
        };
        let l = self.language;
        let mut output = String::new();
        operations::row(&mut output, l.text(Key::PackElapsed), &run.clock());
        operations::row(&mut output, l.text(Key::Queue), &run.total.to_string());
        for (key, n) in run.counts() {
            operations::row(&mut output, l.text(key), &n.to_string());
        }
        if let Some(error) = &run.acknowledgement_error {
            operations::row(
                &mut output,
                l.text(Key::QueueAckFailed),
                &error.escape_debug().to_string(),
            );
        }
        // Keep one outcome per job even when long diagnostics roll off the log.
        if !run.outcomes.is_empty() {
            output.push('\n');
            output.push_str(&std::mem::take(&mut run.outcomes));
        }
        let log_start = matches!(self.details, Some(operations::ReportView::ReadError { .. }))
            .then_some(output.len());
        for line in self.queue_log.lines().filter(|s| !s.is_empty()) {
            operations::row(&mut output, l.text(Key::Output), line);
        }
        self.details = Some(operations::ReportView::Queue { log_start });
        self.output = output;
        self.queue_log.clear();
    }
    pub fn next(&mut self) {
        if self.busy() || self.queue.running.is_some() || self.queue_needs_reduction() {
            return;
        }
        let mut queue = self.queue.clone();
        let Some(job) = queue.jobs.pop_front() else {
            return;
        };
        if !self.draining {
            self.queue_log.clear();
            self.queue_run = Some(QueueRun::new(self.queue.jobs.len()));
        }
        if let Some(run) = &mut self.queue_run {
            run.current = match &job.operation {
                Operation::Pack { output, .. } | Operation::Extract { output, .. } => output,
                Operation::Inspect { image, .. } => image,
                _ => unreachable!("validated queue job"),
            }
            .display()
            .to_string();
        }
        self.commit_queue(queue, Some(job));
        if !self.busy() {
            self.queue_outcome(None);
            self.finish_queue();
        }
    }

    fn commit_queue(&mut self, queue: Queue, claim: Option<Pending>) {
        let language = self.language;
        let manual_offset = claim
            .as_ref()
            .is_some_and(|job| !job.tools.options.offset.is_empty());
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
            queue.execute(claim, language, stop, update, send)
        });
        if let Some(job) = &mut self.job {
            if self.draining {
                job.manual_offset = manual_offset;
                self.packing = packing;
            }
            self.queue_commit = Some(receive);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::wait;
    use super::*;
    use std::fs;

    #[test]
    fn unavailable_counts_and_zero_counts_are_distinct_after_later_jobs() {
        let mut state = State::new(None);
        state.queue_run = Some(QueueRun::new(3));
        state.status = Status::Done;
        for (destination, result) in [
            (
                "first",
                Some(operations::Publication::Extraction {
                    skipped: None,
                    restored: 4,
                    verified: Some(0),
                    archive_warning: false,
                    recovered: false,
                }),
            ),
            (
                "second",
                Some(operations::Publication::Extraction {
                    skipped: Some((0, 0)),
                    restored: 0,
                    verified: None,
                    archive_warning: true,
                    recovered: false,
                }),
            ),
            ("verify", None),
        ] {
            state.queue_run.as_mut().unwrap().current = destination.into();
            state.output = "z".repeat(25 * 1024);
            state.queue_outcome(result);
        }
        state.finish_queue();
        let l = state.language;
        let label = l.text(Key::ExtractSkippedDevices);
        assert!(state.output.contains(&format!(
            "#1  {}\t{}",
            l.text(Key::ActionExtract),
            l.text(Key::ExtractSkippedUnavailable)
        )));
        assert!(
            state
                .output
                .contains(&format!("#1  {}\t4", l.text(Key::ExtractCreated)))
        );
        assert!(
            state
                .output
                .contains(&format!("#1  {}\t0", l.text(Key::ExtractCompared)))
        );
        assert!(state.output.contains(l.text(Key::ExtractArchiveWarning)));
        assert!(!state.output.contains(&format!("#1  {label}")));
        assert!(state.output.contains(&format!("#2  {label}\t0")));
        assert!(!state.output.contains(&format!("#3  {label}")));
        assert!(!state.queue_summary().unwrap().contains("first"));
    }

    #[test]
    fn unmatched_pattern_leaves_destination_free_and_queue_continues()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("input");
        let image = tmp.path().join("test.dwarfs");
        fs::create_dir(&source)?;
        fs::write(source.join("empty.txt"), b"")?;
        Operation::Pack {
            source,
            output: image.clone(),
            level: 0,
        }
        .run(
            &operations::Tools::default(),
            &AtomicBool::new(false),
            &mut |_| {},
        )?;
        let mut state = State::new(Some(image.to_str().unwrap().into()));
        state.load_queue(tmp.path().join("queue.json"))?;
        for (name, pattern) in [("missing", "*.jpg"), ("found", "*.txt")] {
            state.set_field(
                Field::Destination,
                tmp.path().join(name).to_str().unwrap().into(),
            );
            state.set_field(Field::Pattern, pattern.into());
            state.enqueue(Action::Extract)?;
        }
        state.next();
        wait(&mut state);
        assert!(
            !tmp.path().join("missing").try_exists()?,
            "{}",
            state.output
        );
        assert!(
            tmp.path().join("found/empty.txt").is_file(),
            "{}",
            state.output
        );
        assert_eq!(state.queued().len(), 0);
        let summary = state.queue_summary().unwrap();
        assert!(summary.contains(&format!("{}: 1", state.language.text(Key::StatusDone))));
        let label = state.language.text(Key::NoMatches);
        assert!(summary.contains(&format!("{label}: 1")));
        assert!(state.output.contains(&format!("#1  {label}\t")));
        assert!(
            state
                .output
                .contains(&format!("#2  {}\t", state.language.text(Key::StatusDone)))
        );
        assert!(!summary.contains("missing"));
        Ok(())
    }

    #[test]
    fn queued_exclusions_survive_log_rollover_and_stay_with_their_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("input");
        let image = tmp.path().join("test.dwarfs");
        let output = tmp.path().join("restored");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("regular"), b"keep").unwrap();
        rustix::fs::mkfifoat(rustix::fs::CWD, source.join("pipe"), rustix::fs::Mode::RUSR).unwrap();
        let tools = operations::Tools::default();
        let mut cmd = tools.command("/usr/bin/mkdwarfs").unwrap();
        cmd.arg("--with-specials")
            .arg("-i")
            .arg(&source)
            .arg("-o")
            .arg(&image);
        assert!(cmd.output().unwrap().status.success());

        let mut state = State::new(None);
        let mut run = QueueRun::new(1);
        run.current = output.display().to_string();
        state.queue_run = Some(run);
        state.draining = true;
        state.start(Key::RunningExtract, true, move |stop, update| {
            let mut report = Operation::Extract {
                image,
                output,
                pattern: String::new(),
            }
            .run(&tools, stop, update)?;
            // Evict the entire human-readable extraction report from the rolling log.
            report.output.push_str(&"x".repeat(25 * 1024));
            Ok(report)
        });
        wait(&mut state);
        assert_eq!(state.status, Status::Done);
        let l = state.language;
        assert!(
            state
                .output
                .contains(&format!("#1  {}\t0", l.text(Key::ExtractSkippedDevices)))
        );
        assert!(
            state
                .output
                .contains(&format!("#1  {}\t1", l.text(Key::ExtractSkippedSpecials)))
        );
        assert!(state.output.contains(l.text(Key::ExtractSkippedScope)));
        assert!(!state.output.contains("pipe"));
        assert!(state.output.lines().all(|l| l.matches('\t').count() == 1));
    }

    #[test]
    fn older_readers_cannot_silently_drop_restore_or_integrity_requirements() {
        for (folders, check, archive, version) in [
            (false, false, "", VERSION),
            (true, false, "", RESTORE_VERSION),
            (true, true, "", INTEGRITY_VERSION),
            (false, true, "", INTEGRITY_VERSION),
            (false, true, "zip", INTEGRITY_VERSION),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("queue.json");
            let mut state = State::new(Some("/image".into()));
            state.set_field(Field::Destination, "/out".into());
            state.load_queue(path.clone()).unwrap();
            state.options.directories_only = folders;
            state.options.verify_before_extract = check;
            state.options.archive = archive.into();
            state.enqueue(Action::Extract).unwrap();
            let bytes = fs::read(&path).unwrap();
            let disk: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(disk["version"], version);
            assert!(disk["jobs"][0]["tools"].get("recovery").is_none());
            assert!(disk["jobs"][0]["tools"].get("checks").is_none());
            let mut restored = State::new(None);
            restored.load_queue(path).unwrap();
            let mut queue = restored.queue;
            let job = &queue.jobs[0];
            assert_eq!(job.tools.options.directories_only, folders);
            assert_eq!(job.tools.options.verify_before_extract, check);
            assert_eq!(job.title.contains("--check-integrity"), check);
            queue.running = Some(Claim::new(queue.jobs.pop_front().unwrap()).unwrap());
            assert_eq!(queue.stored().version, version);
        }
    }

    #[test]
    fn upgrade_preserves_profiles_and_starts_saved_jobs_only_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let library = root.join("library.json");
        let queue = root.join("queue.json");
        // Use the previous writer's files instead of reserializing with current defaults.
        let profile = include_bytes!("../../tests/fixtures/upgrade/library.json");
        fs::write(&library, profile).unwrap();
        let saved: crate::library::Library = crate::library::read(&library).unwrap();
        assert_eq!(saved.language(), Some(Language::German));
        assert!(saved.light && !saved.remember);
        let (level, options) = &saved.profiles["Verified archive"];
        assert_eq!(level, "1");
        assert!(options.verify_pack && options.privacy);

        let jobs = include_str!("../../tests/fixtures/upgrade/queue.json")
            .replace("/studio-test/", &format!("{}/", root.display()));
        fs::write(&queue, &jobs).unwrap();
        let mut state = State::new(None);
        state.load_queue(queue.clone()).unwrap();
        assert!(!state.busy());
        assert_eq!(state.queued().len(), 2);
        let inputs = [("Photos", 1), ("Notes", 4)];
        for (job, (name, expected)) in state.queue.jobs.iter().zip(inputs) {
            let Operation::Pack {
                source,
                output,
                level,
            } = &job.operation
            else {
                panic!("expected a saved creation job");
            };
            assert_eq!(source, &root.join(name));
            assert_eq!(output, &root.join(name).with_extension("dwarfs"));
            assert_eq!(*level, expected);
            assert!(job.tools.options.verify_pack);
            assert!(!output.exists());
            fs::create_dir(source).unwrap();
            fs::write(source.join("sample.txt"), name).unwrap();
        }
        assert_eq!(fs::read_to_string(&queue).unwrap(), jobs);
        state.next();
        wait(&mut state);
        assert_eq!(state.status, Status::Done, "{}", state.output);
        for (name, _) in inputs {
            assert!(root.join(name).with_extension("dwarfs").is_file());
        }
        let mut reopened = State::new(None);
        reopened.load_queue(queue).unwrap();
        assert!(reopened.unfinished_job().is_none());
        assert_eq!(reopened.queued().len(), 0);
        assert_eq!(fs::read(library).unwrap(), profile);
    }

    #[test]
    fn versioned_files_require_a_verification_aware_reader_and_migrate_only_known_formats() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.json");
        let mut state = State::new(None);
        state.load_queue(path.clone()).unwrap();
        state.set_field(Field::Source, "/source".into());
        state.set_field(Field::Archive, "/out.dwarfs".into());
        state.options.verify_pack = true;
        state.enqueue(Action::Pack).unwrap();
        let bytes = fs::read(&path).unwrap();
        // main reads a bare VecDeque. It must not silently drop verify_pack.
        assert!(serde_json::from_slice::<VecDeque<Pending>>(&bytes).is_err());
        let mut disk: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(disk["version"], VERSION);
        assert_eq!(disk["jobs"][0]["tools"]["options"]["verify_pack"], true);
        let mut restored = State::new(None);
        crate::library::write(&path, &disk["jobs"]).unwrap();
        restored.load_queue(path.clone()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(
            restored
                .queued()
                .next()
                .unwrap()
                .contains("--check-integrity")
        );
        let legacy = serde_json::json!({"running": disk["jobs"][0], "jobs":[]});
        crate::library::write(&path, &legacy).unwrap();
        restored.load_queue(path.clone()).unwrap();
        assert!(
            restored
                .unfinished_job()
                .unwrap()
                .contains("--check-integrity")
        );
        let current = fs::read(&path).unwrap();
        restored.load_queue(path.clone()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), current);
        disk["version"] = (INTEGRITY_VERSION + 1).into();
        let unsupported = crate::library::write(&path, &disk).unwrap();
        assert!(restored.load_queue(path.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), unsupported);
        disk["running"] = legacy["running"].clone();
        assert!(
            restored
                .decode_queue(Some(&serde_json::to_vec(&disk).unwrap()))
                .is_err()
        );
    }

    #[test]
    fn stale_recovery_cannot_retry_or_remove_a_different_attempt_of_the_same_job() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.json");
        let mut current = State::new(Some("/sample.dwarfs".into()));
        current.load_queue(path.clone()).unwrap();
        current.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
        let interrupt = |state: &mut State| {
            let job = state.queue.jobs.pop_front().unwrap();
            state.queue.running = Some(Claim::new(job).unwrap());
            state.queue.save(state.language).unwrap();
        };
        interrupt(&mut current);
        let mut stale = State::new(None);
        stale.load_queue(path.clone()).unwrap();
        current.resolve_unfinished(true);
        wait(&mut current);
        interrupt(&mut current);
        let second = fs::read(&path).unwrap();
        assert_eq!(stale.unfinished_job(), current.unfinished_job());
        for retry in [false, true] {
            stale.resolve_unfinished(retry);
            wait(&mut stale);
            assert_eq!(
                stale.take_queue_error().unwrap(),
                stale.language.text(Key::QueueChanged)
            );
            assert_eq!(fs::read(&path).unwrap(), second);
        }
    }

    #[test]
    fn legacy_queue_at_capacity_remains_editable_until_the_first_claim_fits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut original = State::new(Some("/first".into()));
        let action = Action::Inspect(Inspect::Verify);
        original.enqueue(action).unwrap();
        original.set_field(Field::Image, "/second".into());
        let size = serde_json::to_vec(&original.with_job(action).unwrap().stored())
            .unwrap()
            .len();
        original.set_field(
            Field::Image,
            format!("/second{}", "x".repeat(crate::library::LIMIT - size)),
        );
        let queue = original.with_job(action).unwrap();
        assert_eq!(
            serde_json::to_vec(&queue.stored()).unwrap().len(),
            crate::library::LIMIT
        );
        let legacy = crate::library::write(&path, &queue.jobs).unwrap();

        let mut loaded = State::new(None);
        loaded.load_queue(path.clone()).unwrap();
        assert_eq!(loaded.queued().len(), 2);
        assert!(loaded.queue_needs_reduction());
        assert!(
            fs::read(&path).unwrap() == legacy,
            "migration committed an unstartable queue"
        );
        loaded.next();
        assert!(!loaded.busy());
        assert!(fs::read(&path).unwrap() == legacy);
        assert!(loaded.dequeue(1));
        assert!(!loaded.queue_needs_reduction());
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk["version"], VERSION);
        assert_eq!(disk["jobs"].as_array().unwrap().len(), 1);
        assert_eq!(loaded.queued().next(), original.queued().next());
        loaded.next();
        assert!(loaded.busy());
        wait(&mut loaded);
        assert_eq!(loaded.queued().len(), 0);
    }

    #[test]
    fn individual_additions_must_fit_the_claim_not_just_the_idle_record() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.json");
        let mut state = State::new(Some("/x".into()));
        state.load_queue(path.clone()).unwrap();
        let action = Action::Inspect(Inspect::Verify);
        let size = serde_json::to_vec(&state.with_job(action).unwrap().stored())
            .unwrap()
            .len();
        state.set_field(
            Field::Image,
            format!("/x{}", "a".repeat(crate::library::LIMIT - size)),
        );
        assert_eq!(
            serde_json::to_vec(&state.with_job(action).unwrap().stored())
                .unwrap()
                .len(),
            crate::library::LIMIT
        );
        assert_eq!(
            state.enqueue(action).unwrap_err(),
            state.language.text(Key::QueueLimit)
        );
        state.enqueue_async(action);
        wait(&mut state);
        assert_eq!(
            state.take_queue_error().unwrap(),
            state.language.text(Key::QueueLimit)
        );
        assert!(!path.exists());
        assert_eq!(state.queued().len(), 0);
    }

    fn queued_packs(root: &std::path::Path, verify: bool) -> State {
        let source = root.join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("test"), b"payload").unwrap();
        let mut state = State::new(None);
        state.load_queue(root.join("queue.json")).unwrap();
        state.options.verify_pack = verify;
        state.set_field(Field::Source, source.display().to_string());
        state.set_field(Field::Level, "0".into());
        for name in ["first.dwarfs", "second.dwarfs"] {
            state.set_field(Field::Archive, root.join(name).display().to_string());
            state.enqueue(Action::Pack).unwrap();
        }
        state
    }

    #[test]
    fn killed_pack_requires_manual_recovery_on_both_sides_of_publication() {
        use rustix::process::{Signal, getpid, kill_process};
        use std::os::unix::{fs::MetadataExt, process::ExitStatusExt};

        const CASE: &str = "DWARFS_STUDIO_KILL_PACK_TEST";
        if let Ok(phase) = std::env::var(CASE) {
            let root = std::env::temp_dir().join("pack");
            fs::create_dir(&root).unwrap();
            let state = queued_packs(&root, true);
            let mut queue = state.queue;
            let job = queue.jobs.pop_front().unwrap();
            let (send, _receive) = mpsc::sync_channel(2);
            // Both callbacks run after mkdwarfs exits, before the queue acknowledgement.
            let result = queue.execute(
                Some(job),
                state.language,
                &AtomicBool::new(false),
                &mut |event| {
                    if let Some(pack) = event.pack
                        && pack.verify
                        && pack.image_bytes.is_some() == (phase == "after")
                    {
                        fs::File::create_new(root.join("checkpoint")).unwrap();
                        kill_process(getpid(), Signal::KILL).unwrap();
                    }
                },
                send,
            );
            panic!("missed {phase} publication checkpoint: {:?}", result.err());
        }

        for phase in ["before", "after"] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().join("pack");
            // Isolate even the unpacked bundled executable, whose destructor cannot run.
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "state::queue::tests::killed_pack_requires_manual_recovery_on_both_sides_of_publication",
                ])
                .env(CASE, phase)
                .env("TMPDIR", tmp.path())
                .status()
                .unwrap();
            assert_eq!(status.signal(), Some(Signal::KILL.as_raw()), "{phase}");
            assert!(root.join("checkpoint").is_file());
            assert_eq!(fs::read(root.join("source/test")).unwrap(), b"payload");
            let mut stages = fs::read_dir(&root)
                .unwrap()
                .map(Result::unwrap)
                .filter(|e| e.file_name().to_string_lossy().starts_with(".dwarfs-gui-"));
            let stage = stages.next().unwrap().path();
            assert!(stages.next().is_none());
            assert_eq!(stage.symlink_metadata().unwrap().mode() & 0o777, 0o700);
            let published = phase == "after";
            let output = root.join("first.dwarfs");
            assert_eq!(output.try_exists().unwrap(), published);
            assert_eq!(
                fs::read_dir(&stage).unwrap().count(),
                usize::from(!published)
            );
            let image = if published {
                output
            } else {
                stage.join("image.dwarfs")
            };
            assert_eq!(image.symlink_metadata().unwrap().mode() & 0o777, 0o600);
            Operation::Inspect {
                image,
                mode: Inspect::Verify,
            }
            .run(
                &operations::Tools::default(),
                &AtomicBool::new(false),
                &mut |_| {},
            )
            .unwrap();

            let path = root.join("queue.json");
            let mut restored = State::new(None);
            restored.load_queue(path.clone()).unwrap();
            assert!(restored.unfinished_job().unwrap().contains("first.dwarfs"));
            assert_eq!(restored.queued().len(), 1);
            assert!(restored.queued().next().unwrap().contains("second.dwarfs"));
            restored.next();
            assert!(!restored.busy());
            // A published image needs no retry. A staged image needs an explicit restart.
            restored.resolve_unfinished(!published);
            wait(&mut restored);
            assert!(restored.take_queue_error().is_none());
            let mut reopened = State::new(None);
            reopened.load_queue(path).unwrap();
            assert!(!reopened.busy());
            assert!(reopened.unfinished_job().is_none());
            assert_eq!(reopened.queued().len(), if published { 1 } else { 2 });
            let first = if published {
                "second.dwarfs"
            } else {
                "first.dwarfs"
            };
            assert!(reopened.queued().next().unwrap().contains(first));
            assert!(reopened.queued().eq(restored.queued()));
            assert!(!root.join("second.dwarfs").try_exists().unwrap());
        }
    }

    #[test]
    fn failed_acknowledgement_preserves_publication_and_blocks_the_next_job() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.json");
        let mut state = queued_packs(tmp.path(), false);
        let mut queue = state.queue.clone();
        let job = queue.jobs.pop_front().unwrap();
        let mut run = QueueRun::new(2);
        run.current = job.title.clone();
        state.queue_run = Some(run);
        state.draining = true;
        let packing = state.prepare_operation(&job.operation);
        let language = state.language;
        let (send, receive) = mpsc::sync_channel(2);
        let config = path.clone();
        state.start(Key::RunningPack, true, move |stop, update| {
            let mut writer = None;
            queue.execute(
                Some(job),
                language,
                stop,
                &mut |event| {
                    if event
                        .pack
                        .as_ref()
                        .is_some_and(|metrics| metrics.image_bytes.is_some())
                        && writer.is_none()
                    {
                        writer = Some(crate::library::lock_file(&config).unwrap());
                    }
                    update(event);
                },
                send,
            )
        });
        state.packing = packing;
        state.queue_commit = Some(receive);
        wait(&mut state);
        assert_eq!(state.status, Status::Done, "{}", state.output);
        assert!(
            state
                .packing
                .as_ref()
                .unwrap()
                .metrics
                .image_bytes
                .is_some()
        );
        assert!(state.field(Field::Image).ends_with("first.dwarfs"));
        assert!(state.unfinished_job().is_some());
        assert!(
            state
                .queue_summary()
                .unwrap()
                .contains(language.text(Key::QueueAckFailed))
        );
        assert!(state.output.contains(language.text(Key::QueueAckFailed)));
        assert!(state.output.contains("first.dwarfs"));
        assert!(tmp.path().join("first.dwarfs").is_file());
        assert!(!tmp.path().join("second.dwarfs").exists());
        let mut restored = State::new(None);
        restored.load_queue(path).unwrap();
        assert_eq!(restored.queued().len(), 1);
        assert!(restored.unfinished_job().unwrap().contains("first.dwarfs"));
    }

    #[test]
    fn individual_jobs_cannot_reuse_a_waiting_or_running_output() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.json");
        let alias = tmp.path().join("alias");
        std::os::unix::fs::symlink(tmp.path(), &alias).unwrap();
        let mut state = State::new(Some("/image.dwarfs".into()));
        state.load_queue(path.clone()).unwrap();
        state.set_field(Field::Source, "/source".into());
        state.set_field(Field::Archive, alias.join("out").display().to_string());
        state.enqueue(Action::Pack).unwrap();
        let waiting = fs::read(&path).unwrap();
        state.set_field(
            Field::Destination,
            tmp.path().join("out.dwarfs").display().to_string(),
        );
        assert!(
            state
                .enqueue(Action::Extract)
                .unwrap_err()
                .contains(state.language.text(Key::BatchConflict))
        );
        assert_eq!(fs::read(&path).unwrap(), waiting);
        assert_eq!(state.queued().len(), 1);

        let job = state.queue.jobs.pop_front().unwrap();
        state.queue.running = Some(Claim::new(job).unwrap());
        state.queue.save(state.language).unwrap();
        let running = fs::read(&path).unwrap();
        state.enqueue_async(Action::Pack);
        wait(&mut state);
        assert!(
            state
                .take_queue_error()
                .unwrap()
                .contains(state.language.text(Key::BatchConflict))
        );
        assert_eq!(fs::read(&path).unwrap(), running);
        assert_eq!(state.queued().len(), 0);
        assert!(state.unfinished_job().is_some());
    }

    #[test]
    fn image_error_advice_follows_the_queued_offset_not_the_current_form() {
        let tmp = tempfile::tempdir().unwrap();
        let image = tmp.path().join("not-an-image.dwarfs");
        fs::write(&image, [0; 128]).unwrap();
        let mut state = State::new(Some(image.display().to_string()));
        state.load_queue(tmp.path().join("queue.json")).unwrap();
        state.set_image_offset("1".into());
        state.enqueue(Action::Inspect(Inspect::Verify)).unwrap();
        state.set_image_offset(String::new());
        state.next();
        wait(&mut state);
        assert_eq!(state.status, Status::Failed);
        let Some(operations::ReportView::Queue {
            log_start: Some(start),
        }) = state.details
        else {
            panic!("queue image errors need a separate technical log");
        };
        let (summary, diagnostic) = state.output.split_at(start);
        assert!(summary.contains(state.language.text(Key::ImageOffsetMismatch)));
        assert!(!summary.contains("bwrap") && !summary.contains("magic not found"));
        assert!(diagnostic.contains("magic not found"));
        assert!(!state.queue_summary().unwrap().contains("not-an-image"));
    }

    #[test]
    fn batch_verification_does_not_inherit_the_active_images_offset() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.json");
        let image = tmp.path().join("plain.dwarfs");
        fs::write(&image, b"plain").unwrap();
        let mut state = State::new(Some("/embedded.dwarfs".into()));
        state.load_queue(path.clone()).unwrap();
        state.set_image_offset("4096".into());
        state.enqueue_batch(vec![image], None);
        wait(&mut state);
        assert_eq!(state.take_queue_error(), None);
        state.enqueue(Action::Inspect(Inspect::Verify)).unwrap();

        let mut restored = State::new(None);
        restored.load_queue(path).unwrap();
        let jobs = &restored.queue.jobs;
        assert_eq!(jobs.len(), 2);
        assert!(!jobs[0].title.contains("--image-offset"));
        assert_eq!(jobs[1].tools.options.offset, "4096");
        assert!(jobs[1].title.contains("--image-offset"));
    }

    #[test]
    fn folder_batch_is_atomic_and_never_uses_an_existing_or_duplicate_target() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let queue = root.join("queue.json");
        let a = root.join("Пример.1");
        let b = root.join("other");
        let c = b.join("Пример.1");
        let out = root.join("images");
        for path in [&a, &b, &c, &out] {
            fs::create_dir(path).unwrap();
        }
        let mut state = State::new(None);
        state.load_queue(queue.clone()).unwrap();
        state.enqueue_batch(vec![a.clone(), c], Some(out.clone()));
        wait(&mut state);
        assert!(
            state
                .take_queue_error()
                .unwrap()
                .contains(state.language.text(Key::BatchConflict))
        );
        assert!(!queue.exists());
        fs::write(out.join("other.dwarfs"), b"keep").unwrap();
        state.enqueue_batch(vec![a.clone(), b.clone()], Some(out.clone()));
        wait(&mut state);
        assert!(state.take_queue_error().is_some());
        assert_eq!(fs::read(out.join("other.dwarfs")).unwrap(), b"keep");
        assert!(!queue.exists());
        state.enqueue_batch(vec![a.clone(), b.clone()], Some(b.clone()));
        wait(&mut state);
        assert!(state.take_queue_error().is_some());
        assert!(!queue.exists());
        state.enqueue_batch(vec![a.clone(), b], Some(root.to_owned()));
        wait(&mut state);
        assert_eq!(state.take_queue_error(), None);
        assert_eq!(state.queued().len(), 2);
        assert!(state.queued().next().unwrap().contains("Пример.1.dwarfs"));
        assert!(!root.join("Пример.1.dwarfs").exists());
        let saved = fs::read(&queue).unwrap();
        state.enqueue_batch(vec![a], Some(root.to_owned()));
        wait(&mut state);
        assert!(
            state
                .take_queue_error()
                .unwrap()
                .contains(state.language.text(Key::BatchConflict))
        );
        assert_eq!(fs::read(&queue).unwrap(), saved);
    }

    #[test]
    fn verification_batch_waits_for_start_and_keeps_paths_out_of_notifications() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("private-image.dwarfs");
        let b = tmp.path().join("other.dwarfs");
        fs::write(&a, b"broken").unwrap();
        fs::write(&b, b"other").unwrap();
        let mut state = State::new(None);
        state.enqueue_batch(vec![a.clone(), a, b], None);
        wait(&mut state);
        assert_eq!(state.queued().len(), 2);
        assert!(state.queued().all(|job| job.contains("--check-integrity")));
        assert!(state.queue_progress().is_none());
        assert!(state.queue_summary().is_none());
        state.next();
        assert!(state.queue_progress().unwrap().contains("1/2"));
        wait(&mut state);
        let summary = state.queue_summary().unwrap();
        assert!(summary.contains(&format!("{}: 1", state.language.text(Key::StatusFailed))));
        assert!(summary.contains(&format!("{}: 1", state.language.text(Key::QueueWaiting))));
        assert!(!summary.contains("private-image"));
        assert!(!summary.contains(&tmp.path().display().to_string()));
        assert!(state.output.contains("private-image"));
        assert!(matches!(
            state.details,
            Some(operations::ReportView::Queue { log_start: Some(_) })
        ));
        assert!(state.output.lines().all(|l| l.matches('\t').count() == 1));
        assert_eq!(state.queued().len(), 1);
    }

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
        assert_eq!(
            std::fs::read(&path).unwrap(),
            serde_json::to_vec(&claim.stored()).unwrap()
        );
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
        queue.running = Some(Claim::new(queue.jobs.pop_front().unwrap()).unwrap());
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

#[test]
fn restored_and_immediate_selections_refuse_replaced_images()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use super::tests::wait;
    use std::fs;
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("input");
    let image = temp.path().join("source.dwarfs");
    let replacement = temp.path().join("second.dwarfs");
    let queue = temp.path().join("queue.json");
    let output = temp.path().join("out");
    fs::create_dir(&source)?;
    for (path, data) in [(&image, b"before"), (&replacement, b"second")] {
        fs::write(source.join("same-name"), data)?;
        Operation::Pack {
            source: source.clone(),
            output: path.clone(),
            level: 0,
        }
        .run(
            &operations::Tools::default(),
            &AtomicBool::new(false),
            &mut |_| {},
        )?;
    }
    let mut state = State::new(Some(image.to_str().unwrap().into()));
    state.load_tree();
    wait(&mut state);
    assert_eq!(state.status, Status::Done, "{}", state.output);
    state.update_browser(crate::browser::Action::Select(0));
    state.set_field(Field::Destination, output.to_str().unwrap().into());
    state.load_queue(queue.clone())?;
    state.enqueue(Action::Extract)?;
    let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&queue)?)?;
    assert_eq!(disk["version"], VERSION);
    let mut restored = State::new(None);
    restored.load_queue(queue)?;
    let stamp = state.browser.image_stamp.unwrap();
    assert_eq!(restored.queue.jobs[0].tools.selected_image, Some(stamp));
    disk["jobs"][0]["tools"]
        .as_object_mut()
        .unwrap()
        .remove("selected_image");
    let legacy = restored.decode_queue(Some(&serde_json::to_vec(&disk)?))?;
    assert!(legacy.jobs[0].tools.selected_image.is_none());
    assert_eq!(legacy.jobs[0].tools.patterns, [":same-name"]);
    fs::rename(replacement, image)?;
    state.run(Action::Extract);
    wait(&mut state);
    assert_eq!(state.status, Status::Failed, "{}", state.output);
    assert!(
        state
            .output
            .contains(state.language.text(Key::ComparisonChanged))
            && !output.exists()
    );
    restored.next();
    wait(&mut restored);
    assert_eq!(restored.status, Status::Failed, "{}", restored.output);
    assert!(
        restored
            .output
            .contains(restored.language.text(Key::ComparisonChanged))
            && !output.exists()
    );
    Ok(())
}
