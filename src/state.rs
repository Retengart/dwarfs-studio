//! Form state, validation and the lifecycle of the single background job.
mod launch;
pub use launch::Startup;
mod images;
pub use images::ComparisonView;
mod jobs;
mod queue;
use crate::advanced::Options;
use crate::locale::Key;
use crate::locale::{self, Language};
use jobs::Job;
use queue::Queue;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};

use crate::operations::{self, Export, Inspect, Operation, Report};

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
    NoMatches,
    Partial,
    Cancelled,
    Failed,
}

#[derive(Clone)]
pub struct PackRun {
    pub destination: String,
    pub metrics: operations::PackMetrics,
    pub elapsed: std::time::Duration,
    started: std::time::Instant,
}

pub struct State {
    pub packing: Option<PackRun>,
    images: Vec<images::Image>,
    active: usize,
    browser: crate::browser::Browser,
    tree: Option<Receiver<crate::browser::Browser>>,
    comparison: Option<images::Snapshot>,
    pending_comparison: Option<Receiver<images::Snapshot>>,
    pending_selection: Option<(bool, Receiver<crate::browser::Browser>)>,
    options: Options,
    queue: Queue,
    queue_commit: Option<Receiver<Result<Queue, String>>>,
    queue_error: Option<String>,
    draining: bool,
    queue_log: String,
    queue_run: Option<queue::QueueRun>,
    used_image: Option<String>,
    pub selected_mounts: std::collections::BTreeMap<String, u64>,
    pub mounts: Vec<(String, String)>,
    pub page: Page,
    pub language: Language,
    pub status: Status,
    pub percent: Option<u8>,
    pub output: String,
    pub details: Option<operations::ReportView>,
    fields: [String; Field::COUNT],
    automatic_archive: bool,
    job: Option<Job>,
    tools: operations::Tools,
}

impl State {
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
            automatic_archive: false,
            status: Status::Ready,
            details: None,
            percent: None,
            output: String::new(),
            job: None,
            options: Default::default(),
            queue_commit: None,
            queue_error: None,
            queue: Default::default(),
            draining: false,
            queue_log: String::new(),
            queue_run: None,
            used_image: None,
            selected_mounts: Default::default(),
            mounts: Vec::new(),
            browser: Default::default(),
            tree: None,
            comparison: None,
            pending_comparison: None,
            pending_selection: None,
            tools: operations::Tools::default(),
        }
    }

    pub fn field(&self, field: Field) -> &str {
        &self.fields[field as usize]
    }
    pub fn set_field(&mut self, field: Field, value: String) {
        if self.busy() {
            return;
        }
        if field == Field::Source
            && value != self.field(field)
            && matches!(
                self.details,
                Some(operations::ReportView::Lab { .. } | operations::ReportView::Trials)
            )
        {
            self.clear_report();
        }
        if field == Field::Archive {
            self.automatic_archive = false;
        }
        match field {
            Field::Image if value.is_empty() => self.close_image(self.active),
            Field::Image => self.open_image(value),
            _ => *self.field_mut(field) = value,
        }
    }

    pub fn browser(&self) -> &crate::browser::Browser {
        &self.browser
    }

    pub fn loading_tree(&self) -> bool {
        self.tree.is_some() && self.busy()
    }

    pub fn update_browser(&mut self, action: crate::browser::Action) {
        self.browser.update(action);
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Edit settings atomically, retaining a tree only for the same filesystem.
    pub fn edit_options(&mut self, edit: impl FnOnce(&mut Options)) -> bool {
        if self.busy() {
            return false;
        }
        let mut next = self.options.clone();
        edit(&mut next);
        let invalidated = self.options.offset() != next.offset();
        self.options = next;
        if invalidated {
            self.clear_image_details();
            self.browser = Default::default();
        }
        invalidated
    }

    fn field_mut(&mut self, field: Field) -> &mut String {
        &mut self.fields[field as usize]
    }
    pub fn has_image(&self) -> bool {
        !self.field(Field::Image).trim().is_empty()
    }

    pub fn can_run(&self, action: Action) -> bool {
        match action {
            Action::Pack => {
                !self.field(Field::Source).trim().is_empty()
                    && !self.field(Field::Archive).trim().is_empty()
            }
            Action::Inspect(_) | Action::Mount => self.has_image(),
            Action::Extract => self.has_image() && self.browser.selection_error.is_none(),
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
    pub fn export_pack(&mut self, path: String) {
        if self.busy() {
            return;
        }
        let Some(run) = self.packing.take() else {
            return;
        };
        let metrics = run.metrics.clone();
        let elapsed = run.elapsed;
        self.start(Key::RunningExport, true, move |stop, _| {
            metrics.export_report(std::path::Path::new(&path), elapsed, stop)
        });
        // Keep the finished job available for retries even if the destination is invalid.
        if let Some(job) = &mut self.job {
            job.pack_report = Some(Box::new(run));
        } else {
            self.packing = Some(run);
        }
    }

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
    fn for_operation(&self, op: &Operation) -> Result<operations::Tools, String> {
        let mut tools = self.configured();
        if matches!(op, Operation::Extract { .. }) {
            tools.patterns = self.browser.patterns()?;
            if !tools.patterns.is_empty() {
                tools.selected_image = self.browser.image_stamp;
            }
        }
        Ok(tools)
    }
    pub fn export_preview(&mut self, index: usize, output: String) {
        if self.busy() {
            return;
        }
        let entry = match self.browser.properties(index) {
            Ok(Some(entry)) if entry.regular => entry,
            Ok(_) => return self.fail(self.language.text(Key::FileUnsupported).into()),
            Err(error) => return self.fail(error),
        };
        let Some(size) = entry.size else {
            return self.fail(self.language.text(Key::FileUnsupported).into());
        };
        let pattern = match self.browser.pattern(index) {
            Ok(pattern) => pattern,
            Err(error) => return self.fail(error),
        };
        let image = std::path::PathBuf::from(self.field(Field::Image));
        let mut tools = self.configured();
        tools.selected_image = self.browser.image_stamp;
        self.start(Key::RunningExport, true, move |stop, _| {
            operations::export_file(
                &tools,
                &image,
                &entry.path,
                &pattern,
                size,
                std::path::Path::new(&output),
                stop,
            )
        });
    }

    /// Returns `None` for stale indices or entries without a known file size.
    ///
    /// # Errors
    /// Fails if the tree index cannot supply the path or selection pattern.
    pub fn file_preview(
        &self,
        index: usize,
    ) -> Result<
        Option<impl FnOnce(&AtomicBool) -> Result<operations::FilePreview, String> + Send + use<>>,
        String,
    > {
        let Some(entry) = self.browser.properties(index)? else {
            return Ok(None);
        };
        let Some(size) = entry.size.filter(|_| entry.regular) else {
            return Ok(None);
        };
        let path = entry.path;
        let pattern = self.browser.pattern(index)?;
        let image = std::path::PathBuf::from(self.field(Field::Image));
        let mut tools = self.configured();
        tools.selected_image = self.browser.image_stamp;
        let language = self.language;
        Ok(Some(move |stop: &AtomicBool| {
            crate::locale::set_worker_language(language);
            operations::read_file(&tools, &image, &path, &pattern, size, stop)
        }))
    }
    pub fn preview(&self, action: Action) -> Result<String, String> {
        locale::with_language(self.language, || {
            let op = self.operation(action)?;
            op.preview(&self.for_operation(&op)?)
        })
    }
    pub fn clear_report(&mut self) {
        self.comparison = None;
        self.details = None;
        self.output.clear();
    }
    fn clear_image_details(&mut self) {
        if self.details.is_some() {
            self.clear_report();
        }
    }
    fn select_image(&mut self, path: String) {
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
                publication: None,
                output: path,
                partial: false,
            })
        });
    }
    pub fn select_mount(&mut self, path: String, on: bool) {
        if self.busy() {
            return;
        }
        if !on {
            self.selected_mounts.remove(&path);
            return;
        }
        let id = std::fs::read_to_string("/proc/self/mountinfo")
            .ok()
            .and_then(|s| crate::library::mount_id(&s, &path));
        if let Some(id) = id {
            self.selected_mounts.insert(path, id);
        } else {
            self.fail(self.language.text(Key::MissingMount).into());
        }
    }

    pub fn mount_activity(&mut self) {
        if self.busy() || self.selected_mounts.is_empty() {
            return;
        }
        let selected = self.selected_mounts.clone();
        self.start(Key::OpenDescriptors, true, move |stop, _| {
            let counts =
                crate::library::open_counts(std::path::Path::new("/proc"), &selected, stop)?;
            let info =
                std::fs::read_to_string("/proc/self/mountinfo").map_err(|e| e.to_string())?;
            let mut output = locale::message(Key::OpenDescriptors).to_string();
            for (path, id) in selected {
                if crate::library::mount_id(&info, &path) != Some(id) {
                    return Err(locale::message(Key::MissingMount).into());
                }
                operations::row(&mut output, &path, &counts[&id].to_string());
            }
            Ok(Report {
                output,
                details: None,
                publication: None,
                partial: false,
            })
        });
    }

    pub fn unmount_selected(&mut self) {
        if self.busy() || self.selected_mounts.is_empty() {
            return;
        }
        let selected = std::mem::take(&mut self.selected_mounts);
        let tools = self.configured();
        self.start(Key::RunningUnmount, false, move |stop, _| {
            let mut output = String::new();
            let mut partial = false;
            // Descending order unmounts nested paths before their parents.
            for (path, id) in selected.into_iter().rev() {
                let info =
                    std::fs::read_to_string("/proc/self/mountinfo").map_err(|e| e.to_string())?;
                let result = if crate::library::mount_id(&info, &path) == Some(id) {
                    Operation::Unmount {
                        mountpoint: path.clone().into(),
                    }
                    .run(&tools, stop, &mut |_| {})
                    .map(|r| r.output)
                } else {
                    Err(locale::message(Key::MissingMount).into())
                };
                partial |= result.is_err();
                operations::row(
                    &mut output,
                    &path,
                    &result
                        .unwrap_or_else(|e| format!("{}: {e}", locale::message(Key::StatusFailed))),
                );
            }
            Ok(Report {
                output,
                details: None,
                publication: None,
                partial,
            })
        });
    }

    pub fn refresh_mounts(&mut self) {
        match crate::library::mounted() {
            Ok(m) => {
                self.selected_mounts
                    .retain(|p, _| m.iter().any(|(path, _)| path == p));
                self.mounts = m;
            }
            Err(e) => self.fail(e.to_string()),
        }
    }
    pub fn trial_pack(&mut self, verify_source: bool) {
        if self.busy() || !self.can_run(Action::Pack) {
            return;
        }
        let operation = match self.operation(Action::Pack) {
            Ok(op) => op,
            Err(error) => return self.fail(error),
        };
        let tools = self.configured();
        let packing = self.prepare_operation(&operation);
        self.start(Key::RunningPack, true, move |stop, update| {
            operations::trial::build(tools, operation, verify_source, stop, update)
        });
        if self.busy() {
            self.packing = packing;
        }
    }

    pub fn accept_trial(&mut self) {
        if self.busy()
            || !self
                .packing
                .as_ref()
                .is_some_and(|run| run.metrics.is_trial())
        {
            return;
        }
        let run = self.packing.take().unwrap();
        let metrics = run.metrics.clone();
        self.start(Key::PackFinalizing, true, move |stop, update| {
            metrics.accept(stop, update)
        });
        // Retain the private image on failure so a destination conflict is retryable.
        if let Some(job) = &mut self.job {
            job.pack_report = Some(Box::new(run.clone()));
        }
        self.packing = Some(run);
    }

    pub fn benchmark(&mut self, selected: [bool; 5]) {
        if self.busy() {
            return;
        }
        let source = std::path::PathBuf::from(self.field(Field::Source));
        let tools = self.configured();
        self.start(Key::AutoRunning, true, move |stop, update| {
            operations::benchmark(tools, &source, selected, stop, update)
        });
    }

    pub fn auto_level(&mut self) {
        if self.busy() {
            return;
        }
        let source = std::path::PathBuf::from(self.field(Field::Source));
        let tools = self.configured();
        let (send, receive) = mpsc::sync_channel(1);
        self.start(Key::AutoRunning, true, move |stop, update| {
            let (level, report) = operations::choose_level(tools, &source, stop, update)?;
            let _ = send.send(level);
            Ok(report)
        });
        if let Some(job) = &mut self.job {
            job.auto_level = Some(receive);
        }
    }

    pub fn diagnostics(&mut self, gpu: Option<(String, bool)>) {
        if self.busy() {
            return;
        }
        let tools = self.configured();
        self.start(Key::Diagnostics, true, move |stop, _| {
            operations::diagnostics::run(&tools, gpu, stop)
        });
    }

    pub fn usage(&mut self) {
        if self.busy() || !self.browser.is_loaded() || self.browser.over_limit {
            return;
        }
        let scan = self.browser.usage();
        self.start(Key::UsageTitle, true, move |stop, _| scan(stop));
    }

    pub fn verify_manifest(&mut self, manifest: String, folder: String) {
        if self.busy() || manifest.is_empty() || folder.is_empty() {
            return;
        }
        self.start(Key::VerifyManifest, true, move |stop, _| {
            operations::verify_manifest(manifest.as_ref(), folder.as_ref(), stop)
        });
    }

    pub fn duplicates(&mut self) {
        if self.busy() || !self.has_image() {
            return;
        }
        let tools = self.configured();
        let image = std::path::PathBuf::from(self.field(Field::Image));
        self.start(Key::Duplicates, true, move |stop, _| {
            operations::duplicates::find(&tools, &image, stop)
        });
    }

    pub fn preview_filters(&mut self, export: Option<String>) {
        if self.busy() || self.field(Field::Source).is_empty() {
            return;
        }
        let tools = self.configured();
        let source = std::path::PathBuf::from(self.field(Field::Source));
        self.start(Key::FilterPreview, true, move |stop, _| {
            operations::filters::preview(
                &tools,
                &source,
                export.as_deref().map(std::path::Path::new),
                stop,
            )
        });
    }

    pub fn analyze_source(&mut self) {
        if self.busy() || self.options.recompress || self.field(Field::Source).is_empty() {
            return;
        }
        let source = std::path::PathBuf::from(self.field(Field::Source));
        let target = std::path::PathBuf::from(self.field(Field::Archive));
        self.start(Key::ScanRunning, true, move |stop, _| {
            operations::analyze(&source, &target, stop)
        });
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
        let selection = (extract && self.browser.selected_count() > 0).then(|| {
            (
                self.browser.selection_totals(),
                self.browser.unique_size_job(),
            )
        });
        self.start(Key::RunningInspect, true, move |stop, _| {
            let display = |bytes: Option<u64>| bytes.map_or_else(|| "—".into(), operations::exact);
            let free = if path.as_os_str().is_empty() {
                Err(l
                    .text(if extract {
                        Key::DestinationRequired
                    } else {
                        Key::SpaceChooseArchive
                    })
                    .to_owned())
            } else {
                crate::advanced::destination_space(&path)
                    .map_err(|e| format!("{} ({e})", l.text(Key::SpaceUnavailable)))
            };
            let mut output = String::new();
            let mut add = |key, value: &str| operations::row(&mut output, l.text(key), value);
            if extract {
                add(
                    Key::SpaceFree,
                    &free
                        .as_ref()
                        .map_or_else(Clone::clone, |&bytes| operations::exact(bytes)),
                );
            }
            if extract && tools.options.archive.is_empty() && tools.options.directories_only {
                add(Key::ExtractDirectoriesOnly, &operations::exact(0));
            } else if let Some((totals, unique_size)) = selection {
                let unique = unique_size(stop)?;
                add(Key::BrowserSelected, &totals.paths.to_string());
                add(Key::SpaceLogical, &display(totals.bytes));
                add(Key::SpaceUnique, &display(unique));
                if tools.options.archive.is_empty()
                    && let (Ok(free), Some(bytes)) = (free, unique)
                {
                    let label = if free >= bytes {
                        Key::SpaceSurplus
                    } else {
                        Key::SpaceDeficit
                    };
                    add(label, &operations::exact(free.abs_diff(bytes)));
                }
                add(Key::ScanCaution, l.text(Key::SpaceEstimate));
            } else if extract {
                let size = operations::original_size(&tools, &image, stop)?;
                add(Key::SpaceOriginal, &operations::exact(size));
            } else {
                let bytes = free?;
                output = format!("{}: {}", l.text(Key::SpaceFree), operations::exact(bytes));
            }
            Ok(Report {
                details: extract.then_some(operations::ReportView::Space),
                publication: None,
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
        // Keep the last complete listing and its extraction scope until the
        // replacement succeeds. A rejected reload must not become Extract all.
        let replacing = self.browser.is_loaded() && !self.browser.over_limit;
        self.start(Key::RunningInspect, true, move |stop, _| {
            let browser = operations::browse(&tools, &image, stop)?;
            if replacing && browser.over_limit {
                return Err(locale::message(Key::TreeLimit).to_owned());
            }
            tx.send(browser).map_err(|e| e.to_string())?;
            Ok(Report {
                details: None,
                publication: None,
                output: String::new(),
                partial: false,
            })
        });
    }

    pub fn apply_archive_suggestion(&mut self) -> Option<String> {
        if self.busy() {
            return None;
        }
        let image = self.suggested_archive()?;
        self.automatic_archive = !image.is_empty();
        *self.field_mut(Field::Archive) = image.clone();
        Some(image)
    }
    pub fn suggested_archive(&self) -> Option<String> {
        if self.options.recompress
            || (!self.automatic_archive && !self.field(Field::Archive).is_empty())
        {
            return None;
        }
        let source = std::path::Path::new(self.field(Field::Source));
        let Some(folder) = source.file_name().and_then(|name| name.to_str()) else {
            // A filesystem root has no sibling. Clear any stale suggestion.
            return self.automatic_archive.then(String::new);
        };
        let image = source.with_file_name(format!("{folder}.dwarfs"));
        Some(image.to_str()?.to_owned())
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

#[cfg(test)]
mod tests;
