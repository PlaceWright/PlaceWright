//! A whole tree as the files of a new project folder.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use placewright_classdata::names::{database, replaced_by};
use placewright_classdata::script_name;
use placewright_core::ClassDb;
use placewright_place::{write_dom, Format};
use rbx_dom_weak::{Instance, InstanceBuilder, WeakDom};
use rbx_types::{Attributes, Ref, Variant};
use sha2::{Digest, Sha256};

use super::disk;
use super::names::{stems_beside, Stem};
use super::print::{file, Out};
use super::values::{attributes, is_nothing, property, Defaults};
use crate::json::Node;
use crate::reader::{inferred, ID, TARGET};
use crate::Problem;

/// More loose parts than this, and a place is better with them in a model: each has a file.
pub const LOOSE_PARTS: usize = 200;

/// A folder with more than this in it is one file.
const MOST_FILES: usize = 200;

/// Deeper models are in binary files, since a JSON file may not go so deep.
const DEEPEST: usize = 100;

/// The services whose files are in `src`. Those of the others are in `world`.
const CODE: [&str; 7] = [
    "ReplicatedFirst",
    "ReplicatedStorage",
    "ServerScriptService",
    "ServerStorage",
    "StarterGui",
    "StarterPack",
    "StarterPlayer",
];

const SCRIPTS: [&str; 3] = ["Script", "LocalScript", "ModuleScript"];

/// What the readers of place files call an instance whose name was not saved, as those of
/// several services are not.
const NAMELESS: &str = "Instance";

/// What tells one saved instance from another. It is of no use in a folder, where it would
/// be another for every copy.
const LEFT: [&str; 2] = ["UniqueId", "HistoryId"];

/// How a tree is laid out as a folder.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The project's name.
    pub name: String,
    /// Puts the loose parts of `Workspace` in a model of its own, in one file.
    pub group_loose_parts: bool,
}

/// The files a tree makes, before they are written.
///
/// The same tree always gives the same files.
pub struct Folder {
    files: BTreeMap<PathBuf, Vec<u8>>,
    /// What is not in the files as it was in the tree, and what may be unexpected.
    pub notes: Vec<String>,
    /// How many parts are directly in `Workspace`, with a file each. Above
    /// [`LOOSE_PARTS`], [`Options::group_loose_parts`] is worth offering.
    pub loose_parts: usize,
}

impl Folder {
    /// Lays out a place. `dom` is as [`placewright_place::read_dom`] gives it, with its
    /// services at the top.
    pub fn of_place(mut dom: WeakDom, classes: &ClassDb, options: &Options) -> Folder {
        if options.group_loose_parts {
            group(&mut dom);
        }
        let writer = Writer::new(&dom, classes);
        writer.place(&options.name)
    }

    /// The files, by their paths in the folder, and what is in each.
    pub fn files(&self) -> impl Iterator<Item = (&Path, &[u8])> {
        let files = self.files.iter();
        files.map(|(path, bytes)| (path.as_path(), bytes.as_slice()))
    }

    /// Which files writing to `folder` would make or change, by their whole paths.
    pub fn changes(&self, folder: &Path) -> Vec<PathBuf> {
        let differs = |path: &Path, bytes: &[u8]| {
            let path = folder.join(path);
            let same = std::fs::read(&path).is_ok_and(|there| there == bytes);
            (!same).then_some(path)
        };
        self.files()
            .filter_map(|(path, bytes)| differs(path, bytes))
            .collect()
    }

    /// Writes the files. A folder that has anything in it is refused unless `over`, which
    /// writes over the files that are there and removes none.
    ///
    /// Gives the files in `src` and `world` that were there and are not of this tree: they
    /// are still part of the project.
    pub fn write(&self, folder: &Path, over: bool) -> Result<Vec<PathBuf>, Problem> {
        if !over && disk::has_any(folder)? {
            return Err(Problem::new(
                folder,
                None,
                "the folder is not empty",
                "Name a new or empty one, or ask to write over what is there",
            ));
        }
        for path in self.changes(folder) {
            if let Some(bytes) = path
                .strip_prefix(folder)
                .ok()
                .and_then(|path| self.files.get(path))
            {
                disk::replace(&path, bytes)?;
            }
        }
        let mut others = Vec::new();
        for part in ["src", "world"] {
            disk::files_in(&folder.join(part), &mut others)?;
        }
        others.retain(|path| {
            let within = path.strip_prefix(folder);
            !within.is_ok_and(|within| self.files.contains_key(within))
        });
        Ok(others)
    }
}

fn is_a(class: &str, ancestor: &str) -> bool {
    let database = database();
    let mut at = database.classes.get(class);
    while let Some(here) = at {
        if here.name == ancestor {
            return true;
        }
        at = here.superclass.and_then(|name| database.classes.get(name));
    }
    false
}

/// The parts directly in `Workspace` that have no script in them.
fn loose(dom: &WeakDom) -> Vec<Ref> {
    let services = dom.root().children().iter();
    let mut services = services.filter_map(|id| dom.get_by_ref(*id));
    let Some(workspace) = services.find(|service| service.class.as_str() == "Workspace") else {
        return Vec::new();
    };
    let is_loose = |id: &Ref| {
        let Some(instance) = dom.get_by_ref(*id) else {
            return false;
        };
        let class = instance.class.as_str();
        let mut all = dom.descendants_of(*id);
        is_a(class, "BasePart")
            && class != "Terrain"
            && !all.any(|within| SCRIPTS.contains(&within.class.as_str()))
    };
    let children = workspace.children().iter().copied();
    children.filter(is_loose).collect()
}

/// Puts the loose parts in one model.
fn group(dom: &mut WeakDom) {
    let parts = loose(dom);
    let first = parts.first().and_then(|part| dom.get_by_ref(*part));
    let Some(workspace) = first.map(Instance::parent) else {
        return;
    };
    let names: HashSet<String> = dom
        .get_by_ref(workspace)
        .into_iter()
        .flat_map(|workspace| workspace.children())
        .filter_map(|id| Some(dom.get_by_ref(*id)?.name.to_lowercase()))
        .collect();
    let mut name = "Parts".to_owned();
    let mut number = 2;
    while names.contains(&name.to_lowercase()) {
        name = format!("Parts{number}");
        number += 1;
    }
    let model = dom.insert(workspace, InstanceBuilder::new("Model").with_name(name));
    for part in parts {
        dom.transfer_within(part, model);
    }
}

/// How an instance is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// A script's text, and a meta file for the rest.
    Script(&'static str),
    /// A `.model.json` with all that is under it.
    Json,
    /// A `.rbxm` with all that is under it.
    Binary,
    /// A folder, with a file or folder for each child.
    Folder,
}

impl Form {
    fn ending(self) -> &'static str {
        match self {
            Form::Script(ending) => ending,
            Form::Json => ".model.json",
            Form::Binary => ".rbxm",
            Form::Folder => "",
        }
    }
}

/// What is known of an instance and all that is under it.
#[derive(Clone, Copy, Debug, Default)]
struct Under {
    scripts: bool,
    /// Something here is to be in a binary file.
    binary: bool,
    height: usize,
}

pub(crate) struct Writer<'a> {
    dom: &'a WeakDom,
    classes: &'a ClassDb,
    /// The properties of each instance as JSON, by name. References are not among them,
    /// and nor are attributes and a script's text.
    properties: HashMap<Ref, Vec<(String, Node)>>,
    /// The properties that have no form in JSON, of those that have any.
    unsaid: HashMap<Ref, Vec<String>>,
    under: HashMap<Ref, Under>,
    /// The top of the binary file an instance is in.
    unit: HashMap<Ref, Ref>,
    /// The id of each instance that something refers to by one.
    ids: HashMap<Ref, String>,
    /// The references that are made by an id: the property and what it is to.
    links: HashMap<Ref, Vec<(String, Ref)>>,
    /// Instances that something outside this tree refers to, so that each is given an id.
    named: HashSet<Ref>,
    /// The references to what is outside this tree, by its id there.
    outside: HashMap<Ref, Vec<(String, String)>>,
    /// What makes the ids given here others than those given at another time.
    salt: String,
    files: BTreeMap<PathBuf, Vec<u8>>,
    notes: Vec<String>,
}

impl<'a> Writer<'a> {
    fn new(dom: &'a WeakDom, classes: &'a ClassDb) -> Writer<'a> {
        Writer {
            dom,
            classes,
            properties: HashMap::new(),
            unsaid: HashMap::new(),
            under: HashMap::new(),
            unit: HashMap::new(),
            ids: HashMap::new(),
            links: HashMap::new(),
            named: HashSet::new(),
            outside: HashMap::new(),
            salt: String::new(),
            files: BTreeMap::new(),
            notes: Vec::new(),
        }
    }

    fn get(&self, id: Ref) -> &'a Instance {
        self.dom.get_by_ref(id).expect("an instance of the tree")
    }

    fn class(&self, id: Ref) -> &'a str {
        self.get(id).class.as_str()
    }

    fn note(&mut self, id: Ref, what: &str) {
        let path = self.dom.full_path_of(id, ".");
        self.notes.push(format!("{path} {what}"));
    }

    fn add(&mut self, path: &str, bytes: Vec<u8>) {
        self.files.insert(path.into(), bytes);
    }

    fn place(mut self, name: &str) -> Folder {
        let mut services = Vec::new();
        for id in self.dom.root().children() {
            let class = self.class(*id);
            let known = self.classes.class(class);
            if known.is_some_and(|known| known.tags().service) {
                services.push(*id);
            } else {
                self.note(
                    *id,
                    &format!("is left out, since a {class} is not a service"),
                );
            }
        }
        self.look(&services);
        self.find_units(&services);
        self.link(&services);
        let mut nodes = BTreeMap::new();
        for id in services {
            let (class, name) = (self.class(id), self.get(id).name.as_str());
            let fits = name != NAMELESS && !name.starts_with('$');
            let mut key = if fits { name } else { class }.to_owned();
            let mut number = 2;
            while nodes.contains_key(&key) {
                key = format!("{class}{number}");
                number += 1;
            }
            if key != name && name != NAMELESS {
                self.note(id, &format!("is called \"{key}\" in the project file"));
            }
            let part = if CODE.contains(&class) {
                "src"
            } else {
                "world"
            };
            let node = self.node(id, "DataModel", &key, &format!("{part}/{class}"));
            nodes.insert(key, node);
        }
        let class = ("$className".to_owned(), Out::text("DataModel"));
        let project = Out::Fields(vec![
            ("name".to_owned(), Out::text(name)),
            (
                "tree".to_owned(),
                Out::Fields([class].into_iter().chain(nodes).collect()),
            ),
        ]);
        self.add("default.project.json", file(&project));
        Folder {
            files: self.files,
            notes: self.notes,
            loose_parts: loose(self.dom).len(),
        }
    }

    // What each instance has.

    /// Turns every property into JSON and finds what each instance has under it.
    fn look(&mut self, services: &[Ref]) {
        let mut defaults = Defaults::new(self.classes);
        for id in self.all(services).into_iter().rev() {
            // The last first: what is under an instance comes after it.
            self.read_properties(id, &mut defaults);
            let class = self.class(id);
            let mut under = Under {
                scripts: SCRIPTS.contains(&class),
                binary: self.unsaid.contains_key(&id)
                    || class == "Terrain"
                    || is_a(class, "PartOperation"),
                height: 0,
            };
            for child in self.get(id).children() {
                let child = self.under[child];
                under.scripts |= child.scripts;
                under.binary |= child.binary;
                under.height = under.height.max(child.height + 1);
            }
            self.under.insert(id, under);
        }
    }

    /// The services and all that is under them, each after its parent.
    fn all(&self, services: &[Ref]) -> Vec<Ref> {
        let each = services.iter().flat_map(|id| self.dom.descendants_of(*id));
        each.map(Instance::referent).collect()
    }

    fn read_properties(&mut self, id: Ref, defaults: &mut Defaults<'_>) {
        let instance = self.get(id);
        let class = instance.class.as_str();
        let mut stated: Vec<(&str, &str, &Variant)> = instance
            .properties
            .iter()
            .map(|(stored, value)| {
                let stored = stored.as_str();
                (script_name(class, stored).unwrap_or(stored), stored, value)
            })
            .collect();
        // Where one property is there under two names, the one scripts use comes last.
        stated.sort_unstable_by_key(|(name, stored, _)| (*name, name == stored, *stored));
        let has = |name: &str| stated.iter().any(|(found, ..)| *found == name);
        let (mut properties, mut unsaid) = (BTreeMap::new(), Vec::new());
        for (name, _, value) in &stated {
            let (name, value) = (*name, *value);
            if LEFT.contains(&name) || matches!(value, Variant::Ref(_)) || is_nothing(name, value) {
                continue;
            }
            if name == "Attributes" {
                if attributes(value).is_none() {
                    unsaid.push(name.to_owned());
                }
                continue;
            }
            let in_file = SCRIPTS.contains(&class)
                && (name == "Source" || (name == "RunContext" && is_plugin(instance)));
            // A view of a property that is there too.
            let is_older = self.classes.is_view(class, name)
                && replaced_by(class, name).iter().any(|newer| has(newer));
            if in_file || is_older || defaults.has(class, name, value) {
                continue;
            }
            match property(class, name, value, false) {
                Some(node) => {
                    properties.insert(name.to_owned(), node);
                }
                None => unsaid.push(name.to_owned()),
            }
        }
        self.properties.insert(id, properties.into_iter().collect());
        if !unsaid.is_empty() {
            self.unsaid.insert(id, unsaid);
        }
    }

    // Where each instance goes.

    /// The form of an instance that has a file or folder.
    fn form(&self, id: Ref) -> Form {
        let class = self.class(id);
        let under = self.under[&id];
        let children = self.get(id).children();
        if class == "Terrain" || self.unsaid.contains_key(&id) || under.height > DEEPEST {
            return Form::Binary;
        }
        if under.scripts {
            return match script_ending(self.get(id)) {
                Some(ending) if children.is_empty() => Form::Script(ending),
                _ => Form::Folder,
            };
        }
        if class == "Folder" && !children.is_empty() && children.len() <= MOST_FILES {
            let mut names = HashSet::new();
            let mut children = children.iter();
            // With names that clash, one file is plainer than a file name made up for each.
            if children.all(|child| names.insert(self.get(*child).name.to_lowercase())) {
                return Form::Folder;
            }
        }
        if under.binary {
            Form::Binary
        } else {
            Form::Json
        }
    }

    /// The children that are nodes of the project file, as their parent is, and those that
    /// are files in its folder.
    fn split(&self, id: Ref) -> (Vec<Ref>, Vec<Ref>) {
        let class = self.class(id);
        let mut names = HashSet::new();
        self.get(id).children().iter().partition(|child| {
            let child = self.get(**child);
            let name = child.name.as_str();
            class != "DataModel"
                && inferred(name, Some(class)) == Some(child.class.as_str())
                && names.insert(name)
        })
    }

    /// Finds the instances that are in binary files.
    fn find_units(&mut self, services: &[Ref]) {
        let mut nodes = services.to_vec();
        let mut left = Vec::new();
        while let Some(id) = nodes.pop() {
            if self.class(id) == "Terrain" {
                left.push(id);
                continue;
            }
            let (more, files) = self.split(id);
            nodes.extend(more);
            left.extend(files);
        }
        self.find_units_in(left);
    }

    fn find_units_in(&mut self, mut left: Vec<Ref>) {
        while let Some(id) = left.pop() {
            match self.form(id) {
                Form::Folder => left.extend(self.get(id).children()),
                Form::Binary => {
                    let within = self.dom.descendants_of(id);
                    let within = within.map(|within| (within.referent(), id));
                    self.unit.extend(within);
                }
                Form::Script(_) | Form::Json => {}
            }
        }
    }

    // References.

    /// Finds the references that are to be made by an id, and gives the ids. Those within
    /// one binary file are in it as they are, but for one to the instance at its top, which
    /// Rojo loses.
    fn link(&mut self, services: &[Ref]) {
        let all = self.all(services);
        let mut wanted = self.named.clone();
        for from in &all {
            let instance = self.get(*from);
            let class = instance.class.as_str();
            let mut links: Vec<(String, Ref)> = Vec::new();
            for (stored, value) in &instance.properties {
                let Variant::Ref(to) = value else { continue };
                let name = script_name(class, stored).unwrap_or(stored);
                if to.is_none() || !self.under.contains_key(to) {
                    continue;
                }
                let unit = self.unit.get(from);
                if unit.is_some() && unit == self.unit.get(to) && unit != Some(to) {
                    continue;
                }
                links.push((name.to_owned(), *to));
            }
            links.sort_by(|(a, _), (b, _)| a.cmp(b));
            links.dedup_by(|a, b| a.0 == b.0);
            let closed = |id: &Ref| {
                let unsaid = self.unsaid.get(id);
                unsaid.is_some_and(|unsaid| unsaid.iter().any(|name| name == "Attributes"))
            };
            let (kept, lost): (Vec<_>, Vec<_>) = links
                .into_iter()
                .partition(|(_, to)| !closed(from) && !closed(to));
            for (name, _) in lost {
                let what = format!(
                    "loses its {name}, since one of the two has attributes of a kind that \
                     cannot be read, and an id cannot be put beside them"
                );
                self.note(*from, &what);
            }
            wanted.extend(kept.iter().map(|(_, to)| *to));
            if !kept.is_empty() {
                self.links.insert(*from, kept);
            }
        }
        // Ids are given in the tree's order, so that they are the same each time.
        let mut counts: HashMap<String, usize> = HashMap::new();
        for id in &all {
            for own in [self.own_id(*id), self.unique_id(*id)]
                .into_iter()
                .flatten()
            {
                *counts.entry(own).or_default() += 1;
            }
        }
        let mut paths: HashMap<String, usize> = HashMap::new();
        for id in all.into_iter().filter(|id| wanted.contains(id)) {
            let own = [self.own_id(id), self.unique_id(id)].into_iter().flatten();
            let own = own.into_iter().find(|own| counts[own] == 1);
            let made = own.unwrap_or_else(|| {
                let path = self.dom.full_path_of(id, "\0");
                let number = paths.entry(path.clone()).or_default();
                *number += 1;
                let hash = Sha256::digest(format!("{}{path}\0{number}", self.salt));
                hash[..16]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()
            });
            self.ids.insert(id, made);
        }
    }

    /// The id an instance has from an earlier project.
    fn own_id(&self, id: Ref) -> Option<String> {
        let value = self.attributes(id)?.get(ID)?;
        match value {
            Variant::String(text) => Some(text.clone()),
            Variant::BinaryString(bytes) => String::from_utf8(bytes.clone().into_vec()).ok(),
            _ => None,
        }
    }

    /// The id Studio saved it with.
    fn unique_id(&self, id: Ref) -> Option<String> {
        match self.get(id).properties.get(&"UniqueId".into())? {
            Variant::UniqueId(unique) if !unique.is_nil() => Some(unique.to_string()),
            _ => None,
        }
    }

    fn attributes(&self, id: Ref) -> Option<&'a Attributes> {
        match self.get(id).properties.get(&"Attributes".into())? {
            Variant::Attributes(attributes) => Some(attributes),
            _ => None,
        }
    }

    /// The id to be stated in a field of its own. None for one that is stated by an
    /// attribute, as it was before.
    fn field_id(&self, id: Ref) -> Option<(&'static str, Out)> {
        let named = self.ids.get(&id)?;
        self.own_id(id).is_none().then(|| ("id", Out::text(named)))
    }

    /// The attributes with those that make references. `with_id` is for an instance whose
    /// id cannot have a field of its own.
    fn all_attributes(&self, id: Ref, with_id: bool) -> Attributes {
        let own = self.attributes(id).into_iter().flat_map(Attributes::iter);
        let mut all: Attributes = own
            .filter(|(name, _)| !name.starts_with(TARGET))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        for (property, to) in self.links.get(&id).into_iter().flatten() {
            let named = self.ids[to].as_str();
            all.insert(format!("{TARGET}{property}"), named.into());
        }
        for (property, named) in self.outside.get(&id).into_iter().flatten() {
            all.insert(format!("{TARGET}{property}"), named.as_str().into());
        }
        if let Some(named) = self.ids.get(&id) {
            if with_id || self.own_id(id).is_some() {
                all.insert(ID.to_owned(), named.as_str().into());
            }
        }
        all
    }

    // The files.

    /// The `properties` and `attributes` of an instance, where it has any. `prefix` is `$`
    /// in a project file.
    fn stated(&self, id: Ref, prefix: &str, with_id: bool) -> Vec<(String, Out)> {
        let as_out = |fields: Vec<(String, Node)>| {
            let fields = fields.into_iter();
            Out::Fields(fields.map(|(name, of)| (name, Out::Value(of))).collect())
        };
        let properties = as_out(self.properties[&id].clone());
        let all = self.all_attributes(id, with_id).into();
        let all = as_out(attributes(&all).unwrap_or_default());
        [("properties", properties), ("attributes", all)]
            .into_iter()
            .filter(|(_, out)| !out.is_empty())
            .map(|(name, out)| (format!("{prefix}{name}"), out))
            .collect()
    }

    /// A node of the project file, whose children are in the folder `at`.
    fn node(&mut self, id: Ref, parent: &str, key: &str, at: &str) -> Out {
        let class = self.class(id);
        let mut fields = Vec::new();
        if class == "Terrain" {
            let path = "world/Terrain.rbxm";
            self.content(id, Form::Binary, "world", class);
            fields.push(("$path".to_owned(), Out::text(path)));
            return Out::Fields(fields);
        }
        for name in self.unsaid.remove(&id).unwrap_or_default() {
            self.note(id, &format!("loses its {name}, which has no form in JSON"));
        }
        if inferred(key, Some(parent)) != Some(class) {
            fields.push(("$className".to_owned(), Out::text(class)));
        }
        if let Some((name, named)) = self.field_id(id) {
            fields.push((format!("${name}"), named));
        }
        let (nodes, files) = self.split(id);
        if !files.is_empty() {
            fields.push(("$path".to_owned(), Out::text(at)));
            self.folder(at, &files);
        }
        fields.extend(self.stated(id, "$", false));
        let mut children = BTreeMap::new();
        for child in nodes {
            let name = self.get(child).name.clone();
            let node = self.node(child, class, &name, &format!("src/{name}"));
            children.insert(name, node);
        }
        fields.extend(children);
        Out::Fields(fields)
    }

    /// Writes instances as the files of a folder.
    fn folder(&mut self, folder: &str, children: &[Ref]) {
        self.folder_beside(folder, children, HashSet::new());
    }

    /// The same in a folder where these names are taken, in small letters.
    fn folder_beside(&mut self, folder: &str, children: &[Ref], taken: HashSet<String>) {
        let forms: Vec<Form> = children.iter().map(|child| self.form(*child)).collect();
        let names: Vec<(&str, &str)> = children
            .iter()
            .zip(&forms)
            .map(|(child, form)| (self.get(*child).name.as_str(), form.ending()))
            .collect();
        for ((child, form), stem) in children.iter().zip(forms).zip(stems_beside(&names, taken)) {
            let Stem { stem, within } = stem;
            match within {
                None => self.content(*child, form, folder, &stem),
                Some(within) => self.named(*child, form, folder, &stem, &within),
            }
        }
    }

    /// Writes an instance whose name its file cannot have: a project file says the name.
    fn named(&mut self, id: Ref, form: Form, folder: &str, stem: &str, within: &str) {
        let (path, tree) = if form == Form::Json && self.get(id).children().is_empty() {
            let mut tree = vec![("$className".to_owned(), Out::text(self.class(id)))];
            if let Some((name, named)) = self.field_id(id) {
                tree.push((format!("${name}"), named));
            }
            tree.extend(self.stated(id, "$", false));
            (format!("{folder}/{stem}.project.json"), tree)
        } else {
            let folder = format!("{folder}/{stem}");
            self.content(id, form, &folder, within);
            let to = format!("{within}{}", form.ending());
            let tree = vec![("$path".to_owned(), Out::text(&to))];
            (format!("{folder}/default.project.json"), tree)
        };
        let project = Out::Fields(vec![
            ("name".to_owned(), Out::text(&self.get(id).name)),
            ("tree".to_owned(), Out::Fields(tree)),
        ]);
        self.add(&path, file(&project));
    }

    /// Writes an instance as a file or folder of that name.
    fn content(&mut self, id: Ref, form: Form, folder: &str, stem: &str) {
        let path = format!("{folder}/{stem}{}", form.ending());
        match form {
            Form::Script(_) => {
                self.add(&path, source(self.get(id)));
                let meta = self.meta(id, false);
                if !meta.is_empty() {
                    self.add(&format!("{folder}/{stem}.meta.json"), file(&meta));
                }
            }
            Form::Json => {
                let model = self.model(id, true);
                self.add(&path, file(&model));
            }
            Form::Binary => {
                if self.under[&id].scripts {
                    self.note(id, "is in a binary file with the scripts that are in it");
                }
                match self.binary(id) {
                    Ok(bytes) => self.add(&path, bytes),
                    Err(why) => self.note(id, &format!("is left out: {why}")),
                }
            }
            Form::Folder => {
                let instance = self.get(id);
                if let Some(ending) = script_ending(instance) {
                    self.add(&format!("{path}/init{ending}"), source(instance));
                }
                let meta = self.meta(id, true);
                if !meta.is_empty() {
                    self.add(&format!("{path}/init.meta.json"), file(&meta));
                }
                self.folder(&path, instance.children());
            }
        }
    }

    /// What a file of its own cannot say of a script or a folder.
    fn meta(&self, id: Ref, is_folder: bool) -> Out {
        let class = self.class(id);
        let mut fields = Vec::new();
        if is_folder && class != "Folder" && !SCRIPTS.contains(&class) {
            fields.push(("className".to_owned(), Out::text(class)));
        }
        let named = self.field_id(id);
        fields.extend(named.map(|(name, named)| (name.to_owned(), named)));
        fields.extend(self.stated(id, "", false));
        Out::Fields(fields)
    }

    /// An instance in a model file. The one at the top is called after the file.
    fn model(&self, id: Ref, is_top: bool) -> Out {
        let instance = self.get(id);
        let mut fields = vec![("className".to_owned(), Out::text(&instance.class))];
        if is_top {
            let named = self.field_id(id);
            fields.extend(named.map(|(name, named)| (name.to_owned(), named)));
        } else {
            fields.insert(0, ("name".to_owned(), Out::text(&instance.name)));
        }
        fields.extend(self.stated(id, "", !is_top));
        let children = instance.children().iter();
        let children = Out::Items(children.map(|child| self.model(*child, false)).collect());
        if !children.is_empty() {
            fields.push(("children".to_owned(), children));
        }
        Out::Fields(fields)
    }

    fn binary(&self, id: Ref) -> Result<Vec<u8>, String> {
        let mut file = WeakDom::new(InstanceBuilder::new("Folder"));
        let top = self.copy_into(id, &mut file);
        write_dom(&file, &[top], Format::Binary)
    }

    /// Puts a copy of an instance in the tree of a binary file, with no parent yet.
    pub(crate) fn copy_into(&self, id: Ref, file: &mut WeakDom) -> Ref {
        let top = self.dom.clone_into_external(id, file);
        let mut left = vec![(id, top)];
        while let Some((ours, copy)) = left.pop() {
            let attributes = self.all_attributes(ours, true);
            let is_read = self.attributes(ours).is_some() || !attributes.is_empty();
            let links = self.links.get(&ours);
            let class = self.class(ours);
            let Some(instance) = file.get_by_ref_mut(copy) else {
                continue;
            };
            let children = self.get(ours).children().iter().copied();
            left.extend(children.zip(instance.children().iter().copied()));
            instance.properties.retain(|stored, _| {
                let name = script_name(class, stored).unwrap_or(stored);
                let linked = links.is_some_and(|links| links.iter().any(|(by, _)| by == name));
                !LEFT.contains(&name) && !linked
            });
            if is_read {
                let property = "Attributes".into();
                instance.properties.insert(property, attributes.into());
            }
        }
        top
    }
}

/// For instances that are put in a project that is there.
impl<'a> Writer<'a> {
    /// A writer of the instances at the top of a tree. Ids are given to `named`, which
    /// something outside refers to, and `outside` are the references to what is there.
    pub(crate) fn of_some(
        dom: &'a WeakDom,
        classes: &'a ClassDb,
        named: HashSet<Ref>,
        outside: HashMap<Ref, Vec<(String, String)>>,
        salt: &str,
    ) -> Writer<'a> {
        let mut writer = Writer {
            named,
            outside,
            salt: salt.to_owned(),
            ..Writer::new(dom, classes)
        };
        writer.look(dom.root().children());
        writer
    }

    /// Finds the references among them. `models` are those that are to be in a binary file
    /// that is there.
    pub(crate) fn join(&mut self, models: &[Ref]) {
        let mut tops = self.dom.root().children().to_vec();
        for top in models {
            let within = self.dom.descendants_of(*top);
            let within = within.map(|within| (within.referent(), *top));
            self.unit.extend(within);
        }
        tops.retain(|top| !models.contains(top));
        self.find_units_in(tops);
        self.link(self.dom.root().children());
    }

    /// Whether an instance can be in a `.model.json` with all that is in it.
    pub(crate) fn fits_json(&self, id: Ref) -> bool {
        let under = self.under[&id];
        !under.scripts && !under.binary && under.height < DEEPEST
    }

    pub(crate) fn id(&self, id: Ref) -> Option<&str> {
        self.ids.get(&id).map(String::as_str)
    }

    /// An instance as an item of the `children` of another.
    pub(crate) fn child(&self, id: Ref) -> Out {
        self.model(id, false)
    }

    /// The files of these instances in a folder where these names are taken, by their paths
    /// from there.
    pub(crate) fn files_beside(
        &mut self,
        children: &[Ref],
        taken: HashSet<String>,
    ) -> BTreeMap<PathBuf, Vec<u8>> {
        self.folder_beside("", children, taken);
        let files = std::mem::take(&mut self.files).into_iter();
        let within = files.map(|(path, bytes)| {
            let path = path.to_string_lossy();
            (PathBuf::from(path.trim_start_matches('/')), bytes)
        });
        within.collect()
    }

    pub(crate) fn notes(self) -> Vec<String> {
        self.notes
    }
}

/// The folder that the files of a service are in, from the project's own.
pub(crate) fn folder_of(class: &str, name: &str) -> String {
    let is_service = database().classes.contains_key(class) && class == name;
    let part = match CODE.contains(&class) || !is_service {
        true => "src",
        false => "world",
    };
    format!("{part}/{name}")
}

/// Whether it is a `Script` that only a plugin runs, which its file's ending says.
fn is_plugin(script: &Instance) -> bool {
    let items = database().enums.get("RunContext").map(|of| &of.items);
    let plugin = items.and_then(|items| items.get("Plugin")).copied();
    let context = script.properties.get(&"RunContext".into());
    script.class.as_str() == "Script"
        && matches!(context, Some(Variant::Enum(item)) if Some(item.to_u32()) == plugin)
}

fn script_ending(instance: &Instance) -> Option<&'static str> {
    Some(match instance.class.as_str() {
        "Script" if is_plugin(instance) => ".plugin.luau",
        "Script" => ".server.luau",
        "LocalScript" => ".client.luau",
        "ModuleScript" => ".luau",
        _ => return None,
    })
}

/// A script's text, with the line ends it is read back with.
fn source(script: &Instance) -> Vec<u8> {
    match script.properties.get(&"Source".into()) {
        Some(Variant::String(text)) => text.replace("\r\n", "\n").into_bytes(),
        _ => Vec::new(),
    }
}
