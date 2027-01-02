//! The project whose stories are shown: how its place is opened, and the files it shows.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use placewright_core::DataModel;
use placewright_native::loose;
use placewright_pack::{Loader, MemoryFetch, Side};
use placewright_project::Alone;
use placewright_roles::BUILD_ID;

/// How many folders deep the assets folder is looked through for changes.
const DEEP: usize = 8;

/// A place, and where in it stories are looked for.
#[derive(Clone, Debug)]
pub struct Project {
    pub alone: Alone,
    /// The names that lead from the game to what is searched: none for the whole of it.
    pub root: Vec<String>,
}

/// A place's tree, and what was said of it.
pub(crate) struct Opened {
    pub model: DataModel,
    pub warnings: Vec<String>,
    /// Every file and folder it was read from.
    pub files: BTreeSet<PathBuf>,
}

impl Project {
    pub(crate) fn open(&self) -> Result<Opened, String> {
        let classes = Rc::new(placewright_classdata::class_db());
        let opened = self.alone.open(&classes);
        let mut opened = opened.map_err(|why| why.to_string())?;
        loose::mesh_unions(&mut opened.model, &self.alone.assets);
        Ok(Opened {
            warnings: opened.warnings.iter().map(ToString::to_string).collect(),
            model: opened.model,
            files: opened.files,
        })
    }

    /// The files of the assets folder, and its folders.
    pub(crate) fn assets(&self) -> BTreeSet<PathBuf> {
        let mut found = BTreeSet::new();
        look(&self.alone.assets, DEEP, &mut found);
        found
    }

    /// Whether a file is of those that [what stories show](Content) is made from, and not of
    /// what they do: an asset, or a place or a model, which may have a union in it.
    pub(crate) fn shows(&self, file: &Path) -> bool {
        let ending = file.extension().and_then(|ending| ending.to_str());
        file.starts_with(&self.alone.assets)
            || ending.is_some_and(|ending| ending.starts_with("rbx"))
    }

    /// Everything a story may show beside what is in the place.
    fn pack(&self) -> Result<MemoryFetch, String> {
        let alone = &self.alone;
        placewright_assets::built_in_files(BUILD_ID, Side::Client, |builder| {
            let classes = Rc::new(placewright_classdata::class_db());
            let may = alone.may_hold_unions().map_err(|why| why.to_string())?;
            let unions = match may {
                true => {
                    let opened = alone.open(&classes);
                    let mut opened = opened.map_err(|why| why.to_string())?;
                    loose::mesh_unions(&mut opened.model, &alone.assets)
                }
                false => Default::default(),
            };
            let around = loose::Around {
                name: alone.name.clone(),
                assets: alone.assets.clone(),
                game: alone.game.clone(),
            };
            loose::add_place(builder, &around, &unions)
        })
    }
}

fn look(folder: &Path, deep: usize, found: &mut BTreeSet<PathBuf>) {
    found.insert(folder.to_owned());
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && deep > 0 => look(&entry.path(), deep - 1, found),
            _ => drop(found.insert(entry.path())),
        }
    }
}

/// The images, fonts and meshes that stories show, which are read on a thread.
pub(crate) enum Content {
    Coming(Receiver<Result<MemoryFetch, String>>),
    Here(MemoryFetch),
    /// It could not be read, which was said.
    Failed,
}

impl Content {
    pub fn read(project: &Project) -> Content {
        let (send, coming) = mpsc::channel();
        let project = project.clone();
        // The window may be gone by the time it is read.
        let read = move || drop(send.send(project.pack()));
        let thread = std::thread::Builder::new().name("content".to_owned());
        match thread.spawn(read) {
            Ok(_) => Content::Coming(coming),
            Err(_) => Content::Failed,
        }
    }

    /// Takes it once it has come. An error is told once.
    pub fn poll(&mut self) -> Result<(), String> {
        let Content::Coming(coming) = self else {
            return Ok(());
        };
        let came = match coming.try_recv() {
            Err(TryRecvError::Empty) => return Ok(()),
            Ok(came) => came,
            Err(TryRecvError::Disconnected) => Err("its thread stopped".to_owned()),
        };
        let (now, said) = match came {
            Ok(files) => (Content::Here(files), Ok(())),
            Err(why) => {
                let words = format!("the project's images cannot be read: {why}");
                (Content::Failed, Err(words))
            }
        };
        *self = now;
        said
    }

    pub fn is_coming(&self) -> bool {
        matches!(self, Content::Coming(_))
    }

    pub fn loader(&self) -> Option<Loader> {
        match self {
            Content::Here(files) => Some(placewright_assets::built_in_over(
                BUILD_ID,
                Side::Client,
                files.clone(),
            )),
            _ => None,
        }
    }
}
