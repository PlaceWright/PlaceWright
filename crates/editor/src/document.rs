//! The place that is open, and how it is opened.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use placewright_core::{DataModel, InstanceId};
use placewright_native::loose::{mesh_unions, Around};
use placewright_place::{SkipReason, Unions};
use placewright_project::game::{game_name, start_place};
pub use placewright_project::name_of;
use placewright_project::{Alone, Form, Source};

use crate::commands::{Edit, History};
use crate::owners::{within, Owner, Owners};
use crate::saving::{Saved, Saving};

/// The file that says what a whole game is.
const GAME: &str = "placewright.toml";

/// Why a place file is not changed here.
const IN_A_FILE: &str = "This place is a file by itself, which is only looked at. Import it to \
                         change it";

/// The same of one that a project lists.
const IN_A_PROJECT: &str = "This place is a file, and its world is changed in Studio. Bring it \
                            into the project to change it here";

/// A place that is open.
pub struct Document {
    path: PathBuf,
    name: String,
    title: String,
    model: DataModel,
    /// Another for every opening, so that what is kept of one is not taken for another's.
    serial: u64,
    history: History,
    /// Why it can only be looked at, if it can.
    only_looked_at: Option<String>,
    /// What its unions were made into.
    unions: Arc<Unions>,
    /// What keeps its changes, for a place of a project.
    saving: Option<Saving>,
    /// What the game it is of has for it. `None` for a tree that no file was opened for.
    alone: Option<Alone>,
    /// The file of the project it is open as a part of.
    game: Option<PathBuf>,
    /// Whether it is kept as a place file.
    is_file: bool,
    owners: Owners,
    /// Whether what code has is changed here too, as where changes are put back.
    changes_code: bool,
    /// Counts what was changed in it from outside, as a running game does, and of that what
    /// may have another name.
    outside: u64,
    outside_names: u64,
}

impl Document {
    /// A place that can be changed.
    pub fn new(path: PathBuf, model: DataModel) -> Document {
        static OPENED: AtomicU64 = AtomicU64::new(1);
        let name = name_of(&path);
        Document {
            title: name.clone(),
            name,
            path,
            model,
            serial: OPENED.fetch_add(1, Ordering::Relaxed),
            history: History::default(),
            only_looked_at: None,
            unions: Arc::default(),
            saving: None,
            alone: None,
            game: None,
            is_file: false,
            owners: Owners::default(),
            changes_code: false,
            outside: 0,
            outside_names: 0,
        }
    }

    /// The tree of this place as it is played, which starts with nothing in it. It is drawn
    /// with what this one has beside it, and never saved.
    pub(crate) fn played(&self, model: DataModel) -> Document {
        let mut played = Document::new(self.path.clone(), model);
        played.title.clone_from(&self.title);
        played.unions = Arc::clone(&self.unions);
        played.alone.clone_from(&self.alone);
        played.game.clone_from(&self.game);
        played
    }

    /// Where an instance came from, if a file has it.
    pub fn source(&self, id: InstanceId) -> Option<&Source> {
        match &self.saving {
            Some(saving) => saving.source(id),
            None => self.owners.sources.get(&id),
        }
    }

    /// Who changes an instance, and in which file it is.
    pub fn owner(&self, id: InstanceId) -> Owner {
        self.owners.of(&self.model, id, |id| self.source(id))
    }

    /// Whether what an instance has is code, which is changed in its file. What is new here is
    /// not yet.
    pub fn is_code(&self, id: InstanceId) -> bool {
        self.source(id).is_some() && matches!(self.owner(id), Owner::Code(_))
    }

    /// What a file is called within the project.
    pub fn file_name(&self, file: &Path) -> String {
        let root = self.game.as_deref().and_then(Path::parent);
        within(file, root.or(self.path.parent()))
    }

    /// What the game it is of has for it. `None` for a tree that no file was opened for.
    pub(crate) fn alone(&self) -> Option<&Alone> {
        self.alone.as_ref()
    }

    /// Hears that its tree was changed other than by an edit, and whether anything may have
    /// another name.
    pub(crate) fn changed_outside(&mut self, names: bool) {
        self.outside += 1;
        self.outside_names += u64::from(names);
    }

    /// Another whenever anything in it may have another name.
    pub fn names(&self) -> u64 {
        self.history.names() + self.outside_names
    }

    /// Has code be changed here too, or no more.
    pub(crate) fn change_code(&mut self, does: bool) {
        self.changes_code = does;
    }

    /// The place file or the project folder it was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> String {
        self.name.clone()
    }

    /// The name of its project, and its own where that is another.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The `placewright.toml` of the project it is open as a part of, if it is of one.
    pub fn game(&self) -> Option<&Path> {
        self.game.as_deref()
    }

    /// Whether it is a place file of a project, which can have it as a folder.
    pub fn can_be_brought_in(&self) -> bool {
        self.is_file && self.game.is_some()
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
        self.history.revision() + self.outside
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

    /// Whether all that was changed is in its files. True for one that is not saved at all.
    pub fn is_saved(&self) -> bool {
        let saving = self.saving.as_ref();
        saving.is_none_or(|saving| saving.is_saved(&self.history))
    }

    /// Whether its changes can be saved, as those of a place of a project can.
    pub fn can_be_saved(&self) -> bool {
        self.saving.is_some()
    }

    /// Writes its changes to its files.
    pub(crate) fn save(&mut self) -> Saved {
        match &mut self.saving {
            Some(saving) => saving.save(&self.model, &self.history),
            None => Saved::default(),
        }
    }

    /// Why not all that is in it now is in its files, if saving it was tried: each by
    /// instance, file and what to do.
    pub fn refused(&self) -> &[String] {
        let saving = self.saving.as_ref();
        saving.map_or(&[], |saving| saving.refused(&self.history))
    }

    /// Saves it if that is due and `auto` is on, and until then keeps its changes for the next
    /// time if it is never saved.
    pub(crate) fn save_if_due(&mut self, auto: bool, now: f64) -> Option<Saved> {
        let saving = self.saving.as_mut()?;
        if auto && saving.is_due(&self.history, now) {
            return Some(saving.save(&self.model, &self.history));
        }
        if saving.is_to_keep(&self.history, now) {
            let kept = saving.keep(&self.model, &self.history);
            return kept.err().map(|why| Saved {
                news: vec![why],
                ..Saved::default()
            });
        }
        None
    }

    /// Lets go of what was kept of changes that are not wanted, and keeps them no more.
    pub(crate) fn forget_changes(&mut self) {
        if let Some(saving) = &mut self.saving {
            // It is found at the next opening, and asked about.
            let _ = saving.give_up(&self.history);
        }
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
        if self.changes_code {
            return self.history.edit(&mut self.model, does);
        }
        let (owners, saving) = (&self.owners, self.saving.as_ref());
        let source = |id| match saving {
            Some(saving) => saving.source(id),
            None => owners.sources.get(&id),
        };
        let root = self.game.as_deref().and_then(Path::parent);
        self.history.edit(&mut self.model, |edit| {
            let done = does(edit)?;
            // Where a script is and what it is called is changed here: its file goes along.
            let changed = edit
                .changed_properties()
                .filter(|(_, name)| *name != "Name");
            for (id, _) in changed.filter(|(id, _)| source(*id).is_some()) {
                if let Owner::Code(Some(file)) = owners.of(edit.model(), id, source) {
                    let name = edit.model().name(id).unwrap_or_default();
                    let file = within(&file, root);
                    return Err(format!("{name} is code, which is changed in {file}"));
                }
            }
            Ok(done)
        })
    }

    pub(crate) fn undo(&mut self, selected: &[InstanceId]) -> Option<(String, Vec<InstanceId>)> {
        self.history.undo(&mut self.model, selected)
    }

    pub(crate) fn redo(&mut self) -> Option<(String, Vec<InstanceId>)> {
        self.history.redo(&mut self.model)
    }
}

/// Opens a place, with a warning for each thing in it that is left out: a place file, a
/// project folder, or the first place of a game by its `placewright.toml` or its folder. This
/// is the one way in, whatever a place is kept as. `game` is the file of the project it is
/// opened as a part of, and only then can it be saved.
pub fn open(path: &Path, game: Option<&Path>) -> Result<(Document, Vec<String>), String> {
    let own = match path.file_name() {
        Some(name) if name == GAME => path.to_owned(),
        _ => path.join(GAME),
    };
    if own.is_file() {
        let place = start_place(&own).map_err(|why| why.to_string())?;
        // One in the same folder is named by its file, or this would go round.
        let place = placewright_project::project_file(&place);
        return open(&place, game);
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
    let mut document = Document::new(
        path.to_owned(),
        std::mem::replace(&mut opened.model, DataModel::new(classes)),
    );
    if let Some(game) = game.map(game_name).filter(|game| *game != document.name) {
        document.title = format!("{game}: {}", document.name);
    }
    document.game = game.map(Path::to_owned);
    document.is_file = opened.form != Form::Project;
    document.only_looked_at = match (document.is_file, &alone.world, game) {
        (true, _, None) => Some(IN_A_FILE.to_owned()),
        (true, _, Some(_)) => Some(IN_A_PROJECT.to_owned()),
        (false, Some(world), _) => Some(format!(
            "The world of this place is in a place file, {}, and is changed in Studio",
            world.display()
        )),
        (false, None, _) => None,
    };
    let file = |path: &Path| Rc::from(placewright_project::whole(path));
    document.owners.place_file = document.is_file.then(|| file(path));
    document.owners.world = alone.world.as_deref().map(file);
    document.owners.find_code(&document.model, &opened.sources);
    if let Some(game) = game.filter(|_| document.only_looked_at.is_none()) {
        document.saving = Saving::new(game, path, &mut opened);
    }
    document.owners.sources = opened.sources;
    document.alone = Some(alone);
    document.unions = Arc::new(unions);
    Ok((document, warnings))
}
