//! Follows a project file through its paths, folders and nested projects.

mod files;
mod links;
mod models;
mod projects;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_classdata::names::{data_type, database, replaced_by};
use placewright_classdata::script_name;
use placewright_place::read_dom;
use rbx_dom_weak::{Instance, InstanceBuilder, WeakDom};
use rbx_reflection::{ClassTag, DataType};
use rbx_types::{Attributes, Enum, Ref, Variant};

use crate::json::{self, Json, Node};
use crate::luau::Luau;
use crate::rules::{
    by_ending, by_use, is_ignored, kind_of, Glob, Ignore, Kind, Rule, Script, INITS,
};
use crate::source::{Place, Source, Step};
use crate::values;
use crate::{Problem, Project};

/// Every `Ref` the reader keeps is of an instance it made, and it destroys none.
const OURS: &str = "an instance the reader made";

pub(crate) const DEFAULT_PROJECTS: [&str; 2] = ["default.project.json", "default.project.jsonc"];
/// An attribute that gives its instance an id, as an `id` does.
pub(crate) const ID: &str = "Rojo_Id";
/// What begins the name of an attribute that says which id a reference is to.
pub(crate) const TARGET: &str = "Rojo_Target_";

/// What holds in a project: it is another in each project within it, but for the files
/// left out, where the inner project's patterns are added to the outer's.
#[derive(Clone)]
struct Context {
    /// The project file's folder.
    dir: PathBuf,
    rules: Rc<[Rule]>,
    ignores: Rc<[Ignore]>,
    /// Scripts are of the older kinds, and not of a run context.
    legacy: bool,
}

/// What is in a folder: each name, and whether it is a folder. Names are in the order of
/// their bytes, which is the order of the instances.
type Listing = BTreeMap<String, bool>;

struct Reader {
    dom: WeakDom,
    sources: HashMap<Ref, Source>,
    /// The ids that files give instances.
    ids: HashMap<Ref, String>,
    warnings: Vec<Problem>,
    files: BTreeSet<PathBuf>,
    listings: HashMap<PathBuf, Rc<Listing>>,
    /// Folders by the one path each has.
    real: HashMap<PathBuf, PathBuf>,
    /// The projects and folders that are being read, the outermost first.
    open: Vec<PathBuf>,
    /// The outermost project's `placeId`, and its line.
    place_id: Option<(u64, usize)>,
}

pub(crate) fn read(path: &Path) -> Result<Project, Problem> {
    let mut reader = Reader {
        dom: WeakDom::new(InstanceBuilder::new("Folder")),
        sources: HashMap::new(),
        ids: HashMap::new(),
        warnings: Vec::new(),
        files: BTreeSet::new(),
        listings: HashMap::new(),
        real: HashMap::new(),
        open: Vec::new(),
        place_id: None,
    };
    let mut path = std::path::absolute(path).map_err(|why| unreadable(path, &why))?;
    let about = fs::metadata(&path).map_err(|why| unreadable(&path, &why))?;
    if about.is_dir() {
        let listing = reader.listing(&path)?;
        let Some(file) = DEFAULT_PROJECTS.iter().find(|name| is_file(&listing, name)) else {
            return Err(Problem::new(
                &path,
                None,
                "the folder has no project file",
                "Add a `default.project.json`, or name the project file itself",
            ));
        };
        path.push(file);
    }
    let holder = reader.dom.root_ref();
    let name = match by_ending(file_name(&path)?) {
        Some((Kind::Project, name)) => name.to_owned(),
        _ => {
            return Err(Problem::new(
                &path,
                None,
                "the file is not a project file",
                "Name a file that ends in `.project.json`",
            ))
        }
    };
    let root = reader.project(holder, &path, &name, None)?;
    reader.link();
    let name = reader.instance(root).name.clone();
    Ok(Project {
        name,
        dom: reader.dom,
        root,
        sources: reader.sources,
        warnings: reader.warnings,
        files: reader.files,
        place_id: reader.place_id,
        of_world: HashMap::new(),
    })
}

fn is_file(listing: &Listing, name: &str) -> bool {
    listing.get(name) == Some(&false)
}

fn unreadable(path: &Path, why: &std::io::Error) -> Problem {
    let fix = match why.kind() {
        ErrorKind::NotFound => "Check its path",
        ErrorKind::PermissionDenied => "Give this user leave to read it",
        _ => "Check that it is there and can be opened",
    };
    Problem::new(path, None, format!("it cannot be read: {why}"), fix)
}

fn file_name(path: &Path) -> Result<&str, Problem> {
    let name = path.file_name().and_then(|name| name.to_str());
    name.ok_or_else(|| {
        Problem::new(
            path,
            None,
            "its name is not text",
            "Give it a name in Unicode",
        )
    })
}

/// The path without the prefix Windows puts before one it has made whole.
pub(crate) fn without_prefix(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}").into();
    }
    match text.strip_prefix(r"\\?\") {
        Some(plain) if plain.as_bytes().get(1) == Some(&b':') => plain.into(),
        _ => path,
    }
}

/// The class a name stands for where neither a class nor a path is given: a service, and
/// the few others that a place has one of in a set spot.
pub(crate) fn inferred(name: &str, parent: Option<&str>) -> Option<&'static str> {
    let known = match parent? {
        "DataModel" => {
            let class = database().classes.get(name)?;
            return class
                .tags
                .contains(&ClassTag::Service)
                .then_some(class.name);
        }
        "StarterPlayer" => &["StarterPlayerScripts", "StarterCharacterScripts"][..],
        "Workspace" => &["Terrain"],
        _ => return None,
    };
    known.iter().find(|known| **known == name).copied()
}

impl Reader {
    // Files and folders.

    /// The one path of a file or folder, by whatever way it was come to.
    fn real(&mut self, path: &Path) -> PathBuf {
        let whole = |path: &Path| fs::canonicalize(path).map(without_prefix);
        // By its folder, which is asked of the system once for all the files in it.
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return whole(path).unwrap_or_else(|_| path.to_owned());
        };
        if let Some(folder) = self.real.get(folder) {
            return folder.join(name);
        }
        let real = whole(folder).unwrap_or_else(|_| folder.to_owned());
        let file = real.join(name);
        self.real.insert(folder.to_owned(), real);
        file
    }

    fn problem(
        &mut self,
        path: &Path,
        line: impl Into<Option<usize>>,
        what: impl Into<String>,
        fix: impl Into<String>,
    ) -> Problem {
        Problem::new(&self.real(path), line, what, fix)
    }

    fn warn(
        &mut self,
        path: &Path,
        line: impl Into<Option<usize>>,
        what: impl Into<String>,
        fix: impl Into<String>,
    ) {
        let warning = self.problem(path, line, what, fix);
        self.warnings.push(warning);
    }

    fn listing(&mut self, path: &Path) -> Result<Rc<Listing>, Problem> {
        if let Some(listing) = self.listings.get(path) {
            return Ok(listing.clone());
        }
        let real = self.real(path);
        self.files.insert(real.clone());
        let failed = |why: std::io::Error| unreadable(&real, &why);
        let mut listing = Listing::new();
        for entry in fs::read_dir(path).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = file_name(Path::new(&entry.file_name()))
                .map_err(|problem| Problem {
                    file: entry.path(),
                    ..problem
                })?
                .to_owned();
            let mut kind = entry.file_type().map_err(failed)?;
            if kind.is_symlink() {
                let target = fs::metadata(entry.path());
                kind = target
                    .map_err(|why| unreadable(&entry.path(), &why))?
                    .file_type();
            }
            listing.insert(name, kind.is_dir());
        }
        let listing = Rc::new(listing);
        self.listings.insert(path.to_owned(), listing.clone());
        Ok(listing)
    }

    fn bytes(&mut self, path: &Path) -> Result<Vec<u8>, Problem> {
        let real = self.real(path);
        self.files.insert(real.clone());
        fs::read(path).map_err(|why| unreadable(&real, &why))
    }

    fn text(&mut self, path: &Path) -> Result<String, Problem> {
        let bytes = self.bytes(path)?;
        String::from_utf8(bytes).map_err(|why| {
            let good = &why.as_bytes()[..why.utf8_error().valid_up_to()];
            let line = good.iter().filter(|byte| **byte == b'\n').count() + 1;
            self.problem(path, line, "it is not UTF-8 text", "Save it as UTF-8")
        })
    }

    fn json(&mut self, path: &Path) -> Result<Option<Node>, Problem> {
        let text = self.text(path)?;
        json::parse(&text).map_err(|(line, what)| {
            let fix = "Correct the JSON there";
            self.problem(path, line, format!("it is not JSON: {what}"), fix)
        })
    }

    /// The fields of an object.
    fn fields<'n>(
        &mut self,
        path: &Path,
        node: &'n Node,
        what: &str,
    ) -> Result<&'n [(String, Node)], Problem> {
        match &node.value {
            Json::Object(fields) => Ok(fields),
            _ => {
                let found = format!("{what} is {}, and should be an object", node.kind());
                Err(self.problem(path, node.line, found, "Write it between `{` and `}`"))
            }
        }
    }

    fn string<'n>(&mut self, path: &Path, node: &'n Node, what: &str) -> Result<&'n str, Problem> {
        node.text().ok_or_else(|| {
            let found = format!("{what} is {}, and should be text", node.kind());
            self.problem(path, node.line, found, "Write it in double quotes")
        })
    }

    fn boolean(&mut self, path: &Path, node: &Node, what: &str) -> Result<bool, Problem> {
        match node.value {
            Json::Bool(is) => Ok(is),
            _ => {
                let found = format!("{what} is {}", node.kind());
                Err(self.problem(path, node.line, found, "Give true or false"))
            }
        }
    }

    fn items<'n>(
        &mut self,
        path: &Path,
        node: &'n Node,
        what: &str,
    ) -> Result<&'n [Node], Problem> {
        match &node.value {
            Json::Array(items) => Ok(items),
            _ => {
                let found = format!("{what} is {}, and should be a list", node.kind());
                Err(self.problem(path, node.line, found, "Write it between `[` and `]`"))
            }
        }
    }

    fn warn_unknown(&mut self, path: &Path, name: &str, node: &Node) {
        self.warn(
            path,
            node.line,
            format!("the field \"{name}\" is not known, and nothing is done with it"),
            "Correct its name or remove it",
        );
    }

    /// Marks a project or a folder as being read, or says that it is already.
    fn enter(&mut self, path: &Path) -> Result<(), Problem> {
        let real = self.real(path);
        let again = self.open.iter().position(|open| *open == real);
        if let Some(from) = again {
            let way: Vec<String> = self.open[from..]
                .iter()
                .chain([&real])
                .map(|path| path.display().to_string())
                .collect();
            return Err(Problem::new(
                &real,
                None,
                format!("it is read from within itself: {}", way.join(", then ")),
                "Change a `$path` so that none leads back, or leave the file out with \
                 `globIgnorePaths`",
            ));
        }
        self.open.push(real);
        Ok(())
    }

    // Instances.

    fn create(&mut self, parent: Ref, class: &str, name: &str) -> Ref {
        let made = InstanceBuilder::new(class).with_name(name);
        let id = self.dom.insert(parent, made);
        self.sources.insert(id, Source::default());
        id
    }

    fn instance(&mut self, id: Ref) -> &mut Instance {
        self.dom.get_by_ref_mut(id).expect(OURS)
    }

    fn source(&mut self, id: Ref) -> &mut Source {
        self.sources.entry(id).or_default()
    }

    fn add_origin(&mut self, id: Ref, path: &Path, place: Place) {
        let file = self.real(path).into();
        self.source(id).add(file, place);
    }

    /// Sets a property over what earlier files said of it.
    fn set(&mut self, id: Ref, name: &str, value: Variant) {
        let source = self.sources.get(&id);
        let instance = self.dom.get_by_ref_mut(id).expect(OURS);
        let class = instance.class;
        let name = script_name(&class, name).unwrap_or(name);
        for newer in replaced_by(&class, name) {
            // Where one file states both, the newer property wins as the place is loaded.
            if !source.is_some_and(|source| source.just_said(newer)) {
                instance.properties.remove(&newer.into());
            }
        }
        instance.properties.insert(name.into(), value);
    }

    /// Sets the properties an object states. `field` is the name it has in its parent.
    fn properties(
        &mut self,
        id: Ref,
        path: &Path,
        field: &str,
        node: &Node,
    ) -> Result<(), Problem> {
        let class = self.instance(id).class;
        for (name, node) in self.fields(path, node, &format!("\"{field}\""))? {
            let value = values::property(&class, name, node)
                .map_err(|(what, fix)| self.problem(path, node.line, what, fix))?;
            match (name.as_str(), value) {
                // A project names an instance by its field.
                ("Name", _) if field.starts_with('$') => {
                    let what = "an instance's name cannot be set as a property here";
                    self.warn(path, node.line, what, "Rename the field the instance is in");
                    continue;
                }
                ("Name", Variant::String(name)) => self.instance(id).name = name,
                ("Name" | "ClassName" | "Parent", _) => {
                    let what = format!("{name} cannot be set as a property");
                    self.warn(path, node.line, what, "Remove it");
                    continue;
                }
                (_, value) => self.set(id, name, value),
            }
            let named = script_name(&class, name).unwrap_or(name);
            self.source(id).say_under(named, &[field, name]);
        }
        Ok(())
    }

    /// Sets the attributes an object states, in place of all those stated before.
    fn attributes(
        &mut self,
        id: Ref,
        path: &Path,
        field: &str,
        node: &Node,
    ) -> Result<(), Problem> {
        let mut attributes = Attributes::new();
        for (name, node) in self.fields(path, node, &format!("\"{field}\""))? {
            let value = values::attribute(name, node)
                .map_err(|(what, fix)| self.problem(path, node.line, what, fix))?;
            attributes.insert(name.clone(), value);
        }
        if !attributes.is_empty() {
            self.set(id, "Attributes", attributes.into());
            self.source(id).say_under("Attributes", &[field]);
        }
        Ok(())
    }

    fn identify(&mut self, id: Ref, path: &Path, node: &Node) -> Result<(), Problem> {
        let named = self.string(path, node, "an id")?.to_owned();
        self.ids.insert(id, named);
        Ok(())
    }
}
