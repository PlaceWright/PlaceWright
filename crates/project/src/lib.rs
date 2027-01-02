//! Reads a project folder in Rojo's format into the tree a place file loads as, knows for
//! each instance which files it came from and where in them, and writes: a whole tree as a
//! new folder ([`Folder`]), a change back to the file it came from ([`Changes`]), or a
//! project as one place file ([`Project::write_place`]). [`merge`] joins three versions of
//! one file.
//!
//! [`read`] follows a `.project.json` file through its `$path`s, its folders and the
//! projects in it. [`Project::into_place`] turns what it found into the tree, by the
//! place loader's own conversion, so nothing after that knows it was not a place file.
//! [`open()`] opens a place of any kind, a place file or a project.
//!
//! The reader is our own, made from Rojo's public documentation and from what Rojo is seen
//! to build. Where the two differ it does what Rojo does.

mod copy;
pub mod game;
mod json;
mod luau;
pub mod merge;
mod open;
mod over;
mod played;
mod problem;
mod reader;
mod rules;
mod source;
mod sourcemap;
mod texts;
mod typescript;
mod values;
mod views;
mod writer;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_place::{load_dom, load_dom_model, SkipReason, Skipped};
use rbx_dom_weak::WeakDom;
use rbx_types::Ref;

pub use copy::{place_copied, Copied, Copying};
pub use open::{
    alone, is_project, is_same, name_of, open, open_over, project_file, Alone, Form, Opened,
    StatedId,
};
pub use played::{game, game_file, Game, GamePlace};
pub use problem::Problem;
pub use source::{Origin, Place, Source, Step};
pub use sourcemap::sourcemap;
pub use texts::{each_text, json_texts, write_whole, JsonText, TextAt};
pub use typescript::typescript_of;
pub use writer::{
    whole_place, Changed, Changes, Files, Folder, Options, Plan, Recovered, LOOSE_PARTS,
};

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
    /// Where each instance came from that is in the world's place file, for a project that
    /// was laid over one.
    pub(crate) of_world: HashMap<Ref, Source>,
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
    /// What was left out of the world's place file, for a project laid over one. Of what is
    /// in the project, `warnings` says it.
    pub skipped: Vec<Skipped>,
    pub files: BTreeSet<PathBuf>,
    pub stated: Stated,
}

/// A project's instances as its files state them, with what the tree has no use for.
pub struct Stated {
    pub(crate) dom: WeakDom,
    pub(crate) instances: HashMap<InstanceId, Ref>,
}

/// The one path a file or folder has, by whatever way it was come to, as an opened place gives
/// them. One that is not there is made absolute and no more.
pub fn whole(path: &Path) -> PathBuf {
    open::whole(path)
}

/// Reads a project: a `.project.json` file, or a folder with a `default.project.json`.
pub fn read(path: &Path) -> Result<Project, Problem> {
    reader::read(path)
}

/// Reads JSON with comments and trailing commas, as `tsconfig.json` is written too. An
/// error is the line and what is wrong there; an empty text is null.
pub fn read_json(text: &str) -> Result<serde_json::Value, (usize, String)> {
    Ok(json::parse(text)?.map_or(serde_json::Value::Null, |node| node.plain()))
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
        self.finish(loaded)
    }

    /// The tree as a model, as [`placewright_place::load_model`] makes one from a file.
    pub fn into_model(self, classes: &Rc<ClassDb>) -> Result<Loaded, Problem> {
        let loaded = load_dom_model(&self.dom, &[self.root], classes);
        self.finish(loaded)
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
        let source = self.sources.get(&id).or_else(|| self.of_world.get(&id));
        let origins = source.map(Source::origins);
        origins
            .and_then(|origins| origins.last())
            .map_or(Path::new(""), |origin| &origin.file)
    }

    fn finish(
        mut self,
        loaded: Result<placewright_place::Loaded, placewright_place::Error>,
    ) -> Result<Loaded, Problem> {
        let loaded = loaded.map_err(|why| {
            self.at_root(
                &format!("the project's tree could not be made: {why}"),
                "Correct what it names in the project's files",
            )
        })?;
        let (of_world, skipped): (Vec<_>, Vec<_>) = loaded
            .skipped
            .into_iter()
            .partition(|(id, _)| self.of_world.contains_key(id));
        for (id, left) in &skipped {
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
        let mut sources: HashMap<InstanceId, Source> = HashMap::new();
        for (from, id) in &loaded.instances {
            let source = self.sources.remove(from);
            if let Some(source) = source.or_else(|| self.of_world.remove(from)) {
                sources.entry(*id).or_default().join(source);
            }
        }
        let instances = loaded.instances.iter().map(|(from, id)| (*id, *from));
        let stated = Stated {
            instances: instances.collect(),
            dom: self.dom,
        };
        let root = loaded
            .holder
            .and_then(|holder| loaded.model.children(holder).ok()?.first().copied());
        Ok(Loaded {
            model: loaded.model,
            root,
            sources,
            warnings: self.warnings,
            skipped: of_world.into_iter().map(|(_, left)| left).collect(),
            files: self.files,
            stated,
        })
    }
}
