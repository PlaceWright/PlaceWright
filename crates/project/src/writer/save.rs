//! Saving a place that was changed after it was opened from a project folder.
//!
//! What is to be in the files is always worked out from what was in them when the place was
//! opened and from what is different in the place since, and never from an earlier save. So a
//! change that is taken back leaves the files as they were, letter for letter, and where
//! each instance came from stays true for as long as the place is open.
//!
//! An instance that was changed in place, renamed or moved to another folder keeps its
//! files. Any other that is new to where it is, is taken out of the files it was in and
//! written as a new one would be.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use placewright_classdata::names::replaced_by;
use placewright_classdata::script_name;
use placewright_core::{ClassDb, DataModel, InstanceId, Value};
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{Ref, Variant};
use sha2::{Digest, Sha256};

use super::changes::{
    changed_by_another, in_model, in_project, is_meta, is_node, stamp, Changes, Stamps,
};
use super::disk::{self, small};
use super::folder::{folder_of, Writer};
use super::names::can_be;
use super::variant::variant;
use crate::open::absolute;
use crate::reader::{inferred, ID};
use crate::rules::by_ending;
use crate::source::{Place, Source, Step};
use crate::views::hold;
use crate::{Opened, Problem};

/// What is different in a place since it was opened.
#[derive(Clone, Debug, Default)]
pub struct Changed {
    /// Each property that has another value, by the name it is stored under, and `Name`.
    pub properties: Vec<(InstanceId, Rc<str>)>,
    /// The parent each instance had that has another now. A new one had none.
    pub parents: HashMap<InstanceId, Option<InstanceId>>,
}

/// The files of a place that is open from a project folder.
pub struct Files {
    /// The project's own file.
    project: PathBuf,
    sources: HashMap<InstanceId, Source>,
    dom: WeakDom,
    instances: HashMap<InstanceId, Ref>,
    stamps: Rc<Stamps>,
    /// The files that are in more than one place of the tree: a change in one is made in all.
    twice: HashSet<Rc<Path>>,
    /// What was in each file that was looked at when the place was opened.
    known: HashMap<PathBuf, Option<Vec<u8>>>,
    /// What was written since, in each file where that is something else.
    written: HashMap<PathBuf, Written>,
    /// The folders that saving made, and those it took away.
    made: BTreeSet<PathBuf>,
    removed: BTreeSet<PathBuf>,
    /// Makes the ids given here others than those of another time.
    salt: String,
}

struct Written {
    now: Option<Vec<u8>>,
    /// Whether the file was there when the place was opened.
    was_there: bool,
}

/// What saving would do.
pub struct Plan {
    /// What is to be in each file that is other than when the place was opened.
    files: BTreeMap<PathBuf, Option<Vec<u8>>>,
    /// Folders to take away, where nothing is left in them.
    gone: Vec<PathBuf>,
    /// What cannot be saved. The rest is.
    pub problems: Vec<Problem>,
}

/// What becomes of an instance that is in the place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// It stays in its files, which may go elsewhere.
    Stays,
    /// It is written as a new one.
    New,
}

/// Files that go elsewhere.
struct Move {
    /// The file or folder, and the folder it goes to, both by their places at opening.
    from: PathBuf,
    folder: PathBuf,
    name: String,
}

/// How an instance takes children in.
enum Way {
    Folder(PathBuf),
    Json(Rc<Path>, Vec<Step>),
    Model(PathBuf, Vec<usize>),
    /// A node of a project file that has no folder yet, or none at all.
    Node,
}

enum No {
    /// It can once this instance is written anew.
    Rewrite(InstanceId),
    Never(Problem),
}

impl Files {
    /// The files of a place that was just opened, whose sources and stated values are taken
    /// for it. None for a place file by itself.
    pub fn new(project: &Path, opened: &mut Opened) -> Option<Files> {
        let stated = opened.stated.take()?;
        let files = opened.files.iter().filter(|path| !path.is_dir());
        let stamps = files.map(|path| (path.clone(), stamp(path))).collect();
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let now = now.map(|since| since.as_nanos()).unwrap_or_default();
        let mut first: HashMap<&crate::Origin, InstanceId> = HashMap::new();
        let mut twice = HashSet::new();
        for (id, source) in &opened.sources {
            for origin in source.origins() {
                let is_name = matches!(origin.place, Place::FileName | Place::JsonName(_));
                if !is_name && first.insert(origin, *id).is_some_and(|other| other != *id) {
                    twice.insert(origin.file.clone());
                }
            }
        }
        Some(Files {
            twice,
            project: absolute(&crate::project_file(project)),
            sources: std::mem::take(&mut opened.sources),
            dom: stated.dom,
            instances: stated.instances,
            stamps: Rc::new(stamps),
            known: HashMap::new(),
            written: HashMap::new(),
            made: BTreeSet::new(),
            removed: BTreeSet::new(),
            salt: format!("{now}\0{}\0", std::process::id()),
        })
    }

    /// Where an instance came from.
    pub fn source(&self, id: InstanceId) -> Option<&Source> {
        self.sources.get(&id)
    }

    /// Works out what is to be in the files. Nothing is written.
    pub fn plan(&mut self, model: &DataModel, changed: &Changed) -> Plan {
        let classes = model.class_db().clone();
        let known = std::mem::take(&mut self.known);
        let cases = self.stamps.keys().chain(self.written.keys());
        let cases = cases.map(|path| small(path)).collect();
        let changes = Changes::over(&classes, known, self.stamps.clone(), cases);
        let mut saving = Saving::new(self, model, &classes, changed, changes);
        saving.run();
        let Saving {
            changes,
            gone,
            mut problems,
            ..
        } = saving;
        let done = changes.finish();
        self.known = done.known;
        problems.dedup();
        Plan {
            files: done.files,
            gone,
            problems,
        }
    }

    /// What is in a file now, by what was read and written.
    fn on_disk(&self, file: &Path) -> Option<&Vec<u8>> {
        match self.written.get(file) {
            Some(written) => written.now.as_ref(),
            None => self.known.get(file).and_then(Option::as_ref),
        }
    }

    /// What each file is to hold that holds something else.
    fn todo(&self, plan: &Plan) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        let all: BTreeSet<&PathBuf> = plan.files.keys().chain(self.written.keys()).collect();
        let wanted = |path: &PathBuf| {
            let new = plan.files.get(path).or_else(|| self.known.get(path));
            new.cloned().flatten()
        };
        let all = all.into_iter().map(|path| (path.clone(), wanted(path)));
        all.filter(|(path, new)| self.on_disk(path) != new.as_ref())
            .collect()
    }

    /// Whether the files hold all of a plan already.
    pub fn is_written(&self, plan: &Plan) -> bool {
        plan.problems.is_empty() && self.todo(plan).is_empty()
    }

    /// Keeps in a file what saving would write, for [`Recovered`](super::Recovered).
    ///
    /// `place` is the whole place as [`whole_place`](super::whole_place) gives it, where
    /// there is something that saving would leave out.
    pub fn keep(&self, plan: &Plan, place: Option<&[u8]>, to: &Path) -> Result<(), Problem> {
        let todo = self.todo(plan);
        let all = todo.iter().map(|(path, new)| {
            let now = self.on_disk(path).map(Vec::as_slice);
            (path.as_path(), now, new.as_deref())
        });
        super::recovery::keep(to, place, all)
    }

    /// Writes what differs from what is in the files. Nothing is written if something else
    /// changed one of them. Gives the files that were made, changed or removed.
    pub fn write(&mut self, plan: &Plan) -> Result<Vec<PathBuf>, Problem> {
        let mut todo = self.todo(plan);
        // Where only the case of a name changes, both are one file to Windows.
        let going = todo.iter().filter(|(_, new)| new.is_none());
        let going: HashMap<String, PathBuf> =
            going.map(|(path, _)| (small(path), path.clone())).collect();
        for (path, _) in &todo {
            let there = disk::read(path)?;
            let is_same = there.as_ref() == self.on_disk(path);
            let other = going.get(&small(path)).filter(|other| *other != path);
            if !is_same && !other.is_some_and(|other| there.as_ref() == self.on_disk(other)) {
                return Err(changed_by_another(path));
            }
        }
        let removed = std::mem::take(&mut self.removed).into_iter();
        let is_gone = |folder: &PathBuf| plan.gone.iter().any(|gone| folder.starts_with(gone));
        let (removed, back): (BTreeSet<PathBuf>, BTreeSet<PathBuf>) = removed.partition(is_gone);
        self.removed = removed;
        disk::in_order(&mut todo, Option::is_some);
        let mut done = Vec::new();
        let mut is_cleared = false;
        for (path, bytes) in todo {
            match &bytes {
                Some(bytes) => {
                    if !is_cleared {
                        // A folder keeps the letters it was made with for as long as it is
                        // there.
                        is_cleared = true;
                        self.take_away_folders(plan);
                    }
                    let above = path.ancestors().skip(1);
                    let new = above.take_while(|folder| !folder.exists());
                    let new = new.filter(|folder| !back.contains(*folder));
                    self.made.extend(new.map(Path::to_owned));
                    if path.is_dir() {
                        take_away_empty(&path, &mut self.removed);
                    }
                    disk::replace(&path, bytes)?;
                }
                None => disk::remove(&path)?,
            }
            let first = self.known.get(&path);
            if first == Some(&bytes) {
                self.written.remove(&path);
            } else {
                let was_there = first.is_some_and(Option::is_some);
                let now = bytes;
                let written = Written { now, was_there };
                self.written.insert(path.clone(), written);
            }
            done.push(path);
        }
        self.take_away_folders(plan);
        for folder in back {
            // Where it cannot be made, so can no file in it, which was told of.
            let _ = fs::create_dir_all(&folder);
        }
        Ok(done)
    }

    /// Takes away the folders that are to go and those that saving made, where nothing is
    /// left in them.
    fn take_away_folders(&mut self, plan: &Plan) {
        for folder in &plan.gone {
            take_away_empty(folder, &mut self.removed);
        }
        // One that saving made was not there at first, and is not put back.
        let made = &mut self.made;
        self.removed.retain(|folder| !made.remove(folder));
        // Those within others come after them, and go first.
        let made = self.made.iter().rev();
        let left: BTreeSet<PathBuf> = made
            .filter(|folder| fs::remove_dir(folder).is_err() && folder.exists())
            .cloned()
            .collect();
        self.made = left;
    }

    /// Every file under a folder as it was when the place was opened.
    fn files_at_first(&self, folder: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        // A folder that cannot be read is told of when a file in it is.
        let _ = disk::files_in(folder, &mut found);
        if folder.is_file() {
            found.push(folder.to_owned());
        }
        let ours = self.written.iter().filter(|(_, of)| !of.was_there);
        let ours: HashSet<String> = ours.map(|(path, _)| small(path)).collect();
        // By what it is called, in letters of either size, it is one of those at first or not.
        let is_first = |path: &PathBuf| {
            let own = self.written.get(path).map(|of| of.was_there);
            own.unwrap_or_else(|| self.stamps.contains_key(path) || !ours.contains(&small(path)))
        };
        found.retain(is_first);
        let written = self.written.iter();
        let gone = written.filter(|(path, of)| of.was_there && path.starts_with(folder));
        found.extend(gone.map(|(path, _)| path.clone()));
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// Whether one of the files in a folder is of a git repository's own.
fn has_repository(folder: &Path, files: &[PathBuf]) -> bool {
    let mut inside = files
        .iter()
        .filter_map(|file| file.strip_prefix(folder).ok());
    inside.any(|file| file.components().any(|part| part.as_os_str() == ".git"))
}

/// Takes away the empty folders in a folder, and it where it is one.
fn take_away_empty(folder: &Path, removed: &mut BTreeSet<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            take_away_empty(&entry.path(), removed);
        }
    }
    if fs::remove_dir(folder).is_ok() {
        removed.insert(folder.to_owned());
    }
}

/// What a file's or folder's name is without its ending.
fn stem(name: &str) -> &str {
    by_ending(name).map_or(name, |(_, stem)| stem)
}

/// Changes that need no meta file: to a script's text, and a name.
const IN_TEXT: [&str; 2] = ["Source", "Name"];

/// A file's path without its ending.
fn without_ending(file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    file.with_file_name(stem(&name))
}

/// The file or folder directly in `folder` that a path is of.
fn entry(folder: &Path, path: &Path) -> Option<String> {
    let first = path.strip_prefix(folder).ok()?.components().next()?;
    Some(first.as_os_str().to_str()?.to_owned())
}

/// One working out of what is to be in the files.
struct Saving<'s> {
    files: &'s Files,
    model: &'s DataModel,
    classes: &'s ClassDb,
    changed: &'s Changed,
    changes: Changes<'s>,
    fates: HashMap<InstanceId, Fate>,
    /// Instances in the tree's order, each after its parent.
    order: Vec<InstanceId>,
    /// What each instance that stays is given, in order.
    added: Vec<(InstanceId, Vec<InstanceId>)>,
    moves: Vec<Move>,
    /// Instances that are written anew though they could be found, and those that cannot be
    /// put where they now are.
    anew: HashSet<InstanceId>,
    refused: HashSet<InstanceId>,
    /// The places of instances that had no file, and of nodes that got a folder.
    sources: HashMap<InstanceId, Source>,
    /// The folders that are in more than one place of the tree.
    shared: HashSet<PathBuf>,
    /// Each file and folder that a project file names, after that project file.
    named: Vec<(Rc<Path>, PathBuf)>,
    /// How many files of instances have one name but for the ending, by their folder and that
    /// name. A meta file beside them is of all of them.
    twins: HashMap<PathBuf, HashSet<Rc<Path>>>,
    /// Values of what is written anew that no file has a form for.
    unsaid: Vec<(InstanceId, String)>,
    gone: Vec<PathBuf>,
    problems: Vec<Problem>,
}

impl<'s> Saving<'s> {
    fn new(
        files: &'s Files,
        model: &'s DataModel,
        classes: &'s ClassDb,
        changed: &'s Changed,
        changes: Changes<'s>,
    ) -> Saving<'s> {
        let (mut seen, mut shared) = (HashSet::new(), HashSet::new());
        for folder in files.sources.values().filter_map(|of| of.folder.as_ref()) {
            if !seen.insert(folder) {
                shared.insert(folder.clone());
            }
        }
        let mut named = Vec::new();
        let mut twins: HashMap<PathBuf, HashSet<Rc<Path>>> = HashMap::new();
        for origin in files.sources.values().flat_map(Source::origins) {
            if !is_meta(&origin.file) {
                let name = without_ending(&origin.file);
                twins.entry(name).or_default().insert(origin.file.clone());
            }
        }
        for source in files.sources.values() {
            // The tree of a project that another names is a node too, and is what is named.
            let names = |of: &&crate::Origin| {
                is_node(of) && matches!(&of.place, Place::Json(steps) if steps.len() > 1)
            };
            let (nodes, own): (Vec<_>, Vec<_>) = source.origins().iter().partition(names);
            if let Some(node) = nodes.first() {
                let own = own.into_iter().map(|origin| origin.file.to_path_buf());
                let all = own.chain(source.folder.clone());
                named.extend(all.map(|path| (node.file.clone(), path)));
            }
        }
        Saving {
            files,
            model,
            classes,
            changed,
            changes,
            fates: HashMap::new(),
            order: Vec::new(),
            added: Vec::new(),
            moves: Vec::new(),
            anew: HashSet::new(),
            refused: HashSet::new(),
            sources: HashMap::new(),
            shared,
            named,
            twins,
            unsaid: Vec::new(),
            gone: Vec::new(),
            problems: Vec::new(),
        }
    }

    fn source(&self, id: InstanceId) -> Option<&Source> {
        let own = self.sources.get(&id);
        own.or_else(|| self.files.sources.get(&id))
    }

    fn class(&self, id: InstanceId) -> Rc<str> {
        self.model.class_name(id).unwrap_or_else(|_| "".into())
    }

    fn name(&self, id: InstanceId) -> Rc<str> {
        self.model.name(id).unwrap_or_else(|_| "".into())
    }

    fn stays(&self, id: InstanceId) -> bool {
        self.fates.get(&id) == Some(&Fate::Stays)
    }

    fn note<T>(&mut self, done: Result<T, Problem>) -> Option<T> {
        match done {
            Ok(done) => Some(done),
            Err(why) => {
                self.problems.push(why);
                None
            }
        }
    }

    fn cannot(&self, id: InstanceId, what: &str, fix: &str) -> Problem {
        let path = self.model.full_name(id).unwrap_or_default();
        let source = self.source(id).and_then(|source| source.origins().last());
        let file = source.map_or(&*self.files.project, |origin| &origin.file);
        Problem::new(file, None, format!("{path} {what}"), fix)
    }

    fn run(&mut self) {
        // What is in each instance that is written anew, by what it is in the tree there.
        let (dom, copies) = loop {
            self.look();
            let (dom, copies) = self.copies();
            if !self.find_ways(&dom, &copies) {
                break (dom, copies);
            }
        };
        for (id, name) in std::mem::take(&mut self.unsaid) {
            let why = self.formless(id, &name);
            self.problems.push(why);
        }
        self.find_nodes();
        self.set_properties();
        let mut outside: HashMap<Ref, Vec<(String, String)>> = HashMap::new();
        let mut inside: Vec<(InstanceId, Rc<str>, Option<Ref>)> = Vec::new();
        self.find_references(&copies, &mut outside, &mut inside);
        let named = inside.iter().filter_map(|(.., to)| *to).collect();
        let salt = self.files.salt.clone();
        let classes = self.classes;
        let mut writer = Writer::of_some(&dom, classes, named, outside, &salt);
        let in_models: Vec<Ref> = self
            .added
            .iter()
            .filter(|(parent, _)| matches!(self.way(*parent), Ok(Way::Model(..))))
            .flat_map(|(_, children)| children.iter().map(|child| copies[child]))
            .collect();
        writer.join(&in_models);
        for (holder, name, to) in inside {
            let id = to.and_then(|to| writer.id(to)).map(str::to_owned);
            let class = self.class(holder);
            if let Some(source) = self.source(holder).cloned() {
                let can = self.states_twice(holder, &source, &name);
                let done = can.and_then(|()| self.changes.refer_by_id(&source, &class, &name, id));
                self.note(done);
            }
        }
        let cut = self.cut();
        for id in &cut {
            let folder = self.files.sources[id].folder.as_ref();
            let has = |folder: &PathBuf| has_repository(folder, &self.files.files_at_first(folder));
            if folder.is_some_and(has) {
                let what = "has a folder with a git repository of its own, which is not taken away";
                let why = self.cannot(*id, what, "Take the folder away by hand");
                self.problems.push(why);
            }
        }
        let out: HashSet<PathBuf> = self.files_out(&cut).into_iter().collect();
        // Before what comes, which may be in files of the same names.
        for file in &out {
            let done = self.changes.put(file, None);
            self.note(done);
        }
        // What comes is put after what is there, which then still is where it was.
        self.add(&mut writer, &copies, &out);
        self.take_out(&cut, &out);
        for what in writer.notes() {
            let fix = "Look at it after the place is opened again";
            self.problems
                .push(Problem::new(&self.files.project, None, what, fix));
        }
        self.rename_nodes();
        self.move_files();
        self.keep_folders(&cut);
        let late = self.changes.settle();
        self.problems.extend(late);
    }

    // What becomes of each instance.

    /// Finds what stays, what moves and what is new.
    fn look(&mut self) {
        self.fates.clear();
        self.order.clear();
        self.added.clear();
        self.moves.clear();
        let mut left: Vec<(InstanceId, Fate)> = Vec::new();
        let services = self.model.children(self.model.root()).unwrap_or_default();
        left.extend(services.into_iter().rev().map(|id| (id, Fate::Stays)));
        while let Some((id, fate)) = left.pop() {
            self.fates.insert(id, fate);
            self.order.push(id);
            let children = self.model.children(id).unwrap_or_default();
            if fate == Fate::New {
                left.extend(children.into_iter().rev().map(|child| (child, Fate::New)));
                continue;
            }
            let (mut staying, mut new) = (Vec::new(), Vec::new());
            for child in children {
                match self.can_stay(child, id) {
                    true => staying.push(child),
                    false => new.push(child),
                }
            }
            left.extend(staying.into_iter().rev().map(|child| (child, Fate::Stays)));
            left.extend(new.iter().rev().map(|child| (*child, Fate::New)));
            new.retain(|child| !self.refused.contains(child));
            if !new.is_empty() {
                self.added.push((id, new));
            }
        }
    }

    /// Whether an instance keeps its files in a parent that stays, and if they go elsewhere
    /// for that, where.
    fn can_stay(&mut self, id: InstanceId, parent: InstanceId) -> bool {
        let was = self.changed.parents.get(&id).copied();
        let Some(source) = self.files.sources.get(&id) else {
            // One that the loader made is in no file, and one that is new had no parent.
            return was.is_none();
        };
        if self.refused.contains(&id) {
            return true;
        }
        if self.anew.contains(&id) {
            return false;
        }
        let is_named_so = |id: InstanceId| {
            let mut all = self.changed.properties.iter();
            all.any(|(of, name)| *of == id && &**name == "Name")
        };
        if self.has_twin(source) {
            // What the meta file says it says of the others too.
            let mut all = self.changed.properties.iter();
            let has_meta = source.origins().iter().any(|origin| is_meta(&origin.file));
            let goes = was.is_some() || is_named_so(id);
            if goes && has_meta || all.any(|(of, name)| *of == id && !IN_TEXT.contains(&&**name)) {
                return false;
            }
        }
        let by_file = source
            .of("Name")
            .is_none_or(|origin| matches!(origin.place, Place::FileName | Place::File));
        let renamed = by_file && is_named_so(id);
        if was.is_none() && !renamed {
            return true;
        }
        let from = was.unwrap_or(Some(parent));
        let from = from.and_then(|from| self.files.sources.get(&from)?.folder.clone());
        let to = self.files.sources.get(&parent);
        let to = to.and_then(|to| to.folder.clone());
        let (Some(from), Some(to)) = (from, to) else {
            return false;
        };
        if self.shared.contains(&from) || self.shared.contains(&to) {
            return false;
        }
        let is_own = |origin: &crate::Origin| {
            let is_whole = match &origin.place {
                Place::Json(steps) => steps.is_empty() || (in_project(steps) && steps.len() == 1),
                Place::Model(way) => way.is_empty(),
                _ => true,
            };
            is_whole && origin.file.starts_with(&from) && *origin.file != *from
        };
        if !source.origins().iter().all(is_own) {
            return false;
        }
        let entries = source.origins().iter();
        let entries: BTreeSet<String> = entries
            .filter_map(|origin| entry(&from, &origin.file))
            .collect();
        let new = self.name(id);
        let mut moves = Vec::new();
        for old in entries {
            let whole = from.join(&old);
            // A project file that is not in it would name what is no longer there.
            let mut named = self.named.iter();
            if named.any(|(by, path)| path.starts_with(&whole) && !by.starts_with(&whole)) {
                return false;
            }
            let mut inside = source.origins().iter().map(|origin| &*origin.file);
            let is_folder = source
                .folder
                .as_ref()
                .is_some_and(|of| of.starts_with(&whole))
                || inside.any(|file| file.starts_with(&whole) && *file != *whole);
            let (own, ending) = match is_folder {
                true => (old.as_str(), ""),
                false => old.split_at(stem(&old).len()),
            };
            let name = match renamed {
                true if !ending.starts_with(".meta.") && !can_be(&new, ending) => return false,
                true => format!("{new}{ending}"),
                false => format!("{own}{ending}"),
            };
            moves.push(Move {
                from: whole,
                folder: to.clone(),
                name,
            });
        }
        if moves.is_empty() {
            return false;
        }
        self.moves.extend(moves);
        true
    }

    /// Why what is said of an instance in a file cannot be changed, if that is in another
    /// place of the tree too.
    fn twice(&self, id: InstanceId, file: &Path) -> Result<(), Problem> {
        match self.files.twice.contains(file) {
            true => Err(self.cannot(
                id,
                "is in a file that is in another place of the tree too, where what is done here \
                 would be done as well",
                "Name the file, or the folder it is in, once in the project file",
            )),
            false => Ok(()),
        }
    }

    /// The same of a property, which is stated somewhere or is going to be.
    fn states_twice(&self, id: InstanceId, source: &Source, name: &str) -> Result<(), Problem> {
        let origins = source.origins();
        let node = origins.last().filter(|last| is_node(last));
        let home = node.or_else(|| origins.iter().find(|origin| !is_node(origin)));
        let home = source.of(name).or_else(|| home.cloned());
        home.map_or(Ok(()), |home| self.twice(id, &home.file))
    }

    /// Whether a node that has no folder can be given one.
    fn can_have_folder(&self, id: InstanceId) -> Result<(), No> {
        let mut at = Some(id);
        let root = self.model.root();
        let node = loop {
            match at.filter(|at| *at != root) {
                None => return Ok(()),
                Some(one) => match self.source(one) {
                    Some(source) => break source.origins().iter().rev().find(|of| is_node(of)),
                    None => at = self.model.parent(one).ok().flatten(),
                },
            }
        };
        let Some(node) = node else { return Ok(()) };
        self.twice(id, &node.file).map_err(No::Never)?;
        let beside = node.file.parent().map(Path::to_owned);
        let mut sources = self.files.sources.values();
        match sources.any(|source| source.folder.is_some() && source.folder == beside) {
            true => Err(No::Never(self.cannot(
                id,
                "has no folder, and one beside its project file would be in the tree itself",
                "Name a folder for it in the project file",
            ))),
            false => Ok(()),
        }
    }

    /// Whether there is another file that a meta file of this one's would be of.
    fn has_twin(&self, source: &Source) -> bool {
        let file = source.origins().iter().find(|of| of.place == Place::File);
        let file = file.filter(|of| source.folder.as_deref() != Some(&*of.file));
        let is_by_itself = !source.origins().iter().any(is_node);
        let twins = file.and_then(|of| self.twins.get(&without_ending(&of.file)));
        is_by_itself && twins.is_some_and(|all| all.len() > 1)
    }

    /// How an instance that stays takes children in.
    fn way(&self, id: InstanceId) -> Result<Way, No> {
        let Some(source) = self.source(id) else {
            return self.can_have_folder(id).map(|()| Way::Node);
        };
        let never = |what: &str, fix: &str| Err(No::Never(self.cannot(id, what, fix)));
        if let Some(folder) = &source.folder {
            if self.shared.contains(folder) {
                return never(
                    "has a folder that is in another place of the tree too, where what is done \
                     here would be done as well",
                    "Name the folder once in the project file",
                );
            }
            return Ok(Way::Folder(folder.clone()));
        }
        if let Some((file, way)) = in_model(source) {
            if file.extension().is_some_and(|ending| ending == "rbxm") {
                self.twice(id, &file).map_err(No::Never)?;
                return Ok(Way::Model(file, way));
            }
            return never(
                "is in a model in XML, which is not changed",
                "Save the model as a `.rbxm`, or as a `.model.json`",
            );
        }
        let own = source.origins().iter().filter(|origin| !is_node(origin));
        for origin in own {
            match &origin.place {
                Place::Json(steps) if !is_meta(&origin.file) => {
                    if origin.file.to_string_lossy().ends_with(".jsonc") {
                        return never(
                            "is in a file that ends in `.jsonc`, which is not changed",
                            "Rename the file to end in `.json`",
                        );
                    }
                    self.twice(id, &origin.file).map_err(No::Never)?;
                    return Ok(Way::Json(origin.file.clone(), steps.clone()));
                }
                Place::File => {
                    let ending = origin.file.extension().and_then(|ending| ending.to_str());
                    let is_text = matches!(ending, Some("lua" | "luau" | "txt"));
                    if is_text && source.origins().iter().all(|origin| !is_node(origin)) {
                        return Err(No::Rewrite(id));
                    }
                    return never(
                        "is made by a file that can have nothing in it",
                        "Put it in a folder",
                    );
                }
                _ => {}
            }
        }
        if source.origins().iter().any(is_node) && source.without_path {
            return self.can_have_folder(id).map(|()| Way::Node);
        }
        never(
            "is made by files that do not say what is in it",
            "Put it in a folder",
        )
    }

    /// Whether every new instance can be put where it is. Where one cannot, what has to be
    /// different is written down, and true is given: all is to be looked at again.
    fn find_ways(&mut self, dom: &WeakDom, copies: &HashMap<InstanceId, Ref>) -> bool {
        let mut again = false;
        let none = (HashSet::new(), HashMap::new());
        let writer = Writer::of_some(dom, self.classes, none.0, none.1, "");
        for (parent, children) in std::mem::take(&mut self.added) {
            let no = match self.way(parent) {
                Ok(Way::Json(file, _)) => {
                    let fits = |child: &InstanceId| writer.fits_json(copies[child]);
                    if children.iter().all(fits) {
                        continue;
                    }
                    self.top_of(&file, parent)
                }
                Ok(_) => continue,
                Err(no) => no,
            };
            again = true;
            match no {
                No::Rewrite(id) if self.refused.contains(&id) => {
                    let what = "has something new in it, and could not be written anew for that";
                    let why = self.cannot(id, what, "Put that somewhere else");
                    self.problems.push(why);
                    self.refused.extend(children);
                }
                No::Rewrite(id) => {
                    self.anew.insert(id);
                }
                No::Never(why) => {
                    self.problems.push(why);
                    self.refused.extend(children);
                }
            }
        }
        if !again {
            again = self.names_clash();
        }
        if !again {
            self.added = self.added_again();
        }
        again
    }

    /// The new children of each instance that stays.
    fn added_again(&self) -> Vec<(InstanceId, Vec<InstanceId>)> {
        let staying = self.order.iter().filter(|id| self.stays(**id));
        let new = |id: &InstanceId| {
            let children = self.model.children(*id).unwrap_or_default().into_iter();
            let new = children.filter(|child| {
                self.fates.get(child) == Some(&Fate::New) && !self.refused.contains(child)
            });
            (*id, new.collect::<Vec<_>>())
        };
        staying
            .map(new)
            .filter(|(_, new)| !new.is_empty())
            .collect()
    }

    /// The instance a whole model file is of, if it can be written anew.
    fn top_of(&self, file: &Path, within: InstanceId) -> No {
        let is_top = |source: &Source| {
            let mut origins = source.origins().iter();
            origins.any(|origin| *origin.file == *file && origin.place == Place::Json(Vec::new()))
        };
        let top = self.files.sources.iter().find(|(_, of)| is_top(of));
        match top {
            Some((top, of)) if !of.origins().iter().any(is_node) && self.may_go(*top) => {
                No::Rewrite(*top)
            }
            _ => No::Never(self.cannot(
                within,
                "is in a `.model.json` that the project file names, which can have no scripts \
                 in it",
                "Name a folder there",
            )),
        }
    }

    fn may_go(&self, id: InstanceId) -> bool {
        self.stays(id) && self.model.parent(id).ok().flatten() != Some(self.model.root())
    }

    /// Whether files that go elsewhere would have the name of another there. Their instances
    /// are to be written anew, and so get names of their own.
    fn names_clash(&mut self) -> bool {
        if self.moves.is_empty() {
            return false;
        }
        let out: HashSet<PathBuf> = self.files_out(&self.cut()).into_iter().collect();
        let folders: BTreeSet<PathBuf> = self.moves.iter().map(|of| of.folder.clone()).collect();
        let mut clashing = Vec::new();
        for folder in folders {
            let mut taken = self.names_left(&folder, &out);
            let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
            for (at, of) in self.moves.iter().enumerate() {
                if of.folder == folder {
                    let key = stem(&of.name).to_lowercase();
                    // A script and its meta file are of one instance.
                    let same = by_name.get(&key).is_some_and(|other| {
                        let other = &self.moves[*other];
                        let old = |of: &Move| {
                            let name = of.from.file_name().unwrap_or_default();
                            (
                                of.from.parent().map(Path::to_owned),
                                stem(&name.to_string_lossy()).to_owned(),
                            )
                        };
                        old(other) == old(of)
                    });
                    if !same && !taken.insert(key.clone()) {
                        clashing.push(of.from.clone());
                    }
                    by_name.entry(key).or_insert(at);
                }
            }
        }
        let is_of = |id: &InstanceId| {
            let source = self.files.sources.get(id);
            source.is_some_and(|source| {
                let mut origins = source.origins().iter();
                origins.any(|origin| clashing.iter().any(|from| *origin.file == **from))
                    || source.folder.as_ref().is_some_and(|folder| {
                        clashing.contains(folder)
                            || folder
                                .parent()
                                .is_some_and(|it| clashing.iter().any(|from| from == it))
                    })
            })
        };
        let staying = self.order.iter().copied();
        let found: Vec<InstanceId> = staying
            .filter(|id| {
                (self.changed.parents.contains_key(id)
                    || self.changed.properties.iter().any(|(of, _)| of == id))
                    && self.stays(*id)
                    && is_of(id)
            })
            .collect();
        let before = self.anew.len();
        self.anew.extend(found);
        self.anew.len() > before
    }

    /// The names of what stays in a folder, without endings and in small letters.
    fn names_left(&self, folder: &Path, out: &HashSet<PathBuf>) -> HashSet<String> {
        let leaves = |path: &Path| {
            out.contains(path) || self.moves.iter().any(|of| path.starts_with(&of.from))
        };
        let files = self.files.files_at_first(folder).into_iter();
        let files = files.filter(|path| !leaves(path));
        let mut names: HashSet<String> = files
            .filter_map(|path| entry(folder, &path))
            .map(|name| stem(&name).to_lowercase())
            .collect();
        // A folder with nothing in it is an instance too.
        let staying = self.order.iter().filter(|id| self.stays(**id));
        let folders = staying.filter_map(|id| self.source(*id)?.folder.as_deref());
        let folders = folders.filter(|path| !leaves(path));
        names.extend(folders.filter_map(|path| Some(entry(folder, path)?.to_lowercase())));
        names
    }

    // What is written anew.

    /// The instances that are written anew, in a tree of their own.
    fn copies(&mut self) -> (WeakDom, HashMap<InstanceId, Ref>) {
        self.unsaid.clear();
        let mut dom = WeakDom::new(InstanceBuilder::new("Folder"));
        let mut copies: HashMap<InstanceId, Ref> = HashMap::new();
        let mut changed: HashMap<InstanceId, Vec<&Rc<str>>> = HashMap::new();
        for (id, name) in &self.changed.properties {
            changed.entry(*id).or_default().push(name);
        }
        let mut new: Vec<InstanceId> = self.order.clone();
        new.retain(|id| self.fates.get(id) == Some(&Fate::New) && !self.refused.contains(id));
        for id in &new {
            let class = self.class(*id);
            let parent = self.model.parent(*id).ok().flatten();
            let Some(parent) = parent else { continue };
            let parent = match copies.get(&parent) {
                Some(parent) => *parent,
                None if self.stays(parent) => dom.root_ref(),
                // It is in one that cannot be saved, which is told of.
                None => continue,
            };
            let builder = InstanceBuilder::new(&*class).with_name(&*self.name(*id));
            let copy = dom.insert(parent, builder);
            copies.insert(*id, copy);
            let Some(instance) = dom.get_by_ref_mut(copy) else {
                continue;
            };
            let raw = self.files.instances.get(id);
            let raw = raw.and_then(|raw| self.files.dom.get_by_ref(*raw));
            let names: Vec<&str> = match raw {
                Some(raw) => {
                    instance.properties = raw.properties.clone();
                    hold(instance, self.classes);
                    let changed = changed.get(id).into_iter().flatten();
                    changed.map(|name| &***name).collect()
                }
                None => {
                    let all = self.model.properties(*id).into_iter().flatten();
                    all.map(|(name, _)| name).collect()
                }
            };
            instance
                .properties
                .retain(|_, value| !matches!(value, Variant::Ref(_)));
            for name in names.into_iter().filter(|name| *name != "Name") {
                let is_it = |stored: &str| {
                    let stored = script_name(&class, stored).unwrap_or(stored);
                    stored == name || replaced_by(&class, stored).contains(&name)
                };
                instance.properties.retain(|stored, _| !is_it(stored));
                let value = self.model.set_value(*id, name).ok().flatten();
                let Some(value) = value.filter(|of| !matches!(of, Value::Nil | Value::Instance(_)))
                else {
                    continue;
                };
                match variant(&class, name, value) {
                    Some(value) => drop(instance.properties.insert(name.into(), value)),
                    None => self.unsaid.push((*id, name.to_owned())),
                }
            }
            if raw.is_none() {
                // A copy has the attributes of another, and is not that one.
                let attributes = instance.properties.get_mut(&"Attributes".into());
                if let Some(Variant::Attributes(attributes)) = attributes {
                    attributes.remove(ID);
                }
            }
        }
        // References among them; those to what stays are made by an id.
        for (id, copy) in &copies {
            let held = self.model.properties(*id).into_iter().flatten();
            for (name, value) in held {
                let Value::Instance(Some(to)) = value else {
                    continue;
                };
                if let (Some(to), Some(instance)) = (copies.get(to), dom.get_by_ref_mut(*copy)) {
                    instance.properties.insert(name.into(), Variant::Ref(*to));
                }
            }
        }
        (dom, copies)
    }

    // What stays in its files.

    /// Gives a node to each instance that is in no file and needs one.
    fn find_nodes(&mut self) {
        let wants: HashSet<InstanceId> = self
            .changed
            .properties
            .iter()
            .map(|(id, _)| *id)
            .chain(self.added.iter().map(|(parent, _)| *parent))
            .collect();
        for id in self.order.clone() {
            if self.stays(id) && self.source(id).is_none() && wants.contains(&id) {
                let done = self.make_node(id);
                self.note(done);
            }
        }
    }

    fn make_node(&mut self, id: InstanceId) -> Result<(), Problem> {
        let root = self.model.root();
        let parent = self.model.parent(id).ok().flatten().unwrap_or(root);
        let (file, mut steps) = if parent == root {
            self.top()
        } else {
            if self.source(parent).is_none() {
                self.make_node(parent)?;
            }
            let source = self.source(parent);
            let origins = source.into_iter().flat_map(Source::origins);
            let node = origins.rev().find(|origin| is_node(origin)).cloned();
            match node {
                Some(crate::Origin {
                    file,
                    place: Place::Json(steps),
                }) => (file, steps),
                _ => {
                    return Err(self.cannot(
                        id,
                        "is in no file of the project, and cannot be given one",
                        "Give it a node in the project file",
                    ))
                }
            }
        };
        let (name, class) = (self.name(id), self.class(id));
        let parent_class = self.class(parent);
        let is_known = inferred(&name, Some(&parent_class)) == Some(&*class);
        let class = (!is_known).then_some(&*class);
        self.changes.add_node(&file, &steps, &name, class)?;
        steps.push(Step::Field(name));
        let mut source = Source::default();
        source.add(file, Place::Json(steps));
        source.without_path = true;
        self.sources.insert(id, source);
        Ok(())
    }

    /// The project file's `tree`.
    fn top(&self) -> (Rc<Path>, Vec<Step>) {
        let origins = self.files.sources.values().flat_map(Source::origins);
        let tops = origins.filter_map(|origin| match &origin.place {
            Place::Json(steps) if in_project(steps) && steps.len() == 2 => Some(&origin.file),
            _ => None,
        });
        let services = self.model.children(self.model.root()).unwrap_or_default();
        let of_services: HashSet<Rc<Path>> = services
            .iter()
            .filter_map(|id| self.files.sources.get(id))
            .flat_map(Source::origins)
            .map(|origin| origin.file.clone())
            .collect();
        let found = tops.filter(|file| of_services.contains(*file)).min();
        let file = found.cloned();
        let file = file.unwrap_or_else(|| self.files.project.as_path().into());
        (file, vec![Step::from("tree")])
    }

    /// Writes the values that changed, one property of every instance after another: a file
    /// is then read again once for each, and not for each instance.
    fn set_properties(&mut self) {
        let mut all: Vec<(Rc<str>, InstanceId)> = Vec::new();
        let places: HashMap<InstanceId, usize> = self.order.iter().copied().zip(0..).collect();
        for (id, name) in &self.changed.properties {
            if self.stays(*id) {
                all.push((name.clone(), *id));
            }
        }
        all.sort_by_key(|(name, id)| (name.clone(), places.get(id).copied()));
        for (name, id) in all {
            let Some(source) = self.source(id).cloned() else {
                continue;
            };
            let class = self.class(id);
            let can = self.states_twice(id, &source, &name);
            if &*name != "Name" && self.note(can).is_none() {
                continue;
            }
            if &*name == "Name" {
                if let Some(place) = source.of("Name").map(|origin| origin.place) {
                    if matches!(place, Place::Json(_) | Place::Model(_))
                        && place != Place::Model(Vec::new())
                    {
                        let can = self.states_twice(id, &source, "Name");
                        let name = self.name(id);
                        let done = can.and_then(|()| self.changes.rename(&source, &name));
                        self.note(done);
                    }
                }
                continue;
            }
            let value = self.model.set_value(id, &name).ok().flatten().cloned();
            if matches!(value, Some(Value::Instance(_))) || self.is_reference(&class, &name) {
                continue;
            }
            let classes = self.classes;
            let views = source.stated().filter(|view| {
                let link = classes.link(&class, view);
                *view != &*name && link.is_some_and(|link| *link.stored == *name)
            });
            let views: Vec<String> = views.map(str::to_owned).collect();
            for view in views {
                let done = self.changes.unset(&source, &class, &view);
                self.note(done);
            }
            let done = match value.filter(|value| *value != Value::Nil) {
                None => self.changes.unset(&source, &class, &name),
                Some(value) => match variant(&class, &name, &value) {
                    Some(value) => self.changes.set(&source, &class, &name, &value),
                    None => Err(self.formless(id, &name)),
                },
            };
            self.note(done);
        }
    }

    fn formless(&self, id: InstanceId, name: &str) -> Problem {
        let what = format!("has a {name} that no file has a form for");
        self.cannot(id, &what, "Give it another value")
    }

    fn is_reference(&self, class: &str, name: &str) -> bool {
        let known = self.classes.property(class, name);
        known.is_some_and(|known| known.value_type == placewright_core::ValueType::Instance)
    }

    /// Names that are a node's own in a project file. Those within others first, since the
    /// way to them is by the names.
    fn rename_nodes(&mut self) {
        let mut all = Vec::new();
        for (id, name) in &self.changed.properties {
            if &**name != "Name" || !self.stays(*id) {
                continue;
            }
            let source = self.source(*id);
            let place = source.and_then(|source| source.of("Name"));
            if let Some(Place::JsonName(steps)) = place.map(|origin| origin.place) {
                all.push((steps.len(), *id));
            }
        }
        all.sort_unstable_by(|a, b| b.cmp(a));
        for (_, id) in all {
            self.changes.settle();
            if let Some(source) = self.source(id).cloned() {
                let can = self.states_twice(id, &source, "Name");
                let name = self.name(id);
                let done = can.and_then(|()| self.changes.rename(&source, &name));
                self.note(done);
            }
        }
    }

    // References.

    /// Writes the references that changed between instances that stay, and finds those that
    /// one which is written anew has to do with.
    fn find_references(
        &mut self,
        copies: &HashMap<InstanceId, Ref>,
        outside: &mut HashMap<Ref, Vec<(String, String)>>,
        inside: &mut Vec<(InstanceId, Rc<str>, Option<Ref>)>,
    ) {
        let mut changed: HashSet<(InstanceId, Rc<str>)> = HashSet::new();
        for (id, name) in &self.changed.properties {
            if self.is_reference(&self.class(*id), name) {
                changed.insert((*id, name.clone()));
            }
        }
        if changed.is_empty() && self.changed.parents.is_empty() && copies.is_empty() {
            return;
        }
        for holder in self.order.clone() {
            let stays = self.stays(holder);
            let held = self.model.properties(holder).into_iter().flatten();
            let mut held: Vec<(Rc<str>, Option<InstanceId>)> = held
                .filter_map(|(name, value)| match value {
                    Value::Instance(to) => Some((name.into(), *to)),
                    _ => None,
                })
                .collect();
            if stays {
                let cleared = changed.iter().filter(|(id, _)| *id == holder);
                let cleared = cleared.filter(|(_, name)| held.iter().all(|(of, _)| of != name));
                let cleared: Vec<_> = cleared.map(|(_, name)| (name.clone(), None)).collect();
                held.extend(cleared);
            }
            held.sort();
            for (name, to) in held {
                if stays {
                    let is_changed = changed.contains(&(holder, name.clone()));
                    match to {
                        Some(to) if self.stays(to) => {
                            if is_changed {
                                self.refer(holder, &name, to);
                            }
                        }
                        Some(to) => inside.push((holder, name, copies.get(&to).copied())),
                        None if is_changed => inside.push((holder, name, None)),
                        None => {}
                    }
                    continue;
                }
                let (Some(copy), Some(to)) = (copies.get(&holder), to) else {
                    continue;
                };
                if self.stays(to) {
                    if let Some(id) = self.identify(to) {
                        let of = outside.entry(*copy).or_default();
                        of.push((name.to_string(), id));
                    }
                }
            }
        }
    }

    fn refer(&mut self, holder: InstanceId, name: &str, to: InstanceId) {
        let Some(id) = self.identify(to) else { return };
        let class = self.class(holder);
        if let Some(source) = self.source(holder).cloned() {
            let can = self.states_twice(holder, &source, name);
            let done = can.and_then(|()| self.changes.refer_by_id(&source, &class, name, Some(id)));
            self.note(done);
        }
    }

    /// The id of an instance that stays, which is given one if it has none.
    fn identify(&mut self, id: InstanceId) -> Option<String> {
        if self.source(id).is_none() {
            let done = self.make_node(id);
            self.note(done)?;
        }
        let source = self.source(id)?.clone();
        let can = self.states_twice(id, &source, "Attributes");
        self.note(can)?;
        let hash = Sha256::digest(format!("{}{id:?}", self.files.salt));
        let new: String = hash[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let done = self.changes.identify(&source, &new);
        self.note(done)
    }

    // What leaves its files, and what comes.

    /// The instances that were in files and are no longer where those say, in no order.
    fn cut(&self) -> Vec<InstanceId> {
        let is_new = |fate: &Fate| *fate == Fate::New;
        if self.changed.parents.is_empty() && !self.fates.values().any(is_new) {
            return Vec::new();
        }
        let all = self.files.sources.keys().copied();
        let root = self.model.root();
        all.filter(|id| {
            let is_kept = self.stays(*id) || self.refused.contains(id);
            *id != root && !is_kept && !self.is_in_refused(*id)
        })
        .collect()
    }

    /// Whether it is in an instance that cannot be saved where it is, whose files are left.
    fn is_in_refused(&self, id: InstanceId) -> bool {
        if self.refused.is_empty() {
            return false;
        }
        let mut at = self.model.parent(id).ok().flatten();
        while let Some(parent) = at {
            if self.refused.contains(&parent) {
                return true;
            }
            at = self.model.parent(parent).ok().flatten();
        }
        false
    }

    /// The files that only instances that are cut have anything in, and what else is in their
    /// folders: a folder that is left is an instance still, and a file that was hidden by
    /// another may come out.
    fn files_out(&self, cut: &[InstanceId]) -> BTreeSet<PathBuf> {
        if cut.is_empty() {
            return BTreeSet::new();
        }
        let gone: HashSet<InstanceId> = cut.iter().copied().collect();
        let all = self.files.sources.iter();
        let kept: HashSet<&Rc<Path>> = all
            .filter(|(id, _)| !gone.contains(id))
            .flat_map(|(_, source)| source.origins())
            .map(|origin| &origin.file)
            .collect();
        let origins = cut.iter().flat_map(|id| self.files.sources[id].origins());
        let files = origins.map(|origin| &origin.file);
        let files = files.filter(|file| !kept.contains(file));
        let files = files.filter(|file| self.files.stamps.contains_key(&***file));
        let mut out: BTreeSet<PathBuf> = files.map(|file| file.to_path_buf()).collect();
        let folders = |is_cut: bool| {
            let all = self.files.sources.iter();
            let all = all.filter(move |(id, _)| gone.contains(id) == is_cut);
            all.filter_map(|(_, source)| source.folder.as_ref())
        };
        let left: Vec<&PathBuf> = folders.clone()(false).collect();
        for folder in folders(true) {
            let all = self.files.files_at_first(folder);
            if has_repository(folder, &all) {
                continue;
            }
            let inside: Vec<_> = left.iter().filter(|of| of.starts_with(folder)).collect();
            out.extend(all.into_iter().filter(|file| {
                !kept.contains(&Rc::from(&**file)) && !inside.iter().any(|of| file.starts_with(of))
            }));
        }
        out
    }

    /// Takes instances out of the files that have others in them too. Those that have not
    /// are `out`.
    fn take_out(&mut self, cut: &[InstanceId], out: &HashSet<PathBuf>) {
        let mut items: BTreeMap<(usize, PathBuf), HashMap<Vec<Step>, HashSet<usize>>> =
            BTreeMap::new();
        let mut fields: BTreeSet<(usize, PathBuf, Vec<usize>)> = BTreeSet::new();
        let mut nodes: Vec<(PathBuf, Vec<Step>, Rc<str>)> = Vec::new();
        let mut shared = Vec::new();
        for id in cut {
            let source = &self.files.sources[id];
            if let Some(folder) = &source.folder {
                self.gone.push(folder.clone());
            }
            for origin in source
                .origins()
                .iter()
                .filter(|of| !out.contains(&*of.file))
            {
                let file = origin.file.to_path_buf();
                if origin.place == Place::File && source.folder.as_ref() != Some(&file) {
                    shared.push((*id, file.clone()));
                } else if self.files.twice.contains(&origin.file)
                    && source.folder.as_ref() != Some(&file)
                {
                    shared.push((*id, file));
                    continue;
                }
                match &origin.place {
                    Place::Json(steps) => match steps.split_last() {
                        Some((Step::Item(number), list)) => {
                            let of = items.entry((list.len(), file)).or_default();
                            of.entry(list.to_vec()).or_default().insert(*number);
                        }
                        Some((Step::Field(name), object)) if !object.is_empty() => {
                            nodes.push((file, object.to_vec(), name.clone()));
                        }
                        _ => {}
                    },
                    Place::Model(way) if !way.is_empty() => {
                        fields.insert((way.len(), file, way.clone()));
                    }
                    _ => {}
                }
            }
        }
        for (id, file) in shared {
            let path = self.model.full_name(id).unwrap_or_default();
            let what =
                format!("{path} is in another place of the tree by this file too, and stays");
            let fix = "Change the project file, which names the file or its folder twice";
            self.problems.push(Problem::new(&file, None, what, fix));
        }
        // The deeper first: what is taken out changes the way to what is after it.
        for ((_, file), lists) in items.into_iter().rev() {
            let mut lists: Vec<_> = lists.into_iter().collect();
            lists.sort_by_key(|(list, _)| format!("{list:?}"));
            for (list, out) in lists {
                let done = self.changes.take_items(&file, &list, &out);
                self.note(done);
            }
        }
        nodes.sort_by_key(|(.., object, _)| std::cmp::Reverse(object.len()));
        for (file, object, name) in nodes {
            let done = self.changes.take_field(&file, &object, &name);
            self.note(done);
        }
        let mut models: BTreeMap<PathBuf, Vec<Vec<usize>>> = BTreeMap::new();
        for (_, file, way) in fields {
            models.entry(file).or_default().push(way);
        }
        for (file, ways) in models {
            let done = self.changes.change_model(&file, &ways, |dom, found| {
                // What is in another that goes, goes with it.
                for id in found.into_iter().rev() {
                    dom.destroy(id);
                }
            });
            self.note(done);
        }
    }

    /// Puts the new instances where they are.
    fn add(
        &mut self,
        writer: &mut Writer<'_>,
        copies: &HashMap<InstanceId, Ref>,
        out: &HashSet<PathBuf>,
    ) {
        for (parent, children) in std::mem::take(&mut self.added) {
            let children = children.iter().map(|child| copies[child]);
            let children: Vec<Ref> = children.collect();
            let way = match self.way(parent) {
                Ok(Way::Node) => self.make_folder(parent).map(Way::Folder),
                Ok(way) => Ok(way),
                Err(No::Never(why)) => Err(why),
                Err(No::Rewrite(id)) => Err(self.cannot(id, "could not be written", "Undo it")),
            };
            let Some(way) = self.note(way) else { continue };
            let done = match way {
                Way::Folder(folder) => {
                    let mut taken = self.names_left(&folder, out);
                    let coming = self.moves.iter().filter(|of| of.folder == folder);
                    taken.extend(coming.map(|of| stem(&of.name).to_lowercase()));
                    let files = writer.files_beside(&children, taken).into_iter();
                    let mut done = Ok(());
                    for (path, bytes) in files {
                        let path: PathBuf = folder.join(path).components().collect();
                        done = done.and(self.changes.put(&path, Some(bytes)));
                    }
                    done
                }
                Way::Json(file, steps) => {
                    let all = children.iter().map(|child| writer.child(*child)).collect();
                    self.changes.add_children(&file, &steps, all)
                }
                Way::Model(file, way) => self.add_to_model(writer, &file, way, &children),
                Way::Node => Ok(()),
            };
            self.note(done);
        }
    }

    fn add_to_model(
        &mut self,
        writer: &Writer<'_>,
        file: &Path,
        way: Vec<usize>,
        children: &[Ref],
    ) -> Result<(), Problem> {
        self.changes.change_model(file, &[way], |dom, found| {
            for child in children {
                let copy = writer.copy_into(*child, dom);
                dom.transfer_within(copy, found[0]);
            }
        })
    }

    /// Gives a node the folder its children are to be in.
    fn make_folder(&mut self, id: InstanceId) -> Result<PathBuf, Problem> {
        let source = self.source(id).cloned().unwrap_or_default();
        let node = source.origins().iter().rev().find(|origin| is_node(origin));
        let Some(crate::Origin {
            file,
            place: Place::Json(steps),
        }) = node
        else {
            return Err(self.cannot(id, "has no node in the project file", "Give it one"));
        };
        let beside = file.parent().unwrap_or(Path::new(""));
        let name = self.name(id);
        let name = match can_be(&name, "") {
            true => name,
            false => self.class(id),
        };
        let mut first = folder_of(&self.class(id), &name);
        // In a folder that is an instance it would be in the tree twice.
        let whole: PathBuf = beside.join(&first).components().collect();
        let above = whole.ancestors().take_while(|folder| *folder != beside);
        let mut folders = self.files.sources.values();
        if folders.any(|of| {
            of.folder
                .as_deref()
                .is_some_and(|of| above.clone().any(|it| it == of))
        }) {
            first = name.to_string();
        }
        let mut path = first.clone();
        let mut number = 2;
        // Two that are new may have one name, or one that differs in case alone.
        let given = self.sources.values().filter_map(|of| of.folder.as_deref());
        let given: HashSet<String> = given.map(small).collect();
        let is_taken = |folder: PathBuf| {
            given.contains(&small(&folder))
                || !self.files.files_at_first(&folder).is_empty()
                || (folder.exists() && !self.files.made.contains(&folder))
        };
        while is_taken(beside.join(&path).components().collect()) {
            path = format!("{first}~{number}");
            number += 1;
        }
        self.changes.add_path(file, steps, &path)?;
        let folder: PathBuf = beside.join(&path).components().collect();
        let mut source = source.clone();
        source.folder = Some(folder.clone());
        self.sources.insert(id, source);
        Ok(folder)
    }

    // Files that go elsewhere.

    /// Where a file is to be that was there when the place was opened.
    fn place_of(&self, path: &Path) -> PathBuf {
        let of = self.moves.iter().filter(|of| path.starts_with(&of.from));
        let Some(of) = of.max_by_key(|of| of.from.as_os_str().len()) else {
            return path.to_owned();
        };
        let new = self.place_of(&of.folder).join(&of.name);
        match path.strip_prefix(&of.from) {
            Ok(rest) if !rest.as_os_str().is_empty() => new.join(rest),
            _ => new,
        }
    }

    /// Lets the meta file that a script was just given for what it cannot say itself go
    /// along with it.
    fn move_new_metas(&mut self) {
        let beside = |of: &Move| {
            let old = of.from.file_name()?.to_str()?;
            let meta = of.from.with_file_name(format!("{}.meta.json", stem(old)));
            let is_staged = self.changes.staged_files().any(|(path, _)| path == meta);
            let is_known = self.moves.iter().any(|of| of.from == meta);
            (is_staged && !is_known).then(|| Move {
                from: meta,
                folder: of.folder.clone(),
                name: format!("{}.meta.json", stem(&of.name)),
            })
        };
        let new: Vec<Move> = self.moves.iter().filter_map(beside).collect();
        self.moves.extend(new);
    }

    fn move_files(&mut self) {
        let late = self.changes.settle();
        self.problems.extend(late);
        self.move_new_metas();
        let mut all: BTreeSet<PathBuf> = BTreeSet::new();
        for of in &self.moves {
            all.extend(self.files.files_at_first(&of.from));
            let staged = self.changes.staged_files();
            let staged = staged.filter(|(path, _)| path.starts_with(&of.from));
            all.extend(staged.map(|(path, _)| path.to_owned()));
            self.gone.push(of.from.clone());
        }
        let mut moved = Vec::new();
        for old in all {
            let new = self.place_of(&old);
            if new != old {
                let bytes = self.changes.now(&old);
                if let Some(Some(bytes)) = self.note(bytes) {
                    moved.push((new, bytes));
                    let done = self.changes.put(&old, None);
                    self.note(done);
                }
            }
        }
        for (new, bytes) in moved {
            let done = self.changes.put(&new, Some(bytes));
            self.note(done);
        }
    }

    /// Puts a file in each folder that is an instance and has nothing left in it: git does
    /// not keep one that is empty, nor is one made by moving files.
    fn keep_folders(&mut self, cut: &[InstanceId]) {
        if cut.is_empty() && self.moves.is_empty() {
            return;
        }
        let staying = self.order.iter().filter(|id| self.stays(**id));
        let folders = staying.filter_map(|id| self.source(*id)?.folder.clone());
        let left = |path: &Path| self.moves.iter().any(|of| of.from.starts_with(path));
        let lost: HashSet<&Path> = cut
            .iter()
            .filter_map(|id| self.files.sources[id].origins().first())
            .flat_map(|origin| origin.file.ancestors())
            .collect();
        let folders: Vec<PathBuf> = folders
            .filter(|path| {
                lost.contains(path.as_path()) || left(path) || self.place_of(path) != **path
            })
            .map(|path| self.place_of(&path))
            .collect();
        for folder in folders {
            let staged: HashMap<PathBuf, bool> = self
                .changes
                .staged_files()
                .map(|(path, is_there)| (path.to_owned(), is_there))
                .collect();
            let new = staged
                .iter()
                .any(|(path, is_there)| *is_there && path.starts_with(&folder));
            let mut old = self.files.files_at_first(&folder).into_iter();
            if !new && !old.any(|path| !staged.contains_key(&path)) {
                let meta = folder.join("init.meta.json");
                let done = self.changes.put(&meta, Some(b"{}\n".to_vec()));
                self.note(done);
            }
        }
    }
}
