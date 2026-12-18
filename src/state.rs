//! Form state, validation and the lifecycle of the single background job.
mod images;
use crate::locale::Key;
use crate::locale::{self, Language};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crate::operations::{self, Export, Inspect, Operation, Report, Update};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Pack,
    Inspect,
    Extract,
    Mount,
    Attributes,
}

impl Page {
    pub const ALL: [Self; 5] = [
        Self::Pack,
        Self::Inspect,
        Self::Extract,
        Self::Mount,
        Self::Attributes,
    ];

    pub fn tool(self) -> &'static str {
        match self {
            Self::Pack => "mkdwarfs",
            Self::Inspect => "dwarfsck",
            Self::Extract => "dwarfsextract",
            Self::Mount => "dwarfs / fusermount3",
            Self::Attributes => "xattr",
        }
    }

    pub fn fields(self) -> &'static [Field] {
        match self {
            Self::Pack => &[Field::Source, Field::Archive, Field::Level],
            Self::Inspect => &[Field::Image],
            Self::Extract => &[Field::Image, Field::Destination, Field::Pattern],
            Self::Mount => &[Field::Image, Field::Mountpoint],
            Self::Attributes => &[Field::LocalPath, Field::Attribute],
        }
    }

    pub fn actions(self) -> &'static [Action] {
        match self {
            Self::Pack => &[Action::Pack],
            Self::Inspect => &[
                Action::Inspect(Inspect::Summary),
                Action::Inspect(Inspect::Verify),
                Action::Inspect(Inspect::Sha256),
            ],
            Self::Extract => &[Action::Extract],
            Self::Mount => &[Action::Mount, Action::Unmount],
            Self::Attributes => &[Action::ListAttributes, Action::ReadAttribute],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Source,
    Archive,
    Level,
    Image,
    Destination,
    Pattern,
    Mountpoint,
    LocalPath,
    Attribute,
}

impl Field {
    pub const COUNT: usize = Self::Attribute as usize + 1;

    pub fn has_picker(self) -> bool {
        !matches!(self, Self::Level | Self::Pattern | Self::Attribute)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Pack,
    Inspect(Inspect),
    Extract,
    Mount,
    Unmount,
    ListAttributes,
    ReadAttribute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ready,
    Running(Key),
    Cancelling,
    Done,
    Partial,
    Cancelled,
    Failed,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Pending {
    operation: Operation,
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
        self.title.push_str(" — ");
        self.title.push_str(&self.operation.preview(&self.tools)?);
        Ok(())
    }
}

pub struct PackRun {
    pub destination: String,
    pub metrics: operations::PackMetrics,
    pub elapsed: std::time::Duration,
    started: std::time::Instant,
}

struct QueueFile {
    path: std::path::PathBuf,
    snapshot: Option<Vec<u8>>,
}

pub struct State {
    pub packing: Option<PackRun>,
    images: Vec<images::Image>,
    active: usize,
    pub browser: crate::browser::Browser,
    tree: Option<Receiver<crate::browser::Browser>>,
    pub options: crate::advanced::Options,
    queue_file: Result<Option<QueueFile>, String>,
    queue: std::collections::VecDeque<Pending>,
    draining: bool,
    queue_log: String,
    used_image: Option<String>,
    pub mounts: Vec<(String, String)>,
    pub page: Page,
    pub language: Language,
    pub status: Status,
    pub percent: Option<u8>,
    pub output: String,
    pub details: Option<operations::DetailSection>,
    fields: [String; Field::COUNT],
    job: Option<Job>,
    tools: operations::Tools,
}

impl State {
    pub fn from_args() -> Self {
        Self::new(
            std::env::args_os()
                .nth(1)
                .and_then(|path| path.into_string().ok()),
        )
    }

    pub fn new(image: Option<String>) -> Self {
        let mut fields = std::array::from_fn(|_| String::new());
        fields[Field::Level as usize] = "7".into();
        let page = if let Some(image) = image.filter(|image| !image.is_empty()) {
            fields[Field::Image as usize] = image;
            Page::Inspect
        } else {
            Page::Pack
        };
        Self {
            page,
            packing: None,
            images: vec![Default::default()],
            active: 0,
            language: Language::default(),
            fields,
            status: Status::Ready,
            details: None,
            percent: None,
            output: String::new(),
            job: None,
            options: Default::default(),
            queue_file: Ok(None),
            queue: Default::default(),
            draining: false,
            queue_log: String::new(),
            used_image: None,
            mounts: Vec::new(),
            browser: Default::default(),
            tree: None,
            tools: operations::Tools::default(),
        }
    }

    pub fn field(&self, field: Field) -> &str {
        &self.fields[field as usize]
    }
    pub fn field_mut(&mut self, field: Field) -> &mut String {
        &mut self.fields[field as usize]
    }
    pub fn has_image(&self) -> bool {
        !self.field(Field::Image).trim().is_empty()
    }

    pub fn can_run(&self, action: Action) -> bool {
        match action {
            Action::Inspect(_) | Action::Extract | Action::Mount => self.has_image(),
            Action::Unmount => !self.field(Field::Mountpoint).trim().is_empty(),
            _ => true,
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn cancellable(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.cancellable)
    }

    pub fn run(&mut self, action: Action) {
        if self.busy() || !self.can_run(action) {
            return;
        }
        match self.operation(action) {
            Ok(operation) => self.launch(operation),
            Err(error) => self.fail(error),
        }
    }

    /// Stream the complete report directly to a new file, keeping only diagnostics in memory.
    pub fn export(&mut self, kind: Export, path: String) {
        if self.busy() || !self.has_image() {
            return;
        }
        let image = std::path::PathBuf::from(self.field(Field::Image));
        self.used_image = Some(image.display().to_string());
        let tools = self.configured();
        self.start(Key::RunningExport, true, move |stop, _| {
            operations::export(&tools, &image, kind, std::path::Path::new(&path), stop)
        });
    }

    pub fn edit_attribute(&mut self, value: Option<String>) {
        if !self.busy() {
            self.launch(Operation::EditAttribute {
                path: self.field(Field::LocalPath).into(),
                name: self.field(Field::Attribute).into(),
                value,
            });
        }
    }

    fn configured(&self) -> operations::Tools {
        let mut tools = self.tools.clone();
        tools.options = self.options.clone();
        tools
    }
    fn for_operation(&self, op: &Operation) -> operations::Tools {
        let mut tools = self.configured();
        if matches!(op, Operation::Extract { .. }) {
            tools.patterns = self.browser.patterns();
        }
        tools
    }
    pub fn file_preview(
        &self,
        index: usize,
    ) -> Option<impl FnOnce(&AtomicBool) -> Result<operations::FilePreview, String> + Send + use<>>
    {
        let entry = self.browser.properties(index)?;
        if !entry.regular {
            return None;
        }
        let path = entry.path.to_owned();
        let size = entry.size?;
        let pattern = self.browser.pattern(index);
        let image = std::path::PathBuf::from(self.field(Field::Image));
        let tools = self.configured();
        let language = self.language;
        Some(move |stop: &AtomicBool| {
            crate::locale::set_worker_language(language);
            operations::read_file(&tools, &image, &path, &pattern, size, stop)
        })
    }
    pub fn preview(&self, action: Action) -> Result<String, String> {
        let op = self.operation(action)?;
        op.preview(&self.for_operation(&op))
    }
    pub fn restore_queue(&mut self) {
        let path = crate::library::location().map(|p| p.with_file_name("queue.json"));
        if let Err(error) = path
            .map_err(|e| e.to_string())
            .and_then(|path| self.load_queue(path))
        {
            let message = format!("{}: {error}", self.language.text(Key::Queue));
            self.queue_file = Err(message.clone());
            self.fail(message);
        }
    }
    fn load_queue(&mut self, path: std::path::PathBuf) -> Result<(), String> {
        let snapshot = crate::library::read_bytes(&path).map_err(|e| e.to_string())?;
        let mut jobs: std::collections::VecDeque<Pending> = match snapshot.as_deref() {
            Some(data) => serde_json::from_slice(data).map_err(|e| e.to_string())?,
            None => Default::default(),
        };
        for job in &mut jobs {
            job.validate(self.language)?;
            #[cfg(feature = "bundled")]
            job.tools.share_directory(&self.tools);
        }
        self.queue = jobs;
        self.queue_file = Ok(Some(QueueFile { path, snapshot }));
        Ok(())
    }
    fn save_queue(&mut self) -> Result<(), String> {
        if let Some(file) = self.queue_file.as_mut().map_err(|e| e.clone())? {
            let _lock = crate::library::lock_directory(&file.path).map_err(|e| e.to_string())?;
            if crate::library::read_bytes(&file.path).map_err(|e| e.to_string())? != file.snapshot {
                return Err(self.language.text(Key::QueueChanged).into());
            }
            file.snapshot =
                Some(crate::library::write(&file.path, &self.queue).map_err(|e| e.to_string())?);
        }
        Ok(())
    }
    pub fn enqueue(&mut self, action: Action) -> Result<(), String> {
        let operation = self.operation(action)?;
        let mut job = Pending {
            tools: self.for_operation(&operation),
            operation,
            title: String::new(),
        };
        job.validate(self.language)?;
        self.queue.push_back(job);
        if let Err(error) = self.save_queue() {
            self.queue.pop_back();
            return Err(error);
        }
        Ok(())
    }
    pub fn queued(&self) -> impl Iterator<Item = &str> {
        self.queue.iter().map(|p| p.title.as_str())
    }
    pub fn dequeue(&mut self, i: usize) -> bool {
        self.take_pending(i).is_some()
    }
    fn take_pending(&mut self, i: usize) -> Option<Pending> {
        let job = self.queue.remove(i)?;
        if let Err(error) = self.save_queue() {
            self.queue.insert(i, job);
            self.fail(error);
            return None;
        }
        Some(job)
    }
    pub fn next(&mut self) {
        if self.busy() {
            return;
        }
        if !self.draining {
            self.queue_log.clear();
        }
        self.draining = false;
        let Some(front) = self.queue.front() else {
            return;
        };
        // Spawn before consuming the job. The worker cannot run until the
        // removal has been committed under the shared configuration lock.
        let (send, receive) = mpsc::sync_channel::<Pending>(1);
        self.start(
            front.operation.active_key(),
            front.operation.cancellable(),
            move |stop, update| {
                let pending = receive.recv().map_err(|e| e.to_string())?;
                pending.operation.run(&pending.tools, stop, update)
            },
        );
        if !self.busy() {
            return;
        }
        let Some(pending) = self.take_pending(0) else {
            drop(send);
            self.job = None;
            return;
        };
        self.draining = true;
        self.packing = self.prepare_operation(&pending.operation);
        if let Err(error) = send.send(pending) {
            self.queue.push_front(error.0);
            self.draining = false;
            self.job = None;
            self.used_image = None;
            let error = self
                .save_queue()
                .err()
                .unwrap_or_else(|| self.language.text(Key::Disconnected).into());
            self.fail(error);
        }
    }

    fn clear_image_details(&mut self) {
        if self.details.take().is_some() {
            self.output.clear();
        }
    }
    pub fn select_image(&mut self, path: String) {
        if !self.busy() && self.field(Field::Image) != path {
            self.clear_image_details();
            self.browser = Default::default();
            *self.field_mut(Field::Image) = path;
        }
    }
    pub fn open_mount(&mut self, path: String) {
        if self.busy() {
            return;
        }
        self.start(Key::OpenMount, false, move |_, _| {
            if !std::path::Path::new(&path).is_absolute()
                || !crate::library::mounted()
                    .map_err(|e| e.to_string())?
                    .iter()
                    .any(|(mount, _)| mount == &path)
            {
                return Err(locale::message(Key::MissingMount).into());
            }
            let status = std::process::Command::new("/usr/bin/xdg-open")
                .arg(&path)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("xdg-open: {status}"));
            }
            Ok(Report {
                details: None,
                image: None,
                output: path,
                partial: false,
            })
        });
    }
    pub fn refresh_mounts(&mut self) {
        match crate::library::mounted() {
            Ok(m) => self.mounts = m,
            Err(e) => self.fail(e.to_string()),
        }
    }
    pub fn check_space(&mut self) {
        if self.busy() {
            return;
        }
        let extract = self.page == Page::Extract;
        let path = std::path::PathBuf::from(self.field(if extract {
            Field::Destination
        } else {
            Field::Archive
        }));
        let image = std::path::PathBuf::from(self.field(Field::Image));
        let tools = self.configured();
        let l = self.language;
        self.start(Key::RunningInspect, true, move |stop, _| {
            let mut output = format!(
                "{}: {}",
                l.text(Key::SpaceFree),
                crate::advanced::space(&path)
            );
            if extract {
                let size = operations::original_size(&tools, &image, stop)?;
                output.push_str(&format!(
                    "\n{}: {:.2} MiB ({size} B)",
                    l.text(Key::SpaceOriginal),
                    size as f64 / 1048576.
                ));
            }
            Ok(Report {
                details: None,
                image: None,
                partial: false,
                output,
            })
        });
    }
    pub fn show_details(&mut self, section: operations::DetailSection) {
        if self.busy() || !self.has_image() {
            return;
        }
        let image = std::path::PathBuf::from(self.field(Field::Image));
        let tools = self.configured();
        self.start(Key::RunningInspect, true, move |stop, _| {
            section.load(&tools, &image, stop)
        });
    }
    pub fn load_tree(&mut self) {
        if self.busy() || !self.has_image() {
            return;
        }
        let tools = self.configured();
        let image = std::path::PathBuf::from(self.field(Field::Image));
        let (tx, rx) = mpsc::sync_channel(1);
        self.used_image = Some(image.display().to_string());
        self.tree = Some(rx);
        self.browser = Default::default();
        self.start(Key::RunningInspect, true, move |stop, _| {
            let browser = operations::browse(&tools, &image, stop)?;
            tx.send(browser).map_err(|e| e.to_string())?;
            Ok(Report {
                details: None,
                image: None,
                output: String::new(),
                partial: false,
            })
        });
    }
    fn prepare_operation(&mut self, operation: &Operation) -> Option<PackRun> {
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

    fn launch(&mut self, operation: Operation) {
        let tools = self.for_operation(&operation);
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
            job.stop.store(true, Ordering::Relaxed);
            self.status = Status::Cancelling;
        }
    }

    pub fn poll(&mut self) -> Option<String> {
        let job = self.job.as_ref()?;
        // Receive completion first so the final counters cannot arrive between polls and be lost.
        let result = job.finished.try_recv();
        if let Some(pack) = &mut self.packing {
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
        let result = match result {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(self.language.text(Key::Disconnected).into()),
            Err(TryRecvError::Empty) => return None,
        };
        let stopped = job.stop.load(Ordering::Relaxed);
        self.job = None;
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
            if !stopped && success && !self.queue.is_empty() {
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

    fn start(
        &mut self,
        label: Key,
        cancellable: bool,
        run: impl FnOnce(&AtomicBool, &mut dyn FnMut(Update)) -> Result<Report, String> + Send + 'static,
    ) {
        self.packing = None;
        self.details = None;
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
                    handle: Some(handle),
                    stop,
                    cancellable,
                    latest,
                    finished,
                });
                self.status = Status::Running(label);
                self.percent = None;
                self.output.clear();
            }
            Err(error) => {
                self.draining = false;
                self.used_image = None;
                self.fail(format!("{}: {error}", self.language.text(Key::Spawn)));
            }
        }
    }

    pub fn archive_name(value: &str) -> String {
        let path = std::path::Path::new(value);
        if path.file_name().is_some()
            && path.extension().is_none()
            && !value.ends_with('/')
            && !value.ends_with("/.")
        {
            format!("{value}.dwarfs")
        } else {
            value.to_owned()
        }
    }

    fn operation(&self, action: Action) -> Result<Operation, String> {
        let image = || self.field(Field::Image).into();
        let mountpoint = || {
            use std::path::{Path, PathBuf};
            let path = self.field(Field::Mountpoint);
            if action == Action::Mount
                && path.is_empty()
                && let Some(home) = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                && let Some(name) = Path::new(self.field(Field::Image)).file_stem()
            {
                return home.join(format!("DwarFS-{}", name.to_string_lossy()));
            }
            path.into()
        };
        let operation = match action {
            Action::Pack => {
                let level = self
                    .field(Field::Level)
                    .parse::<u8>()
                    .ok()
                    .filter(|level| *level <= 9)
                    .ok_or_else(|| self.language.text(Key::InvalidLevel).to_owned())?;
                Operation::Pack {
                    source: self.field(Field::Source).into(),
                    output: Self::archive_name(self.field(Field::Archive)).into(),
                    level,
                }
            }
            Action::Inspect(mode) => Operation::Inspect {
                image: image(),
                mode,
            },
            Action::Extract => Operation::Extract {
                image: image(),
                output: self.field(Field::Destination).into(),
                pattern: self.field(Field::Pattern).into(),
            },
            Action::Mount => Operation::Mount {
                image: image(),
                mountpoint: mountpoint(),
            },
            Action::Unmount => Operation::Unmount {
                mountpoint: mountpoint(),
            },
            Action::ListAttributes | Action::ReadAttribute => Operation::Attributes {
                path: self.field(Field::LocalPath).into(),
                name: matches!(action, Action::ReadAttribute)
                    .then(|| self.field(Field::Attribute).into()),
            },
        };
        Ok(operation)
    }
}

struct Job {
    handle: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    cancellable: bool,
    latest: Arc<Mutex<Option<Update>>>,
    finished: Receiver<Result<Report, String>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.cancellable {
            self.stop.store(true, Ordering::Relaxed);
        }
        // A filesystem or FUSE operation can stall in the kernel. A timed-out
        // worker must never hold up window teardown indefinitely.
        if matches!(
            self.finished
                .recv_timeout(std::time::Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            self.stop.store(true, Ordering::Relaxed);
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

#[cfg(test)]
mod tests;
