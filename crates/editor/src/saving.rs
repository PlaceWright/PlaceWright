//! Keeping what was changed in a place: in its project's files, or until the person wants
//! that, in a file of its own that a later opening finds.

use std::fs;
use std::path::{Path, PathBuf};

use placewright_core::DataModel;
use placewright_project::{Changed, Files, Opened, Recovered};

use crate::commands::History;

/// How long after the last change it is kept for recovery, in seconds, and how long after it
/// is saved: steps made quickly after one another are saved together.
const KEPT_AFTER: f64 = 0.25;
const SAVED_AFTER: f64 = 1.0;

/// The folder in a project for what the editor keeps there. It is of one computer, and is
/// left out of git.
const OURS: &str = ".placewright";

/// The folder of the editor's own in the project of this `placewright.toml`.
pub(crate) fn own_folder(game: &Path) -> Result<PathBuf, String> {
    let folder = game.with_file_name(OURS);
    let ignore = folder.join(".gitignore");
    if !ignore.exists() {
        fs::create_dir_all(&folder)
            .and_then(|()| fs::write(&ignore, "*\n"))
            .map_err(|why| format!("cannot make {}: {why}", folder.display()))?;
    }
    Ok(folder)
}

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
    let folder = game.with_file_name(OURS).join("recovery");
    folder.join(format!("{name}.changes"))
}

/// What keeps the changes to one place.
pub(crate) struct Saving {
    files: Files,
    game: PathBuf,
    recovery: PathBuf,
    /// The states the place was in when it was last saved, kept for recovery and tried to be.
    saved: u64,
    kept: u64,
    tried: Option<u64>,
    /// The change that was last seen, and when.
    seen: (u64, f64),
    /// What could not be saved, as it was last told.
    told: Vec<String>,
}

/// What came of saving.
#[derive(Debug, Default)]
pub struct Saved {
    /// The files that were written or removed.
    pub files: Vec<PathBuf>,
    /// What could not be saved, where that is another than the last time.
    pub problems: Vec<String>,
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
            saved: 0,
            kept: 0,
            tried: None,
            seen: (0, 0.0),
            told: Vec::new(),
        })
    }

    pub fn is_saved(&self, history: &History) -> bool {
        self.saved == history.state()
    }

    /// Whether a save is due: the place was changed, and then left alone for a while.
    pub fn is_due(&mut self, history: &History, now: f64) -> bool {
        self.look(history, now);
        !history.is_open()
            && now - self.seen.1 >= SAVED_AFTER
            && self.tried != Some(history.state())
            && !self.is_saved(history)
    }

    /// Writes the changes to the project's files.
    pub fn save(&mut self, model: &DataModel, history: &History) -> Result<Saved, String> {
        self.tried = Some(history.state());
        let plan = self.files.plan(model, &changed(model, history));
        let files = self.files.write(&plan).map_err(|why| why.to_string())?;
        let problems: Vec<String> = plan.problems.iter().map(ToString::to_string).collect();
        let is_new = self.told != problems;
        self.told.clone_from(&problems);
        // With all of it in the files, there is nothing to recover.
        self.saved = history.state();
        self.kept = self.saved;
        self.forget()?;
        Ok(Saved {
            files,
            problems: if is_new { problems } else { Vec::new() },
        })
    }

    /// Whether the changes are to be kept for recovery.
    pub fn is_to_keep(&mut self, history: &History, now: f64) -> bool {
        self.look(history, now);
        !history.is_open() && now - self.seen.1 >= KEPT_AFTER && self.kept != history.state()
    }

    /// Notes when the last change was made.
    fn look(&mut self, history: &History, now: f64) {
        if self.seen.0 != history.revision() {
            self.seen = (history.revision(), now);
        }
    }

    /// Keeps the changes in a file of their own, where the next opening finds them if they
    /// are never saved.
    pub fn keep(&mut self, model: &DataModel, history: &History) -> Result<(), String> {
        self.kept = history.state();
        if self.is_saved(history) {
            return self.forget();
        }
        let plan = self.files.plan(model, &changed(model, history));
        own_folder(&self.game)?;
        let kept = self.files.keep(&plan, &self.recovery);
        kept.map_err(|why| why.to_string())
    }

    /// Takes away what was kept.
    pub fn forget(&mut self) -> Result<(), String> {
        remove(&self.recovery)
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

    /// Writes the changes to the files. None is written if one of them was changed since.
    pub fn save(&self) -> Result<(), String> {
        self.changes.write().map_err(|why| why.to_string())?;
        self.forget()
    }

    /// Takes the changes away.
    pub fn forget(&self) -> Result<(), String> {
        remove(&self.file)
    }
}
