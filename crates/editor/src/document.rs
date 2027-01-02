//! The place that is open, and how it is opened.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use placewright_core::{DataModel, InstanceId};
use placewright_place::{SkipReason, Unions};

use crate::commands::{Edit, History};

/// The ending of a file that says how a place's folders map to its tree.
const PROJECT: &str = ".project.json";

/// Why a place file is not changed here.
const IN_A_FILE: &str = "This place is a file, and its world is changed in Studio. To change \
                         it here, make a folder of it: placewright-cli import";

/// A place that is open.
pub struct Document {
    path: PathBuf,
    model: DataModel,
    /// Another for every opening, so that what is kept of one is not taken for another's.
    serial: u64,
    history: History,
    /// Why it can only be looked at, if it can.
    only_looked_at: Option<String>,
    /// What its unions were made into.
    unions: Arc<Unions>,
}

impl Document {
    /// A place that can be changed.
    pub fn new(path: PathBuf, model: DataModel) -> Document {
        static OPENED: AtomicU64 = AtomicU64::new(1);
        Document {
            path,
            model,
            serial: OPENED.fetch_add(1, Ordering::Relaxed),
            history: History::default(),
            only_looked_at: None,
            unions: Arc::default(),
        }
    }

    /// The file it was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> String {
        name_of(&self.path)
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Its tree, to read. It is changed by [`State::edit`](crate::State::edit).
    pub fn model(&self) -> &DataModel {
        &self.model
    }

    /// Its tree for what draws it, which keeps what it works out in it.
    pub(crate) fn drawn(&mut self) -> &mut DataModel {
        &mut self.model
    }

    /// What was done to it.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Another whenever something in it was changed.
    pub fn revision(&self) -> u64 {
        self.history.revision()
    }

    /// Why it can only be looked at, if it can.
    pub fn only_looked_at(&self) -> Option<&str> {
        self.only_looked_at.as_deref()
    }

    pub(crate) fn unions(&self) -> &Arc<Unions> {
        &self.unions
    }

    /// Where the files of its assets are.
    pub(crate) fn assets(&self) -> PathBuf {
        placewright_native::loose::folder(&self.path)
    }

    pub(crate) fn begin(&mut self, name: &str, selected: &[InstanceId]) {
        self.history.begin(name, selected);
    }

    pub(crate) fn finish(&mut self) -> bool {
        self.history.finish()
    }

    pub(crate) fn cancel(&mut self) -> Option<Vec<InstanceId>> {
        self.history.cancel(&mut self.model)
    }

    pub(crate) fn edit<R>(
        &mut self,
        does: impl FnOnce(&mut Edit<'_>) -> Result<R, String>,
    ) -> Result<R, String> {
        self.history.edit(&mut self.model, does)
    }

    pub(crate) fn undo(&mut self, selected: &[InstanceId]) -> Option<(String, Vec<InstanceId>)> {
        self.history.undo(&mut self.model, selected)
    }

    pub(crate) fn redo(&mut self) -> Option<(String, Vec<InstanceId>)> {
        self.history.redo(&mut self.model)
    }
}

/// What a place is called: its file's name without the ending, or its folder's where the
/// file's says nothing.
pub fn name_of(path: &Path) -> String {
    let file = path.file_name().unwrap_or(path.as_os_str());
    let file = file.to_string_lossy();
    let named = match file.strip_suffix(PROJECT) {
        Some("default") => path.parent().and_then(Path::file_name),
        Some(name) => return name.to_owned(),
        None => path.file_stem(),
    };
    named.map_or_else(|| file.into_owned(), |n| n.to_string_lossy().into_owned())
}

/// Opens a place, with a warning for each thing in it that is left out: a place file, or a
/// folder by its project file. This is the one way in, whatever a place is kept as.
pub fn open(path: &Path) -> Result<(Document, Vec<String>), String> {
    let is_project = |path: &Path| path.to_string_lossy().ends_with(PROJECT);
    if path.is_dir() || is_project(path) {
        return open_folder(path);
    }
    open_file(path)
}

fn open_folder(path: &Path) -> Result<(Document, Vec<String>), String> {
    let classes = Rc::new(placewright_classdata::class_db());
    let project = placewright_project::read(path).map_err(|problem| problem.to_string())?;
    let loaded = project
        .into_place(&classes)
        .map_err(|problem| problem.to_string())?;
    let file = match path.is_dir() {
        true => path.join(format!("default{PROJECT}")),
        false => path.to_owned(),
    };
    let mut warnings: Vec<String> = loaded.warnings.iter().map(ToString::to_string).collect();
    let mut document = Document::new(file, loaded.model);
    let assets = document.assets();
    let unions = placewright_native::loose::unions(&mut document.model, &assets);
    warnings.extend(boxes(&unions));
    document.unions = Arc::new(unions);
    Ok((document, warnings))
}

fn open_file(path: &Path) -> Result<(Document, Vec<String>), String> {
    let classes = Rc::new(placewright_classdata::class_db());
    let (model, report, unions) = placewright_native::loose::open(path, &classes)?;
    let mut warnings: Vec<String> = report
        .skipped
        .iter()
        .map(|skipped| {
            let why = match skipped.reason {
                SkipReason::NotAService => "it is not a service",
                SkipReason::UnknownClass => "its class is not known",
            };
            format!("[{}] {} is left out: {why}", skipped.class, skipped.name)
        })
        .collect();
    warnings.extend(boxes(&unions));
    let mut document = Document::new(path.to_owned(), model);
    document.only_looked_at = Some(IN_A_FILE.to_owned());
    document.unions = Arc::new(unions);
    Ok((document, warnings))
}

fn boxes(unions: &Unions) -> impl Iterator<Item = String> + '_ {
    let boxes = unions.boxes.iter();
    boxes.map(|(name, why)| format!("{name} is shown as its box: {why}"))
}
