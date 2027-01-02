//! Changes to instances, written back to the files they came from.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use placewright_classdata::names::replaced_by;
use placewright_classdata::script_name;
use placewright_core::ClassDb;
use placewright_place::{detect, read_dom, write_dom, Format};
use rbx_dom_weak::{Instance, WeakDom};
use rbx_types::{Attributes, Ref, Variant};

use super::disk;
use super::edit::{self, Edit};
use super::print::{Out, Style};
use super::values::{attribute, attributes, is_nothing, plain, property, Defaults};
use crate::json::{parse, Json, Node};
use crate::reader::{ID, TARGET};
use crate::rules::by_ending;
use crate::source::{Origin, Place, Source, Step};
use crate::{values, Problem};

/// A file as it was read, and as it is to be. None is for no file.
///
/// What was read out of it is kept, and edits to it wait until something has to be read that
/// they changed: a thousand parts of one file are changed with the file read once.
struct Staged {
    was: Option<Vec<u8>>,
    now: Option<Vec<u8>>,
    json: Option<(Rc<str>, Rc<Node>)>,
    edits: Vec<Edit>,
    /// The instances the edits are in, by their steps, and the change that made the last.
    touched: HashSet<Vec<Step>>,
    turn: u64,
    model: Option<WeakDom>,
    model_changed: bool,
}

impl Staged {
    /// Makes the edits that wait.
    fn flush(&mut self, file: &Path) -> Result<(), Problem> {
        if !self.edits.is_empty() {
            self.touched.clear();
            let edits = std::mem::take(&mut self.edits);
            let Some((text, _)) = self.json.take() else {
                return Ok(());
            };
            let new = edit::apply(&text, edits);
            let has_mark = |bytes: &Vec<u8>| bytes.starts_with(MARK.as_bytes());
            let mark = self.now.as_ref().is_some_and(has_mark);
            let mark = if mark { MARK } else { "" };
            self.now = Some(format!("{mark}{new}").into_bytes());
            // A meta file that says nothing is not needed, and was made here or is as good.
            let is_empty =
                || matches!(parse(&new), Ok(Some(node)) if edit::fields(&node).is_empty());
            if is_meta(file) && !new.contains("//") && !new.contains("/*") && is_empty() {
                self.now = None;
            }
        }
        if std::mem::take(&mut self.model_changed) {
            if let Some(dom) = &self.model {
                let top = dom.root().children().to_vec();
                let bytes = write_dom(dom, &top, Format::Binary);
                self.now = Some(bytes.map_err(|why| damaged(file, &why))?);
            }
        }
        Ok(())
    }
}

/// Changes to instances of a project, which are made in the texts of its files in memory
/// and then written.
///
/// Each goes to the file that states what is changed, or where none does to the one that
/// makes the instance, and leaves the rest of that file as it is. A file that is in Rojo's
/// JSON with a `.jsonc` ending is refused, as its comments may be about what is changed.
///
/// A [`Source`] is good for as long as no instance is added, removed or moved by another
/// way: a change made here never makes one wrong.
pub struct Changes<'a> {
    defaults: Defaults<'a>,
    files: BTreeMap<PathBuf, Staged>,
    /// What files had in them when the project was read, where that is known.
    known: HashMap<PathBuf, Option<Vec<u8>>>,
    /// What tells of files that they are still as they were read.
    stamps: Rc<Stamps>,
    /// Those files and the ones that saving wrote, in small letters.
    cases: HashSet<String>,
    /// The number of the change being made, and the instance it is to.
    turn: u64,
    origins: Vec<Origin>,
}

/// What changes come to.
pub(crate) struct Finished {
    /// What was in every file that was looked at when the project was read.
    pub known: HashMap<PathBuf, Option<Vec<u8>>>,
    /// What is to be in each that changes, or none for one that goes.
    pub files: BTreeMap<PathBuf, Option<Vec<u8>>>,
}

/// The object of an instance in a JSON file, and how its fields are named there.
struct Home {
    file: PathBuf,
    steps: Vec<Step>,
    /// `$` in a project file.
    prefix: &'static str,
}

/// The fields of an instance in the order `import` writes them.
const ORDER: [&str; 7] = [
    "name",
    "className",
    "id",
    "path",
    "properties",
    "attributes",
    "children",
];

pub(crate) fn rank(field: &str) -> Option<usize> {
    let field = field.trim_start_matches('$');
    let same = |known: &str| known.eq_ignore_ascii_case(field);
    ORDER.iter().position(|known| same(known))
}

/// Whether the steps are into a project file, whatever it is called: a sync rule can give
/// one any ending.
pub(crate) fn in_project(steps: &[Step]) -> bool {
    matches!(steps.first(), Some(Step::Field(field)) if **field == *"tree")
}

pub(crate) fn is_node(origin: &Origin) -> bool {
    matches!(&origin.place, Place::Json(steps) if in_project(steps))
}

fn prefix(steps: &[Step]) -> &'static str {
    if in_project(steps) {
        "$"
    } else {
        ""
    }
}

pub(crate) fn is_meta(file: &Path) -> bool {
    file.to_string_lossy().ends_with(".meta.json")
}

impl<'a> Changes<'a> {
    pub fn new(classes: &'a ClassDb) -> Changes<'a> {
        Changes {
            defaults: Defaults::new(classes),
            files: BTreeMap::new(),
            known: HashMap::new(),
            stamps: Rc::default(),
            cases: HashSet::new(),
            turn: 0,
            origins: Vec::new(),
        }
    }

    /// Changes files that had this in them when the project was read, whatever is in them now.
    pub(crate) fn over(
        classes: &'a ClassDb,
        known: HashMap<PathBuf, Option<Vec<u8>>>,
        stamps: Rc<Stamps>,
        cases: HashSet<String>,
    ) -> Changes<'a> {
        Changes {
            known,
            stamps,
            cases,
            ..Changes::new(classes)
        }
    }

    /// What every file it looked at had in it, and what each is to have. One that cannot be
    /// made stays as it is.
    pub(crate) fn finish(mut self) -> Finished {
        self.settle();
        let mut done = Finished {
            known: self.known,
            files: BTreeMap::new(),
        };
        for (path, file) in self.files {
            if file.was != file.now {
                done.files.insert(path.clone(), file.now);
            }
            done.known.insert(path, file.was);
        }
        done
    }

    fn flush(&mut self) -> Result<(), Problem> {
        self.files
            .iter_mut()
            .try_for_each(|(path, file)| file.flush(path))
    }

    /// A change to an instance begins.
    fn start(&mut self, source: &Source) {
        self.turn += 1;
        self.origins.clear();
        self.origins.extend_from_slice(source.origins());
    }

    /// Where the instance that is being changed is in a file.
    fn steps_in(&self, file: &Path) -> Vec<Step> {
        let here = self
            .origins
            .iter()
            .rev()
            .find(|origin| &*origin.file == file);
        match here.map(|origin| &origin.place) {
            Some(Place::Json(steps) | Place::JsonName(steps)) => steps.clone(),
            _ => Vec::new(),
        }
    }

    /// The files that writing would make, change or remove.
    pub fn files(&mut self) -> Vec<&Path> {
        // One that cannot be made is told of when it is written.
        let _ = self.flush();
        let changed = self.files.iter().filter(|(_, file)| file.was != file.now);
        changed.map(|(path, _)| path.as_path()).collect()
    }

    /// What a file is to be: its bytes, or none where it is to be removed. None for a file
    /// that stays as it is.
    pub fn content(&mut self, file: &Path) -> Option<Option<&[u8]>> {
        let _ = self.flush();
        let staged = self.files.get(file)?;
        (staged.was != staged.now).then_some(staged.now.as_deref())
    }

    /// Writes the files, each replaced whole. Nothing is written if one of them is not as
    /// it was when its change was made.
    pub fn write(mut self) -> Result<Vec<PathBuf>, Problem> {
        self.flush()?;
        let changed = self.files.into_iter().filter(|(_, of)| of.was != of.now);
        let changed: Vec<(PathBuf, Staged)> = changed.collect();
        for (path, file) in &changed {
            if disk::read(path)? != file.was {
                return Err(changed_by_another(path));
            }
        }
        for (path, file) in &changed {
            match &file.now {
                Some(bytes) => disk::replace(path, bytes)?,
                None => disk::remove(path)?,
            }
        }
        Ok(changed.into_iter().map(|(path, _)| path).collect())
    }

    /// Sets a property, by its name for scripts. One that is set to its default is no longer
    /// stated. Attributes are the property `Attributes`, all of them at once, and a
    /// script's text is `Source`. `Name` is for [`Changes::rename`], and a reference for
    /// [`Changes::refer`].
    pub fn set(
        &mut self,
        source: &Source,
        class: &str,
        name: &str,
        value: &Variant,
    ) -> Result<(), Problem> {
        if matches!(value, Variant::Ref(_)) || ["Name", "ClassName", "Parent"].contains(&name) {
            let what = format!("its {name} is not a property that is set by its value");
            return Err(problem(source, what, "Rename, refer or move it instead"));
        }
        self.start(source);
        let stated = source.of(name);
        if let Some(Origin { file, place }) = &stated {
            match place {
                Place::File => return self.set_text(file, name, value),
                Place::Model(way) => return self.set_in_model(file, way, class, name, Some(value)),
                _ => {}
            }
        }
        let value = plain(class, name, value);
        let steps = match &stated {
            Some(Origin {
                file,
                place: Place::Json(steps),
            }) => {
                let text = self.json(file)?;
                let node = edit::at(&text.1, steps);
                node.map(|node| (file.to_path_buf(), text.0.clone(), node.clone(), steps))
            }
            _ => None,
        };
        // A file's ending may say that a script runs elsewhere than by default.
        let by_ending = name == "RunContext" && source.origins().iter().any(is_other_script);
        let is_default =
            !by_ending && (is_nothing(name, &value) || self.defaults.has(class, name, &value));
        let Some((file, text, old, steps)) = steps else {
            return if is_default {
                self.clear(source, class, name)
            } else {
                self.add(source, class, name, &value)
            };
        };
        let in_attributes = name == "Attributes" && !is_under_properties(steps);
        let same = if in_attributes {
            read_attributes(&old).as_ref() == Some(&value)
        } else {
            let read = values::property(class, name, &old);
            read.is_ok_and(|read| plain(class, name, &read) == value)
        };
        if same {
            return Ok(());
        }
        if is_default {
            return self.clear(source, class, name);
        }
        if in_attributes {
            return self.set_attributes(&file, steps, &text, &old, &value);
        }
        // A type that is stated where it need not be stays so.
        let typed = property(class, name, &value, true);
        let typed = typed.filter(|new| has_one_type(&old, new));
        let new = typed.or_else(|| property(class, name, &value, false));
        let new = new.ok_or_else(|| formless(&file, name))?;
        let mut edits = Vec::new();
        edit::replace(&text, &old, &new, &Style::of(&text), &mut edits);
        self.edit(&file, edits);
        Ok(())
    }

    /// Has no file state a property, so that it has its default.
    pub(crate) fn unset(
        &mut self,
        source: &Source,
        class: &str,
        name: &str,
    ) -> Result<(), Problem> {
        self.start(source);
        self.clear(source, class, name)
    }

    /// Makes the attributes that are stated those of `value`, and leaves each that is the
    /// same as it is written.
    fn set_attributes(
        &mut self,
        file: &Path,
        steps: &[Step],
        text: &str,
        old: &Node,
        value: &Variant,
    ) -> Result<(), Problem> {
        let new = attributes(value).ok_or_else(|| formless(file, "Attributes"))?;
        let is_there = |name: &str| new.iter().any(|(new, _)| new == name);
        let (mut edits, mut added) = (Vec::new(), Vec::new());
        edit::remove(old, |name| !is_there(name), &mut edits);
        for (name, new) in &new {
            let Some(old) = edit::field(old, name) else {
                added.push((name.clone(), Out::Value(new.clone())));
                continue;
            };
            let read = |node| values::attribute(name, node).ok();
            if read(old) != read(new) {
                edit::replace(text, old, new, &Style::of(text), &mut edits);
            }
        }
        self.edit(file, edits);
        let home = Home {
            file: file.to_path_buf(),
            steps: steps[..steps.len().saturating_sub(1)].to_vec(),
            prefix: prefix(steps),
        };
        self.add_fields(&home, "attributes", added)
    }

    /// Makes a reference to another instance, or to none. The other is found by its id:
    /// where it has none it is given `new_id`, which nothing else in the project may have.
    pub fn refer(
        &mut self,
        source: &Source,
        class: &str,
        name: &str,
        to: Option<(&Source, &str)>,
    ) -> Result<(), Problem> {
        let named = match to {
            Some((to, new_id)) => Some(self.identify(to, new_id)?),
            None => None,
        };
        self.refer_by_id(source, class, name, named)
    }

    /// Makes a reference to the instance that has this id, or to none.
    pub(crate) fn refer_by_id(
        &mut self,
        source: &Source,
        class: &str,
        name: &str,
        named: Option<String>,
    ) -> Result<(), Problem> {
        self.start(source);
        let attribute = format!("{TARGET}{name}");
        if let Some((file, way)) = in_model(source) {
            return self.in_model(&file, &way, |instance| {
                let is_it = |stored: &str| script_name(class, stored).unwrap_or(stored) == name;
                let old = attribute_text(instance, &attribute);
                let stated = instance.properties.iter().any(|(stored, _)| is_it(stored));
                if old == named && !stated {
                    return false;
                }
                instance.properties.retain(|stored, _| !is_it(stored));
                set_attribute(instance, &attribute, named.as_deref());
                true
            });
        }
        self.set_attribute(source, &attribute, named.as_deref())
    }

    /// Renames an instance whose name is kept in a file: a child in a model, a node of a
    /// project or what a project file names. One that is called after its own file is
    /// refused, since that file is to be renamed.
    pub fn rename(&mut self, source: &Source, name: &str) -> Result<(), Problem> {
        self.start(source);
        let stated = source.of("Name");
        match stated {
            Some(Origin {
                file,
                place: Place::Json(steps),
            }) => {
                let (text, node) = self.json(&file)?;
                let by_class = matches!(steps.last(), Some(Step::Field(field))
                    if field.eq_ignore_ascii_case("className"));
                let Some(old) = edit::at(&node, &steps) else {
                    return Err(gone(&file));
                };
                let mut edits = Vec::new();
                if by_class {
                    // It had no name, and was called what its class is.
                    let object = edit::at(&node, &steps[..steps.len() - 1]);
                    let object = object.ok_or_else(|| gone(&file))?;
                    edits.push(edit::insert(
                        &text,
                        object,
                        "name",
                        &Out::text(name),
                        |_| true,
                    ));
                } else {
                    let new = Node::new(Json::String(name.to_owned()));
                    edit::replace(&text, old, &new, &Style::of(&text), &mut edits);
                }
                self.edit(&file, edits);
                Ok(())
            }
            Some(Origin {
                file,
                place: Place::JsonName(steps),
            }) => {
                let (text, node) = self.json(&file)?;
                let parent = edit::at(&node, &steps[..steps.len().saturating_sub(1)]);
                let (Some(parent), Some(field)) = (parent, edit::at(&node, &steps)) else {
                    return Err(gone(&file));
                };
                if name.starts_with('$') || edit::field(parent, name).is_some() {
                    return Err(Problem::new(
                        &file,
                        field.line,
                        format!("an instance cannot be called \"{name}\" here"),
                        "Give it a name that does not begin with `$` and that no other has",
                    ));
                }
                let old = &text[field.from..field.span.start];
                let end = field.from + name_length(old);
                let edits = vec![(field.from..end, super::print::quoted(name))];
                self.edit(&file, edits);
                Ok(())
            }
            Some(Origin {
                file,
                place: Place::Model(way),
            }) if !way.is_empty() => self.in_model(&file, &way, |instance| {
                let is_new = instance.name != name;
                instance.name = name.to_owned();
                is_new
            }),
            _ => Err(problem(
                source,
                "it is called after its file",
                "Rename the file, and the meta file beside it where there is one",
            )),
        }
    }

    // Files.

    /// Whether what Windows finds by this name is a file of another.
    fn is_another_case(&self, file: &Path) -> bool {
        let is_read = self.stamps.contains_key(file);
        !is_read && (self.cases.contains(&disk::small(file)) || has_another_case(file))
    }

    fn staged(&mut self, file: &Path) -> Result<&mut Staged, Problem> {
        if !self.files.contains_key(file) {
            let was = match self.known.remove(file) {
                Some(known) => known,
                None if !self.stamps.get(file).is_none_or(|old| *old == stamp(file)) => {
                    return Err(changed_by_another(file));
                }
                None if self.is_another_case(file) => None,
                None => disk::read(file)?,
            };
            let staged = Staged {
                now: was.clone(),
                was,
                json: None,
                edits: Vec::new(),
                touched: HashSet::new(),
                turn: 0,
                model: None,
                model_changed: false,
            };
            self.files.insert(file.to_owned(), staged);
        }
        Ok(self.files.get_mut(file).expect("a file just put there"))
    }

    /// A JSON file's text and what is in it. One that is not there is an empty object.
    fn json(&mut self, file: &Path) -> Result<(Rc<str>, Rc<Node>), Problem> {
        if file.to_string_lossy().ends_with(".jsonc") {
            return Err(Problem::new(
                file,
                None,
                "files that end in `.jsonc` are not changed, since the comments in them \
                 could then say what is no longer so",
                "Change it in a code editor, or rename it to end in `.json`",
            ));
        }
        let (turn, steps) = (self.turn, self.steps_in(file));
        let staged = self.staged(file)?;
        if staged.turn == turn || staged.touched.contains(&steps) {
            staged.flush(file)?;
        }
        if let Some((text, node)) = &staged.json {
            return Ok((text.clone(), node.clone()));
        }
        let bytes = staged.now.clone();
        let bytes = bytes.unwrap_or_else(|| b"{}\n".to_vec());
        let text = String::from_utf8(bytes).unwrap_or_default();
        let text = text.strip_prefix(MARK).unwrap_or(&text).to_owned();
        match parse(&text) {
            Ok(Some(node)) => {
                let read: (Rc<str>, Rc<Node>) = (text.into(), node.into());
                staged.json = Some(read.clone());
                Ok(read)
            }
            Ok(None) => Err(gone(file)),
            Err((line, what)) => {
                let what = format!("it is not JSON: {what}");
                Err(Problem::new(file, line, what, "Correct the JSON there"))
            }
        }
    }

    /// Edits the text that [`json`](Self::json) last gave.
    fn edit(&mut self, file: &Path, edits: Vec<Edit>) {
        if edits.is_empty() {
            return;
        }
        let (turn, steps) = (self.turn, self.steps_in(file));
        if let Some(staged) = self.files.get_mut(file) {
            staged.edits.extend(edits);
            staged.touched.insert(steps);
            staged.turn = turn;
        }
    }

    /// Replaces the text of a script or of a text file.
    fn set_text(&mut self, file: &Path, name: &str, value: &Variant) -> Result<(), Problem> {
        let kind = file.extension().and_then(|ending| ending.to_str());
        let Variant::String(new) = value else {
            return Err(formless(file, name));
        };
        if !matches!(kind, Some("lua" | "luau" | "txt")) {
            return Err(Problem::new(
                file,
                None,
                format!("its {name} is made from what is in this file, and is not its text"),
                "Change the data in a code editor",
            ));
        }
        let staged = self.staged(file)?;
        let old = staged.now.take().unwrap_or_default();
        let old = String::from_utf8(old).unwrap_or_default();
        // The line ends a script is read without.
        let has_returns = kind != Some("txt") && old.contains("\r\n");
        let same = if has_returns {
            old.replace("\r\n", "\n") == new.replace("\r\n", "\n")
        } else {
            old == *new
        };
        staged.now = Some(match (same, has_returns) {
            (true, _) => old.into_bytes(),
            (false, true) => new.replace("\r\n", "\n").replace('\n', "\r\n").into_bytes(),
            (false, false) => new.clone().into_bytes(),
        });
        Ok(())
    }

    // Model files.

    fn model(&mut self, file: &Path) -> Result<&mut WeakDom, Problem> {
        let staged = self.staged(file)?;
        if staged.model.is_none() {
            let bytes = staged.now.as_deref().unwrap_or_default();
            let read = read_dom(bytes).map_err(|why| damaged(file, &why.to_string()));
            staged.model = Some(read?);
        }
        Ok(staged.model.as_mut().expect("a model just put there"))
    }

    /// Changes an instance in a binary model, which is written anew if `change` says that
    /// it did anything.
    fn in_model(
        &mut self,
        file: &Path,
        way: &[usize],
        change: impl FnOnce(&mut Instance) -> bool,
    ) -> Result<(), Problem> {
        let bytes = self.staged(file)?.now.as_deref().unwrap_or_default();
        if detect(bytes) == Some(Format::Xml) {
            return Err(Problem::new(
                file,
                None,
                "models in XML are not changed, since all of the file would be written anew",
                "Save the model as a `.rbxm`, or as a `.model.json`",
            ));
        }
        let dom = self.model(file)?;
        let id = at(dom, way).ok_or_else(|| gone(file))?;
        if change(dom.get_by_ref_mut(id).ok_or_else(|| gone(file))?) {
            self.staged(file)?.model_changed = true;
        }
        Ok(())
    }

    /// Sets a property in a binary model, or takes it out.
    fn set_in_model(
        &mut self,
        file: &Path,
        way: &[usize],
        class: &str,
        name: &str,
        value: Option<&Variant>,
    ) -> Result<(), Problem> {
        let value = value.map(|value| plain(class, name, value));
        let value = value
            .filter(|value| !is_nothing(name, value) && !self.defaults.has(class, name, value));
        self.in_model(file, way, |instance| {
            // By every name it may have there, and an older property it is in place of.
            let is_it = |stored: &str| {
                let stored = script_name(class, stored).unwrap_or(stored);
                stored == name || replaced_by(class, stored).contains(&name)
            };
            let mut stated = instance.properties.iter();
            let old = stated.find(|(stored, _)| is_it(stored));
            if old.map(|(_, old)| plain(class, name, old)) == value {
                return false;
            }
            instance.properties.retain(|stored, _| !is_it(stored));
            if let Some(value) = value {
                instance.properties.insert(name.into(), value);
            }
            true
        })
    }

    // JSON files.

    /// The object that is to state what no file states of an instance yet.
    fn home(&self, source: &Source) -> Option<Home> {
        let origins = source.origins();
        let json = |origin: &Origin| match &origin.place {
            Place::Json(steps) => Some(Home {
                file: origin.file.to_path_buf(),
                steps: steps.clone(),
                prefix: prefix(steps),
            }),
            _ => None,
        };
        // A node says what class a folder is, and the folder's own files do not know it.
        let last = origins.last()?;
        let class = source.of("ClassName");
        let by_node = class.is_none_or(|class| class.file == last.file);
        if is_node(last) && by_node {
            return json(last);
        }
        let own = origins.iter().filter(|origin| !is_node(origin));
        if let Some(home) = own.clone().find_map(json) {
            return Some(home);
        }
        let file = own.clone().find(|origin| origin.place == Place::File)?;
        let meta = if source.folder.as_deref() == Some(&*file.file) {
            file.file.join("init.meta.json")
        } else {
            let (_, name) = by_ending(file.file.file_name()?.to_str()?)?;
            file.file.with_file_name(format!("{name}.meta.json"))
        };
        Some(Home {
            file: meta,
            steps: Vec::new(),
            prefix: "",
        })
    }

    fn add(
        &mut self,
        source: &Source,
        class: &str,
        name: &str,
        value: &Variant,
    ) -> Result<(), Problem> {
        if let Some((file, way)) = in_model(source) {
            return self.set_in_model(&file, &way, class, name, Some(value));
        }
        let home = self.home(source).ok_or_else(|| homeless(source))?;
        if name == "Attributes" {
            let fields = attributes(value).ok_or_else(|| formless(&home.file, name))?;
            let fields = fields.into_iter();
            let fields = fields.map(|(name, of)| (name, Out::Value(of))).collect();
            return self.add_fields(&home, "attributes", fields);
        }
        let node = property(class, name, value, false);
        let node = node.ok_or_else(|| formless(&home.file, name))?;
        self.add_fields(
            &home,
            "properties",
            vec![(name.to_owned(), Out::Value(node))],
        )
    }

    /// Puts fields in the `properties` or `attributes` of an instance, which are made if
    /// they are not there.
    fn add_fields(
        &mut self,
        home: &Home,
        group: &str,
        fields: Vec<(String, Out)>,
    ) -> Result<(), Problem> {
        for (name, out) in fields {
            let (text, file) = self.json(&home.file)?;
            let object = edit::at(&file, &home.steps).ok_or_else(|| gone(&home.file))?;
            let edit = match group_of(object, group) {
                Some((_, of)) => match edit::field(of, &name) {
                    Some(old) => {
                        let mut edits = Vec::new();
                        if let Out::Value(new) = &out {
                            edit::replace(&text, old, new, &Style::of(&text), &mut edits);
                        }
                        self.edit(&home.file, edits);
                        continue;
                    }
                    None => edit::insert(&text, of, &name, &out, |field| *field > *name),
                },
                None => {
                    let out = Out::Fields(vec![(name, out)]);
                    self.place_field(home, &text, object, group, &out)
                }
            };
            self.edit(&home.file, vec![edit]);
        }
        Ok(())
    }

    /// A new field of an instance, where `import` would have put it.
    fn place_field(&self, home: &Home, text: &str, object: &Node, name: &str, out: &Out) -> Edit {
        let own = rank(name);
        // The children of a node are fields beside its own.
        let is_later = |field: &str| match rank(field) {
            Some(rank) if field.starts_with('$') == (home.prefix == "$") => Some(rank) > own,
            _ => home.prefix == "$" && !field.starts_with('$'),
        };
        let name = format!("{}{name}", home.prefix);
        edit::insert(text, object, &name, out, is_later)
    }

    /// Takes out every statement of a property, so that it has its default.
    fn clear(&mut self, source: &Source, class: &str, name: &str) -> Result<(), Problem> {
        if let Some((file, way)) = in_model(source) {
            return self.set_in_model(&file, &way, class, name, None);
        }
        for origin in source.origins() {
            let Place::Json(steps) = &origin.place else {
                continue;
            };
            if origin.file.to_string_lossy().ends_with(".jsonc") && source.of(name).is_none() {
                continue;
            }
            let (_, file) = self.json(&origin.file)?;
            let Some(object) = edit::at(&file, steps) else {
                continue;
            };
            let mut edits = Vec::new();
            let is_it = |field: &str| script_name(class, field).unwrap_or(field) == name;
            let (mut groups, mut partly) = (Vec::new(), Vec::new());
            if name == "Attributes" {
                groups.extend(group_of(object, "attributes").map(|(field, _)| field));
            }
            if let Some((field, of)) = group_of(object, "properties") {
                let fields = edit::fields(of);
                if fields.iter().any(|(field, _)| is_it(field)) {
                    if fields.iter().all(|(field, _)| is_it(field)) {
                        groups.push(field);
                    } else {
                        partly.push(of);
                    }
                }
            }
            edit::remove(object, |field| groups.contains(&field), &mut edits);
            for of in partly {
                edit::remove(of, is_it, &mut edits);
            }
            self.edit(&origin.file, edits);
        }
        Ok(())
    }

    // Attributes that make references.

    /// Sets or takes out one attribute, where the others are.
    fn set_attribute(
        &mut self,
        source: &Source,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), Problem> {
        let home = match source.of("Attributes") {
            Some(Origin {
                file,
                place: Place::Json(mut steps),
            }) => {
                let under = is_under_properties(&steps);
                steps.truncate(steps.len().saturating_sub(if under { 2 } else { 1 }));
                let prefix = prefix(&steps);
                Some(Home {
                    file: file.to_path_buf(),
                    steps,
                    prefix,
                })
            }
            _ => self.home(source),
        };
        let home = home.ok_or_else(|| homeless(source))?;
        if let Some(value) = value {
            let value = attribute(name, &value.into());
            let value = value.ok_or_else(|| formless(&home.file, name))?;
            return self.add_fields(
                &home,
                "attributes",
                vec![(name.to_owned(), Out::Value(value))],
            );
        }
        let (_, file) = self.json(&home.file)?;
        let object = edit::at(&file, &home.steps).ok_or_else(|| gone(&home.file))?;
        let mut edits = Vec::new();
        if let Some((field, of)) = group_of(object, "attributes") {
            if edit::fields(of).iter().all(|(field, _)| field == name) {
                edit::remove(object, |other| other == field, &mut edits);
            } else {
                edit::remove(of, |field| field == name, &mut edits);
            }
        }
        self.edit(&home.file, edits);
        Ok(())
    }

    /// The id of an instance, which is given one if it has none.
    pub(crate) fn identify(&mut self, source: &Source, new_id: &str) -> Result<String, Problem> {
        self.start(source);
        if let Some(named) = self.id_of(source)? {
            return Ok(named);
        }
        if let Some((file, way)) = in_model(source) {
            self.in_model(&file, &way, |instance| {
                set_attribute(instance, ID, Some(new_id));
                true
            })?;
            return Ok(new_id.to_owned());
        }
        let home = self.home(source).ok_or_else(|| homeless(source))?;
        if home.prefix.is_empty() && !home.steps.is_empty() {
            self.set_attribute(source, ID, Some(new_id))?;
        } else {
            let (text, file) = self.json(&home.file)?;
            let object = edit::at(&file, &home.steps).ok_or_else(|| gone(&home.file))?;
            let edit = self.place_field(&home, &text, object, "id", &Out::text(new_id));
            self.edit(&home.file, vec![edit]);
        }
        Ok(new_id.to_owned())
    }

    /// The id an instance has, if it has one.
    pub(crate) fn id_of(&mut self, source: &Source) -> Result<Option<String>, Problem> {
        self.start(source);
        if let Some((file, way)) = in_model(source) {
            let dom = self.model(&file)?;
            let instance = at(dom, &way).and_then(|id| dom.get_by_ref(id));
            let instance = instance.ok_or_else(|| gone(&file))?;
            return Ok(attribute_text(instance, ID));
        }
        // The attribute wins over an `id`, and a later `id` over an earlier.
        let mut named = None;
        for origin in source.origins().iter().rev() {
            let Place::Json(steps) = &origin.place else {
                continue;
            };
            let Ok((_, file)) = self.json(&origin.file) else {
                continue;
            };
            let Some(object) = edit::at(&file, steps) else {
                continue;
            };
            let text = |node: &Node| node.text().map(str::to_owned);
            let by_attribute = group_of(object, "attributes")
                .and_then(|(_, of)| edit::field(of, ID))
                .and_then(text);
            if by_attribute.is_some() {
                return Ok(by_attribute);
            }
            let is_child = !is_node(origin) && !steps.is_empty();
            let field = if is_node(origin) { "$id" } else { "id" };
            if named.is_none() && !is_child {
                named = edit::field(object, field).and_then(text);
            }
        }
        Ok(named)
    }
}

/// Whether what Windows gives for this name is a file whose name has other capitals.
///
/// Only the name is looked at, and not the folders it is in.
fn has_another_case(file: &Path) -> bool {
    let there = std::fs::canonicalize(file).ok();
    let is_link = std::fs::symlink_metadata(file).is_ok_and(|about| about.is_symlink());
    let there = there.as_deref().and_then(Path::file_name);
    !is_link && there.is_some_and(|there| Some(there) != file.file_name())
}

/// What [`Files`](super::Files) saves by.
impl Changes<'_> {
    /// Makes the edits that wait, so that what they changed can be found in the files.
    /// Gives what could not be made, whose files are left as they were.
    pub(crate) fn settle(&mut self) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (path, file) in &mut self.files {
            if let Err(why) = file.flush(path) {
                problems.push(why);
                file.now.clone_from(&file.was);
            }
        }
        problems
    }

    /// Puts an empty node in a project file, in the node at these steps.
    pub(crate) fn add_node(
        &mut self,
        file: &Path,
        steps: &[Step],
        name: &str,
        class: Option<&str>,
    ) -> Result<(), Problem> {
        self.settle();
        let (text, all) = self.json(file)?;
        let object = edit::at(&all, steps).ok_or_else(|| gone(file))?;
        let class = class.map(|class| ("$className".to_owned(), Out::text(class)));
        let node = Out::Fields(class.into_iter().collect());
        let is_later = |field: &str| !field.starts_with('$') && field > name;
        let edit = edit::insert(&text, object, name, &node, is_later);
        self.edit(file, vec![edit]);
        self.settle();
        Ok(())
    }

    /// Gives a node of a project file the folder its children are in.
    pub(crate) fn add_path(
        &mut self,
        file: &Path,
        steps: &[Step],
        path: &str,
    ) -> Result<(), Problem> {
        self.settle();
        let (text, all) = self.json(file)?;
        let object = edit::at(&all, steps).ok_or_else(|| gone(file))?;
        let home = Home {
            file: file.to_path_buf(),
            steps: steps.to_vec(),
            prefix: "$",
        };
        let edit = self.place_field(&home, &text, object, "path", &Out::text(path));
        self.edit(file, vec![edit]);
        self.settle();
        Ok(())
    }

    /// Puts instances after the children of one in a JSON model.
    pub(crate) fn add_children(
        &mut self,
        file: &Path,
        steps: &[Step],
        children: Vec<Out>,
    ) -> Result<(), Problem> {
        self.settle();
        let (text, all) = self.json(file)?;
        let object = edit::at(&all, steps).ok_or_else(|| gone(file))?;
        let mut children = children.into_iter();
        let list = ["children", "Children"]
            .iter()
            .find_map(|name| edit::field(object, name));
        let edits = match list {
            None => {
                let home = Home {
                    file: file.to_path_buf(),
                    steps: steps.to_vec(),
                    prefix: "",
                };
                let all = Out::Items(children.collect());
                vec![self.place_field(&home, &text, object, "children", &all)]
            }
            Some(list) if edit::items(list).is_empty() => {
                let Some(first) = children.next() else {
                    return Ok(());
                };
                self.edit(file, vec![edit::append(&text, list, &first)]);
                return self.add_children(file, steps, children.collect());
            }
            Some(list) => children
                .map(|child| edit::append(&text, list, &child))
                .collect(),
        };
        self.edit(file, edits);
        self.settle();
        Ok(())
    }

    /// Takes items out of a list, by their numbers in it.
    pub(crate) fn take_items(
        &mut self,
        file: &Path,
        list: &[Step],
        out: &HashSet<usize>,
    ) -> Result<(), Problem> {
        self.settle();
        let (_, all) = self.json(file)?;
        let list = edit::at(&all, list).ok_or_else(|| gone(file))?;
        let mut edits = Vec::new();
        edit::take_out(list, |number| out.contains(&number), &mut edits);
        self.edit(file, edits);
        self.settle();
        Ok(())
    }

    /// Takes a field out of an object.
    pub(crate) fn take_field(
        &mut self,
        file: &Path,
        object: &[Step],
        name: &str,
    ) -> Result<(), Problem> {
        self.settle();
        let (_, all) = self.json(file)?;
        let object = edit::at(&all, object).ok_or_else(|| gone(file))?;
        let mut edits = Vec::new();
        edit::remove(object, |field| field == name, &mut edits);
        self.edit(file, edits);
        self.settle();
        Ok(())
    }

    /// Changes which instances a binary model has. `change` gets the tree, and what is at
    /// each of these ways in it.
    pub(crate) fn change_model(
        &mut self,
        file: &Path,
        ways: &[Vec<usize>],
        change: impl FnOnce(&mut WeakDom, Vec<Ref>),
    ) -> Result<(), Problem> {
        // Refuses a model that is not changed.
        self.in_model(file, &[], |_| true)?;
        let dom = self.model(file)?;
        let found: Option<Vec<Ref>> = ways.iter().map(|way| at(dom, way)).collect();
        change(dom, found.ok_or_else(|| gone(file))?);
        Ok(())
    }

    /// What is to be in a file. None for one that is not to be there.
    pub(crate) fn now(&mut self, file: &Path) -> Result<Option<Vec<u8>>, Problem> {
        let staged = self.staged(file)?;
        staged.flush(file)?;
        Ok(staged.now.clone())
    }

    /// Gives a file other contents, or takes it away.
    pub(crate) fn put(&mut self, file: &Path, bytes: Option<Vec<u8>>) -> Result<(), Problem> {
        let staged = self.staged(file)?;
        staged.edits.clear();
        (staged.json, staged.model, staged.model_changed) = (None, None, false);
        staged.now = bytes;
        Ok(())
    }

    /// The files that are looked at, and whether each is to be there.
    pub(crate) fn staged_files(&self) -> impl Iterator<Item = (&Path, bool)> {
        let files = self.files.iter();
        files.map(|(path, file)| (path.as_path(), file.now.is_some()))
    }
}

/// When a file was last written and how long it is, or none for no file.
pub(crate) type Stamp = Option<(SystemTime, u64)>;

pub(crate) type Stamps = HashMap<PathBuf, Stamp>;

pub(crate) fn stamp(file: &Path) -> Stamp {
    let about = std::fs::metadata(file).ok()?;
    Some((about.modified().ok()?, about.len()))
}

pub(crate) fn changed_by_another(file: &Path) -> Problem {
    Problem::new(
        file,
        None,
        "it was changed by something else since it was read",
        "Read the project again, and make the change to what is there now",
    )
}

const MARK: &str = "\u{feff}";

fn problem(source: &Source, what: impl Into<String>, fix: &str) -> Problem {
    let file = source.origins().last().map(|origin| &*origin.file);
    Problem::new(file.unwrap_or(Path::new("")), None, what, fix)
}

fn gone(file: &Path) -> Problem {
    Problem::new(
        file,
        None,
        "what is to be changed is no longer in it",
        "Read the project again",
    )
}

fn damaged(file: &Path, why: &str) -> Problem {
    let fix = "Save the model again from Studio or the tool that made it";
    Problem::new(
        file,
        None,
        format!("the model in it is damaged: {why}"),
        fix,
    )
}

fn formless(file: &Path, name: &str) -> Problem {
    Problem::new(
        file,
        None,
        format!("its {name} has a value that JSON has no form for"),
        "Keep the instance in a `.rbxm` file",
    )
}

fn homeless(source: &Source) -> Problem {
    let fix = "Give the instance a meta file, or a node in the project file";
    problem(source, "none of its files can state this", fix)
}

/// Where an instance is in a binary model that has all that is said of it.
pub(crate) fn in_model(source: &Source) -> Option<(PathBuf, Vec<usize>)> {
    source
        .origins()
        .iter()
        .find_map(|origin| match &origin.place {
            Place::Model(way) => Some((origin.file.to_path_buf(), way.clone())),
            _ => None,
        })
}

fn at(dom: &WeakDom, way: &[usize]) -> Option<Ref> {
    let top = *dom.root().children().first()?;
    way.iter().try_fold(top, |id, index| {
        dom.get_by_ref(id)?.children().get(*index).copied()
    })
}

/// Whether its file makes a script of another `RunContext` than the default.
fn is_other_script(origin: &Origin) -> bool {
    let name = origin.file.file_name().and_then(|name| name.to_str());
    let name = name.unwrap_or_default();
    origin.place == Place::File
        && [".client.", ".plugin."]
            .iter()
            .any(|kind| name.contains(kind))
}

/// The `properties` or `attributes` of an instance, and what the field is called there.
fn group_of<'n>(object: &'n Node, group: &str) -> Option<(&'n str, &'n Node)> {
    let fields = edit::fields(object).iter().rev();
    let mut fields = fields.filter(|(_, of)| matches!(of.value, Json::Object(_)));
    let found = fields.find(|(field, _)| {
        let plain = field.strip_prefix('$').unwrap_or(field);
        plain == group || (group == "properties" && plain == "Properties")
    });
    found.map(|(field, node)| (field.as_str(), node))
}

/// Whether attributes are stated as a property, where each has its type.
fn is_under_properties(steps: &[Step]) -> bool {
    matches!(steps.last(), Some(Step::Field(field)) if **field == *"Attributes")
}

fn read_attributes(node: &Node) -> Option<Variant> {
    let fields = edit::fields(node).iter();
    let read: Option<Attributes> = fields
        .map(|(name, node)| Some((name.clone(), values::attribute(name, node).ok()?)))
        .collect();
    let read = read?.into();
    Some(plain("Instance", "Attributes", &read))
}

/// Whether both state one type, as `{"Vector3": ...}`.
fn has_one_type(old: &Node, new: &Node) -> bool {
    match (edit::fields(old), edit::fields(new)) {
        ([(old, _)], [(new, _)]) => old == new,
        _ => false,
    }
}

/// How long a field's name is, quotes and all, at the start of a text.
fn name_length(text: &str) -> usize {
    let mut escaped = false;
    for (at, letter) in text.char_indices().skip(1) {
        match letter {
            '"' if !escaped => return at + 1,
            _ => escaped = letter == '\\' && !escaped,
        }
    }
    text.len()
}

fn attribute_text(instance: &Instance, name: &str) -> Option<String> {
    let Variant::Attributes(attributes) = instance.properties.get(&"Attributes".into())? else {
        return None;
    };
    match attributes.get(name)? {
        Variant::String(text) => Some(text.clone()),
        Variant::BinaryString(bytes) => String::from_utf8(bytes.clone().into_vec()).ok(),
        _ => None,
    }
}

fn set_attribute(instance: &mut Instance, name: &str, value: Option<&str>) {
    let key = "Attributes".into();
    let mut attributes = match instance.properties.get(&key) {
        Some(Variant::Attributes(attributes)) => attributes.clone(),
        _ => Attributes::new(),
    };
    match value {
        Some(value) => attributes.insert(name.to_owned(), value.into()),
        None => attributes.remove(name),
    };
    instance.properties.insert(key, attributes.into());
}
