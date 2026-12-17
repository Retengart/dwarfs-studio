//! Form state, validation and the lifecycle of the single background job.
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
            Self::Attributes => "pxattr",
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
                Action::Inspect(Inspect::List),
                Action::Inspect(Inspect::Verify),
                Action::Inspect(Inspect::Json),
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
    const COUNT: usize = Self::Attribute as usize + 1;

    pub fn has_picker(self) -> bool {
        self.picker().is_some()
    }

    fn picker(self) -> Option<(&'static str, bool)> {
        match self {
            Self::Source | Self::Mountpoint => Some(("--getexistingdirectory", false)),
            Self::Archive => Some(("--getsavefilename", true)),
            Self::Image => Some(("--getopenfilename", true)),
            Self::Destination => Some(("--getsavefilename", false)),
            Self::LocalPath => Some(("--getopenfilename", false)),
            Self::Level | Self::Pattern | Self::Attribute => None,
        }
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

pub struct State {
    pub page: Page,
    pub language: Language,
    pub status: Status,
    pub percent: Option<u8>,
    pub output: String,
    fields: [String; Field::COUNT],
    job: Option<Job>,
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
            language: Language::default(),
            fields,
            status: Status::Ready,
            percent: None,
            output: String::new(),
            job: None,
        }
    }

    pub fn field(&self, field: Field) -> &str {
        &self.fields[field as usize]
    }
    pub fn field_mut(&mut self, field: Field) -> &mut String {
        &mut self.fields[field as usize]
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn cancellable(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.cancellable)
    }

    pub fn browse(&mut self, field: Field) {
        if self.busy() {
            return;
        }
        if let Some((option, filter)) = field.picker() {
            let initial = self.field(field).to_owned();
            let filter = filter.then(|| {
                format!(
                    "{} (*.dwarfs *.dwfs);;{} (*)",
                    self.language.text(Key::Images),
                    self.language.text(Key::AllFiles)
                )
            });
            self.start(Key::RunningPicker, true, move |stop, _| {
                operations::pick_path(option, &initial, filter.as_deref(), stop)
                    .map(|path| Finished::Picked(field, path))
            });
        }
    }

    pub fn run(&mut self, action: Action) {
        if self.busy() {
            return;
        }
        match self.operation(action) {
            Ok(operation) => self.launch(operation),
            Err(error) => self.fail(error),
        }
    }

    /// Stream the complete report directly to a new file, keeping only diagnostics in memory.
    pub fn export(&mut self, kind: Export) {
        if self.busy() {
            return;
        }
        let image = std::path::PathBuf::from(self.field(Field::Image));
        self.start(Key::RunningExport, true, move |stop, _| {
            let Some(path) = operations::pick_path("--getsavefilename", "", None, stop)? else {
                return Ok(Finished::Dismissed);
            };
            operations::export(&image, kind, std::path::Path::new(&path), stop)
                .map(Finished::Report)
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

    fn launch(&mut self, operation: Operation) {
        self.start(
            operation.active_key(),
            operation.cancellable(),
            move |stop, update| operation.run(stop, update).map(Finished::Report),
        );
    }

    pub fn cancel(&mut self) {
        if let Some(job) = &self.job
            && job.cancellable
        {
            job.stop.store(true, Ordering::Relaxed);
            self.status = Status::Cancelling;
        }
    }

    pub fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let pending = job.latest.lock().ok().and_then(|mut slot| slot.take());

        if let Some(update) = pending {
            self.percent = update.percent.or(self.percent);
            self.output = update.output;
        }
        let result = match job.finished.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(self.language.text(Key::Disconnected).into()),
            Err(TryRecvError::Empty) => return,
        };
        let stopped = job.stop.load(Ordering::Relaxed);
        self.job = None;
        self.percent = None;

        match result {
            Ok(Finished::Report(report)) => {
                if let Some(image) = report.image
                    && let Ok(path) = image.into_os_string().into_string()
                {
                    *self.field_mut(Field::Image) = path;
                }
                self.output = report.output;
                self.status = if report.partial {
                    Status::Partial
                } else {
                    Status::Done
                };
            }
            Ok(Finished::Picked(field, Some(path))) => {
                *self.field_mut(field) = path;

                self.status = Status::Ready;
            }
            Ok(Finished::Dismissed | Finished::Picked(_, None)) => self.status = Status::Ready,
            Err(error) if stopped => {
                self.status = Status::Cancelled;
                self.output = error;
            }
            Err(error) => self.fail(error),
        }
    }

    fn fail(&mut self, error: String) {
        self.status = Status::Failed;
        self.output = error;
    }

    fn start(
        &mut self,
        label: Key,
        cancellable: bool,
        run: impl FnOnce(&AtomicBool, &mut dyn FnMut(Update)) -> Result<Finished, String>
        + Send
        + 'static,
    ) {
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
            Err(error) => self.fail(format!("{}: {error}", self.language.text(Key::Spawn))),
        }
    }

    fn operation(&self, action: Action) -> Result<Operation, String> {
        let image = || self.field(Field::Image).into();
        let mountpoint = || self.field(Field::Mountpoint).into();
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
                    output: self.field(Field::Archive).into(),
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

enum Finished {
    Dismissed,
    Report(Report),
    Picked(Field, Option<String>),
}

struct Job {
    handle: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    cancellable: bool,
    latest: Arc<Mutex<Option<Update>>>,
    finished: Receiver<Result<Finished, String>>,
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
