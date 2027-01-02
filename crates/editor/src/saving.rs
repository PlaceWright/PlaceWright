//! Keeping what was changed in a place: in its project's files, or until the person wants
//! that, in a file of its own that a later opening finds.

use std::fs;
use std::path::{Path, PathBuf};

use placewright_core::{DataModel, InstanceId};
use placewright_native::files::{own_folder, OWN_FOLDER};
use placewright_project::{whole_place, Changed, Files, Opened, Recovered, Source};

use crate::commands::{Edit, History};
use crate::recovering;

/// How long after the last change it is kept for recovery, in seconds, and how long after it
/// is saved: steps made quickly after one another are saved together.
const KEPT_AFTER: f64 = 0.25;
const SAVED_AFTER: f64 = 1.0;

/// Where the changes to a place are kept until they are saved.
fn recovery_file(game: &Path, place: &Path) -> PathBuf {
    let place = &placewright_project::project_file(place);
    let within = game.parent().and_then(|root| place.strip_prefix(root).ok());
    let name = within.unwrap_or(place).to_string_lossy();
    let letter = |letter: char| match letter.is_alphanumeric() || "-_.".contains(letter) {
        true => letter,
        false => '-',
    };
    let name: String = name.chars().map(letter).collect();
    let folder = game.with_file_name(OWN_FOLDER).join("recovery");
    folder.join(format!("{name}.changes"))
}

/// What keeps the changes to one place.
pub(crate) struct Saving {
    files: Files,
    game: PathBuf,
    recovery: PathBuf,
    /// The state the place was in when all of it was last saved, if what is in the files is
    /// that still.
    saved: Option<u64>,
    /// The state that was last kept for recovery.
    kept: Option<u64>,
    /// The state that was last tried to be saved, and why not all of it was.
    tried: Option<u64>,
    refused: Vec<String>,
    /// The state that the person does without.
    given_up: Option<u64>,
    /// The change that was last seen, and when.
    seen: (u64, f64),
}

/// What came of saving.
#[derive(Debug, Default)]
pub struct Saved {
    /// The files that were written or removed.
    pub files: Vec<PathBuf>,
    /// What could not be saved and why, each where that is so since this time.
    pub news: Vec<String>,
    /// What could not be saved and why.
    pub refused: Vec<String>,
}

fn changed(model: &DataModel, history: &History) -> Changed {
    let first = history.first();
    let properties = first.properties(model);
    Changed {
        properties: properties.map(|(id, name, _)| (id, name.clone())).collect(),
        parents: first.parents(model).collect(),
    }
}

impl Saving {
    /// For a place of a project that was just opened.
    pub fn new(game: &Path, place: &Path, opened: &mut Opened) -> Option<Saving> {
        Some(Saving {
            files: Files::new(place, opened)?,
            game: game.to_owned(),
            recovery: recovery_file(game, place),
            saved: Some(0),
            kept: Some(0),
            tried: None,
            refused: Vec::new(),
            given_up: None,
            seen: (0, 0.0),
        })
    }

    /// Where an instance came from.
    pub fn source(&self, id: InstanceId) -> Option<&Source> {
        self.files.source(id)
    }

    pub fn is_saved(&self, history: &History) -> bool {
        self.saved == Some(history.state())
    }

    /// Why what is in the place now is not all in the files, if saving it was tried.
    pub fn refused(&self, history: &History) -> &[String] {
        match self.tried == Some(history.state()) {
            true => &self.refused,
            false => &[],
        }
    }

    /// Whether a save is due: the place was changed, and then left alone for a while. What
    /// was tried is not tried again until something is changed.
    pub fn is_due(&mut self, history: &History, now: f64) -> bool {
        self.rests(history, now, SAVED_AFTER)
            && self.tried != Some(history.state())
            && !self.is_saved(history)
    }

    /// Writes the changes to the project's files.
    pub fn save(&mut self, model: &DataModel, history: &History) -> Saved {
        self.tried = Some(history.state());
        let plan = self.files.plan(model, &changed(model, history));
        let mut refused: Vec<String> = plan.problems.iter().map(ToString::to_string).collect();
        let files = self.files.write(&plan).unwrap_or_else(|why| {
            refused.insert(0, why.to_string());
            // Some of them may be written.
            self.saved = None;
            Vec::new()
        });
        if !files.is_empty() {
            // They hold something else than at the last time.
            self.saved = None;
        }
        if refused.is_empty() {
            self.saved = self.tried;
            self.kept = self.tried;
            refused.extend(self.forget().err());
        } else {
            // What is in the files now is not to be recovered.
            self.kept = None;
        }
        let was = std::mem::replace(&mut self.refused, refused.clone());
        let news = refused.iter().filter(|why| !was.contains(why));
        Saved {
            files,
            news: news.cloned().collect(),
            refused,
        }
    }

    /// Whether the changes are to be kept for recovery.
    pub fn is_to_keep(&mut self, history: &History, now: f64) -> bool {
        self.rests(history, now, KEPT_AFTER) && self.kept != Some(history.state())
    }

    /// Whether the last change is done, for so long, and not to be done without.
    fn rests(&mut self, history: &History, now: f64, time: f64) -> bool {
        if self.seen.0 != history.revision() {
            self.seen = (history.revision(), now);
        }
        !history.is_open() && now - self.seen.1 >= time && self.given_up != Some(history.state())
    }

    /// Keeps the changes in a file of their own, where the next opening finds them if they
    /// are never saved.
    pub fn keep(&mut self, model: &DataModel, history: &History) -> Result<(), String> {
        self.kept = Some(history.state());
        if self.is_saved(history) {
            return self.forget();
        }
        let plan = self.files.plan(model, &changed(model, history));
        if self.files.is_written(&plan) {
            // The changes come to nothing.
            self.saved = self.kept;
            return self.forget();
        }
        // What no file can take is in none that saving would write.
        let place = match plan.problems.is_empty() {
            true => None,
            false => Some(whole_place(model)?),
        };
        own_folder(self.game.parent().unwrap_or(Path::new("")))?;
        let kept = self.files.keep(&plan, place.as_deref(), &self.recovery);
        kept.map_err(|why| why.to_string())
    }

    /// Takes away what was kept.
    fn forget(&mut self) -> Result<(), String> {
        remove(&self.recovery)
    }

    /// Does without the changes: they are not kept, nor saved by themselves.
    pub fn give_up(&mut self, history: &History) -> Result<(), String> {
        self.given_up = Some(history.state());
        self.forget()
    }
}

fn remove(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("cannot take away {}: {why}", file.display()))
        }
        _ => Ok(()),
    }
}

/// Changes to a place that were never saved, as after a crash.
pub struct Unsaved {
    file: PathBuf,
    changes: Recovered,
}

impl Unsaved {
    /// What was kept of a place the last time, if it was not saved.
    pub fn of(game: &Path, place: &Path) -> Result<Option<Unsaved>, String> {
        let file = recovery_file(game, place);
        let changes = Recovered::read(&file).map_err(|why| why.to_string())?;
        Ok(changes.map(|changes| Unsaved { file, changes }))
    }

    /// The files it would change.
    pub fn files(&self) -> Vec<&Path> {
        self.changes.files().collect()
    }

    /// Whether there are changes that the files could not take. They are
    /// [put into](Self::put_into) the place once it is open.
    pub fn has_more(&self) -> bool {
        self.changes.place().is_some()
    }

    /// Writes the changes to the files. None is written if one of them was changed since.
    pub fn save(&self) -> Result<(), String> {
        self.changes.write().map_err(|why| why.to_string())?;
        match self.has_more() {
            // It is there until they are kept anew.
            true => Ok(()),
            false => self.forget(),
        }
    }

    /// Makes the changes that the files could not take. Gives what could not be made.
    pub fn put_into(&self, edit: &mut Edit<'_>) -> Result<Vec<String>, String> {
        let place = self.changes.place();
        place.map_or(Ok(Vec::new()), |place| recovering::make_as(edit, place))
    }

    /// Takes the changes away.
    pub fn forget(&self) -> Result<(), String> {
        remove(&self.file)
    }
}
