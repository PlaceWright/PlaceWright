//! Reads a project folder in Rojo's format into the tree a place file loads as, knows for
//! each instance which files it came from and where in them, and writes: a whole tree as a
//! new folder ([`Folder`]), a change back to the file it came from ([`Changes`]), or a
//! project as one place file ([`Project::write_place`]).
//!
//! [`read`] follows a `.project.json` file through its `$path`s, its folders and the
//! projects in it. [`Project::into_place`] turns what it found into the tree, by the
//! place loader's own conversion, so nothing after that knows it was not a place file.
//! [`open()`] opens a place of any kind, a place file or a project.
//!
//! The reader is our own, made from Rojo's public documentation and from what Rojo is seen
//! to build. Where the two differ it does what Rojo does.

mod json;
mod luau;
mod open;
mod over;
mod problem;
mod reader;
mod rules;
mod source;
mod values;
mod writer;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_place::{load_dom, load_dom_model, SkipReason};
use rbx_dom_weak::WeakDom;
use rbx_types::Ref;

pub use open::{
    alone, is_project, name_of, open, open_over, project_file, Alone, Form, Opened, StatedId,
};
pub use problem::Problem;
pub use source::{Origin, Place, Source, Step};
pub use writer::{Changes, Folder, Options, LOOSE_PARTS};

/// A project folder, read.
pub struct Project {
    /// Its name: what its file says, or what the file or its folder is called.
    pub name: String,
    /// Its instances as the files state them, before they are converted.
    pub dom: WeakDom,
    /// The instance the project's `tree` describes: for a place, the `DataModel`.
    pub root: Ref,
    /// Where each instance came from.
    pub sources: HashMap<Ref, Source>,
    /// What does not stop the project from being read and may not be as it was meant.
    pub warnings: Vec<Problem>,
    /// Every file and folder that was read, and those looked for and not found, as
    /// absolute paths: a change to any other changes nothing here.
    pub files: BTreeSet<PathBuf>,
    /// The `placeId` the project's own file states, and its line.
    pub place_id: Option<(u64, usize)>,
}

/// The tree made from a project.
pub struct Loaded {
    pub model: DataModel,
    /// The instance the project's `tree` describes, in a model. It is in a `Folder` with
    /// no parent. None for a place, whose services are the tree's own.
    pub root: Option<InstanceId>,
    /// Where each instance came from. A service that two parts of a project state has
    /// the origins of both.
    pub sources: HashMap<InstanceId, Source>,
    pub warnings: Vec<Problem>,
    pub files: BTreeSet<PathBuf>,
}

/// The one path a file or folder has, by whatever way it was come to, as an opened place gives
/// them. One that is not there is made absolute and no more.
pub fn whole(path: &Path) -> PathBuf {
    open::whole(path)
}

/// What a JSON file says, with the comments and trailing commas that `tsconfig.json` and its
/// like may have. None where it is no JSON.
pub fn read_json(text: &str) -> Option<serde_json::Value> {
    Some(json::parse(text).ok()??.plain())
}

/// Reads a project: a `.project.json` file, or a folder with a `default.project.json`.
pub fn read(path: &Path) -> Result<Project, Problem> {
    reader::read(path)
}

impl Project {
    /// Whether the project is a place, and not a model.
    pub fn is_place(&self) -> bool {
        let root = self.dom.get_by_ref(self.root);
        root.is_some_and(|root| root.class.as_str() == "DataModel")
    }

    /// The place, as [`placewright_place::load`] makes one from a file. A project whose
    /// tree is not a `DataModel` is none.
    pub fn into_place(self, classes: &Rc<ClassDb>) -> Result<Loaded, Problem> {
        self.wants_place()?;
        let root = self.dom.get_by_ref(self.root);
        let top = root.map(|root| root.children().to_vec());
        let loaded = load_dom(&self.dom, &top.unwrap_or_default(), classes);
        self.finish(loaded, HashMap::new())
    }

    /// The tree as a model, as [`placewright_place::load_model`] makes one from a file.
    pub fn into_model(self, classes: &Rc<ClassDb>) -> Result<Loaded, Problem> {
        let loaded = load_dom_model(&self.dom, &[self.root], classes);
        self.finish(loaded, HashMap::new())
    }

    fn wants_place(&self) -> Result<(), Problem> {
        if self.is_place() {
            return Ok(());
        }
        Err(self.at_root(
            "the project is a model and not a place",
            "Give its `tree` the `$className` \"DataModel\", or use it in a place's project by \
             a `$path`",
        ))
    }

    fn at_root(&self, what: &str, fix: &str) -> Problem {
        Problem::new(self.file_of(self.root), None, what, fix)
    }

    /// The file that had the last word on an instance.
    fn file_of(&self, id: Ref) -> &Path {
        let origins = self.sources.get(&id).map(Source::origins);
        origins
            .and_then(|origins| origins.last())
            .map_or(Path::new(""), |origin| &origin.file)
    }

    /// `sources` has where what was in the tree before the project came from.
    fn finish(
        mut self,
        loaded: Result<placewright_place::Loaded, placewright_place::Error>,
        mut sources: HashMap<InstanceId, Source>,
    ) -> Result<Loaded, Problem> {
        let loaded = loaded.map_err(|why| {
            self.at_root(
                &format!("the project's tree could not be made: {why}"),
                "Correct what it names in the project's files",
            )
        })?;
        for (id, left) in &loaded.skipped {
            let (class, name) = (&left.class, &left.name);
            let (what, fix) = match left.reason {
                SkipReason::NotAService => (
                    format!("the {class} \"{name}\" is left out, since it is not a service"),
                    "Put it in a service, such as Workspace or ReplicatedStorage",
                ),
                SkipReason::UnknownClass => (
                    format!("\"{name}\" is left out, since no class is called {class}"),
                    "Correct its class",
                ),
            };
            let warning = Problem::new(self.file_of(*id), None, what, fix);
            self.warnings.push(warning);
        }
        for (from, id) in &loaded.instances {
            if let Some(source) = self.sources.remove(from) {
                sources.entry(*id).or_default().join(source);
            }
        }
        let root = loaded
            .holder
            .and_then(|holder| loaded.model.children(holder).ok()?.first().copied());
        Ok(Loaded {
            model: loaded.model,
            root,
            sources,
            warnings: self.warnings,
            files: self.files,
        })
    }
}
