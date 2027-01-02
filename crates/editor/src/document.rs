//! The place that is open, and how it is opened.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use placewright_core::{DataModel, InstanceId};
use placewright_native::loose::{mesh_unions, Around};
use placewright_place::{SkipReason, Unions};
pub use placewright_project::name_of;
use placewright_project::{Alone, Form, Source};

use crate::commands::{Edit, History};

/// The file that says what a whole game is.
const GAME: &str = "placewright.toml";

/// Why a place file is not changed here.
const IN_A_FILE: &str = "This place is a file, and its world is changed in Studio. To change \
                         it here, make a folder of it: placewright-cli import";

/// A place that is open.
pub struct Document {
    path: PathBuf,
    name: String,
    model: DataModel,
    /// Another for every opening, so that what is kept of one is not taken for another's.
    serial: u64,
    history: History,
    /// Why it can only be looked at, if it can.
    only_looked_at: Option<String>,
    /// What its unions were made into.
    unions: Arc<Unions>,
    /// Where each instance came from, for a project.
    sources: HashMap<InstanceId, Source>,
    /// What the game it is of has for it. `None` for a tree that no file was opened for.
    alone: Option<Alone>,
}

impl Document {
    /// A place that can be changed.
    pub fn new(path: PathBuf, model: DataModel) -> Document {
        static OPENED: AtomicU64 = AtomicU64::new(1);
        Document {
            name: name_of(&path),
            path,
            model,
            serial: OPENED.fetch_add(1, Ordering::Relaxed),
            history: History::default(),
            only_looked_at: None,
            unions: Arc::default(),
            sources: HashMap::new(),
            alone: None,
        }
    }

    /// The place file or the project folder it was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> String {
        self.name.clone()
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

    /// What is beside it, for who reads its assets.
    pub(crate) fn around(&self) -> Option<Around> {
        let alone = self.alone.clone()?;
        Some(Around {
            name: alone.name,
            assets: alone.assets,
            game: alone.game,
        })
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

    pub(crate) fn start_over(&mut self) {
        self.history.start_over(&mut self.model);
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

/// Opens a place, with a warning for each thing in it that is left out: a place file, a
/// project folder, or the first place of a game by its `placewright.toml`. This is the one
/// way in, whatever a place is kept as.
pub fn open(path: &Path) -> Result<(Document, Vec<String>), String> {
    if path.file_name().is_some_and(|name| name == GAME) {
        return open(&first_place(path)?);
    }
    let classes = Rc::new(placewright_classdata::class_db());
    let alone = placewright_project::alone(path);
    let mut opened = alone.open(&classes).map_err(|why| why.to_string())?;
    let unions = mesh_unions(&mut opened.model, &alone.assets);
    let mut warnings: Vec<String> = opened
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
    warnings.extend(opened.warnings.iter().map(ToString::to_string));
    let boxes = unions.boxes.iter();
    warnings.extend(boxes.map(|(name, why)| format!("{name} is shown as its box: {why}")));
    let mut document = Document::new(path.to_owned(), opened.model);
    if opened.form != Form::Project {
        document.only_looked_at = Some(IN_A_FILE.to_owned());
    }
    document.sources = opened.sources;
    document.alone = Some(alone);
    document.unions = Arc::new(unions);
    Ok((document, warnings))
}

/// The place a game begins in, or its first.
fn first_place(game: &Path) -> Result<PathBuf, String> {
    let said = |why: String| format!("{}: {why}", game.display());
    let text = std::fs::read_to_string(game).map_err(|why| said(why.to_string()))?;
    let document: toml_edit::DocumentMut = text.parse().map_err(|why| said(format!("{why}")))?;
    let places = document
        .get("places")
        .and_then(|all| all.as_array_of_tables());
    let places: Vec<_> = places.into_iter().flatten().collect();
    let starts = |place: &&&toml_edit::Table| {
        place.get("start").and_then(toml_edit::Item::as_bool) == Some(true)
    };
    let first = places.iter().find(starts).or(places.first());
    let file = first.and_then(|place| place.get("file")?.as_str());
    let file = file.ok_or_else(|| said("it lists no place".to_owned()))?;
    Ok(game.parent().unwrap_or(Path::new("")).join(file))
}
