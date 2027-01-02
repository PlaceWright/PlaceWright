//! Making a project of what was opened and is none: what is asked first, and what is then
//! done. What can be made of what, and the files, are [`placewright_project::game`]'s.

use std::path::{Path, PathBuf};

use placewright_project::game::{self, Given, Way};
use placewright_project::{alone, name_of};

/// What a project is to be made of, and how as it is chosen so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Making {
    /// Of a place file, in a folder of its own.
    Import {
        file: PathBuf,
        to: PathBuf,
        /// The assets beside the file, and whether they are copied too.
        assets: Option<(PathBuf, bool)>,
    },
    /// Of a Rojo project, in one of these ways.
    Round {
        project: PathBuf,
        ways: Vec<Way>,
        chosen: usize,
    },
    /// Of a Rojo project that is in a game's folder, as one more place of that game.
    Add { game: PathBuf, project: PathBuf },
    /// Of nothing, in a folder once one is chosen.
    New { to: Option<PathBuf> },
}

/// A project that was made, or had a place added.
pub(crate) struct Made {
    pub game: PathBuf,
    pub place: PathBuf,
    /// What to tell the person.
    pub notes: Vec<String>,
}

/// What opening a path comes to.
pub(crate) enum Opens {
    Place { game: PathBuf, place: PathBuf },
    Asks(Making),
}

/// What opening a path comes to, or why it cannot be opened.
pub(crate) fn opens(path: &Path) -> Result<Opens, String> {
    let given = game::look_at(path).map_err(|why| why.to_string())?;
    Ok(Opens::Asks(match given {
        Given::Game { game, place } => return Ok(Opens::Place { game, place }),
        Given::PlaceFile(file) => {
            let assets = alone(&file).assets;
            Making::Import {
                to: free(file.parent().unwrap_or(Path::new("")), &name_of(&file)),
                assets: assets.is_dir().then_some((assets, true)),
                file,
            }
        }
        Given::Unlisted { game, project } => Making::Add { game, project },
        Given::Project(project) => Making::Round {
            ways: game::ways(&project),
            project,
            chosen: 0,
        },
        Given::Folder { empty: true } => Making::New {
            to: Some(path.to_owned()),
        },
        Given::Folder { empty: false } => {
            let folder = path.display();
            return Err(format!(
                "{folder} has no project in it. A new one can be made in an empty folder"
            ));
        }
    }))
}

pub(crate) fn folder_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// A folder of this name that is not there yet.
fn free(within: &Path, name: &str) -> PathBuf {
    let mut names = (1..).map(|n| match n {
        1 => name.to_owned(),
        n => format!("{name} {n}"),
    });
    let free = names.find_map(|name| {
        let path = within.join(name);
        (!path.exists()).then_some(path)
    });
    free.unwrap_or_else(|| within.join(name))
}

fn is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|mut all| all.next().is_none())
}

impl Making {
    /// The name of what a project is made of.
    pub fn name(&self) -> String {
        match self {
            Making::Import { file: of, .. }
            | Making::Round { project: of, .. }
            | Making::Add { project: of, .. } => name_of(of),
            Making::New { to } => to.as_deref().map_or_else(String::new, folder_name),
        }
    }

    /// Hears of the folder that was chosen for it. One that has something in it has the
    /// project in a folder of its own there.
    pub fn choose_folder(&mut self, folder: PathBuf) {
        let name = self.name();
        match self {
            Making::Import { to, .. } => {
                *to = match is_empty(&folder) {
                    true => folder,
                    false => free(&folder, &name),
                };
            }
            Making::New { to } => {
                *to = Some(match is_empty(&folder) {
                    true => folder,
                    false => free(&folder, "New project"),
                });
            }
            Making::Round { .. } | Making::Add { .. } => {}
        }
    }

    /// Whether all there is to choose was chosen.
    pub fn is_ready(&self) -> bool {
        *self != Making::New { to: None }
    }

    pub(crate) fn make(&self) -> Result<Made, String> {
        let classes = placewright_classdata::class_db();
        let made = |game: PathBuf, notes| {
            let place = game::start_place(&game)?;
            Ok(Made { game, place, notes })
        };
        let done = match self {
            Making::Import { file, to, assets } => {
                let assets = assets.as_ref().filter(|(_, with)| *with);
                let assets = assets.map(|(folder, _)| folder.as_path());
                game::import(file, assets, to, &classes).and_then(|it| made(it.game, it.notes))
            }
            Making::New { to } => {
                let to = to.as_ref().ok_or("No folder was chosen")?;
                game::begin(to, &classes).and_then(|it| made(it.game, it.notes))
            }
            Making::Round { ways, chosen, .. } => {
                let way = ways.get(*chosen).ok_or("No way was chosen")?;
                way.make(&way.name())
                    .and_then(|game| made(game, Vec::new()))
            }
            Making::Add { game, project } => game::add(game, project).map(|()| Made {
                game: game.clone(),
                place: project.clone(),
                notes: Vec::new(),
            }),
        };
        done.map_err(|why| why.to_string())
    }
}
