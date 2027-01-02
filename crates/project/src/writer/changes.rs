//! Changes to instances, written back to the files they came from.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use placewright_classdata::names::replaced_by;
use placewright_classdata::script_name;
use placewright_core::ClassDb;
use placewright_place::{detect, read_dom, write_dom, Format};
use rbx_dom_weak::{Instance, WeakDom};
use rbx_types::{Attributes, Variant};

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
struct Staged {
    was: Option<Vec<u8>>,
    now: Option<Vec<u8>>,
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
fn in_project(steps: &[Step]) -> bool {
    matches!(steps.first(), Some(Step::Field(field)) if **field == *"tree")
}

fn is_node(origin: &Origin) -> bool {
    matches!(&origin.place, Place::Json(steps) if in_project(steps))
}

fn prefix(steps: &[Step]) -> &'static str {
    if in_project(steps) {
        "$"
    } else {
        ""
    }
}

fn is_meta(file: &Path) -> bool {
    file.to_string_lossy().ends_with(".meta.json")
}

impl<'a> Changes<'a> {
    pub fn new(classes: &'a ClassDb) -> Changes<'a> {
        Changes {
            defaults: Defaults::new(classes),
            files: BTreeMap::new(),
        }
    }

    /// The files that writing would make, change or remove.
    pub fn files(&self) -> Vec<&Path> {
        let changed = self.files.iter().filter(|(_, file)| file.was != file.now);
        changed.map(|(path, _)| path.as_path()).collect()
    }

    /// What a file is to be: its bytes, or none where it is to be removed. None for a file
    /// that stays as it is.
    pub fn content(&self, file: &Path) -> Option<Option<&[u8]>> {
        let staged = self.files.get(file)?;
        (staged.was != staged.now).then_some(staged.now.as_deref())
    }

    /// Writes the files, each replaced whole. Nothing is written if one of them is not as
    /// it was when its change was made.
    pub fn write(self) -> Result<Vec<PathBuf>, Problem> {
        let changed = self.files.into_iter().filter(|(_, of)| of.was != of.now);
        let changed: Vec<(PathBuf, Staged)> = changed.collect();
        for (path, file) in &changed {
            if disk::read(path)? != file.was {
                return Err(Problem::new(
                    path,
                    None,
                    "it was changed by something else since it was read",
                    "Read the project again, and make the change to what is there now",
                ));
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
        self.edit(&file, &text, edits);
        Ok(())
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
        self.edit(file, text, edits);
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
                self.edit(&file, &text, edits);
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
                self.edit(&file, &text, edits);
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

    fn staged(&mut self, file: &Path) -> Result<&mut Staged, Problem> {
        if !self.files.contains_key(file) {
            let was = disk::read(file)?;
            let now = was.clone();
            self.files.insert(file.to_owned(), Staged { was, now });
        }
        Ok(self.files.get_mut(file).expect("a file just put there"))
    }

    /// A JSON file's text and what is in it. One that is not there is an empty object.
    fn json(&mut self, file: &Path) -> Result<(String, Node), Problem> {
        if file.to_string_lossy().ends_with(".jsonc") {
            return Err(Problem::new(
                file,
                None,
                "files that end in `.jsonc` are not changed, since the comments in them \
                 could then say what is no longer so",
                "Change it in a code editor, or rename it to end in `.json`",
            ));
        }
        let bytes = self.staged(file)?.now.clone();
        let bytes = bytes.unwrap_or_else(|| b"{}\n".to_vec());
        let text = String::from_utf8(bytes).unwrap_or_default();
        let text = text.strip_prefix(MARK).unwrap_or(&text).to_owned();
        match parse(&text) {
            Ok(Some(node)) => Ok((text, node)),
            Ok(None) => Err(gone(file)),
            Err((line, what)) => {
                let what = format!("it is not JSON: {what}");
                Err(Problem::new(file, line, what, "Correct the JSON there"))
            }
        }
    }

    fn edit(&mut self, file: &Path, text: &str, edits: Vec<Edit>) {
        if edits.is_empty() {
            return;
        }
        let new = edit::apply(text, edits);
        let Some(staged) = self.files.get_mut(file) else {
            return;
        };
        let has_mark = |bytes: &Vec<u8>| bytes.starts_with(MARK.as_bytes());
        let mark = staged.now.as_ref().is_some_and(has_mark);
        let mark = if mark { MARK } else { "" };
        staged.now = Some(format!("{mark}{new}").into_bytes());
        // A meta file that says nothing is not needed, and was made here or is as good.
        let is_empty = matches!(parse(&new), Ok(Some(node)) if edit::fields(&node).is_empty());
        if is_meta(file) && is_empty && !new.contains("//") && !new.contains("/*") {
            staged.now = None;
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

    fn model(&mut self, file: &Path) -> Result<WeakDom, Problem> {
        let bytes = self.staged(file)?.now.clone().unwrap_or_default();
        read_dom(&bytes).map_err(|why| damaged(file, &why.to_string()))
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
        let mut dom = self.model(file)?;
        let id = at(&dom, way).ok_or_else(|| gone(file))?;
        if !change(dom.get_by_ref_mut(id).ok_or_else(|| gone(file))?) {
            return Ok(());
        }
        let top = dom.root().children().to_vec();
        let bytes = write_dom(&dom, &top, Format::Binary).map_err(|why| damaged(file, &why))?;
        self.staged(file)?.now = Some(bytes);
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
                        self.edit(&home.file, &text, edits);
                        continue;
                    }
                    None => edit::insert(&text, of, &name, &out, |field| *field > *name),
                },
                None => {
                    let out = Out::Fields(vec![(name, out)]);
                    self.place_field(home, &text, object, group, &out)
                }
            };
            self.edit(&home.file, &text, vec![edit]);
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
            let (text, file) = self.json(&origin.file)?;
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
            self.edit(&origin.file, &text, edits);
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
        let (text, file) = self.json(&home.file)?;
        let object = edit::at(&file, &home.steps).ok_or_else(|| gone(&home.file))?;
        let mut edits = Vec::new();
        if let Some((field, of)) = group_of(object, "attributes") {
            if edit::fields(of).iter().all(|(field, _)| field == name) {
                edit::remove(object, |other| other == field, &mut edits);
            } else {
                edit::remove(of, |field| field == name, &mut edits);
            }
        }
        self.edit(&home.file, &text, edits);
        Ok(())
    }

    /// The id of an instance, which is given one if it has none.
    fn identify(&mut self, source: &Source, new_id: &str) -> Result<String, Problem> {
        if let Some((file, way)) = in_model(source) {
            let dom = self.model(&file)?;
            let instance = at(&dom, &way).and_then(|id| dom.get_by_ref(id));
            let instance = instance.ok_or_else(|| gone(&file))?;
            if let Some(named) = attribute_text(instance, ID) {
                return Ok(named);
            }
            self.in_model(&file, &way, |instance| {
                set_attribute(instance, ID, Some(new_id));
                true
            })?;
            return Ok(new_id.to_owned());
        }
        // The attribute wins over an `id`, and a later `id` over an earlier.
        let mut named = None;
        for origin in source.origins().iter().rev() {
            let Place::Json(steps) = &origin.place else {
                continue;
            };
            let Some(bytes) = self.staged(&origin.file)?.now.clone() else {
                continue;
            };
            let text = String::from_utf8(bytes).unwrap_or_default();
            let Ok(Some(file)) = parse(&text) else {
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
                return Ok(by_attribute.unwrap_or_default());
            }
            let is_child = !is_node(origin) && !steps.is_empty();
            let field = if is_node(origin) { "$id" } else { "id" };
            if named.is_none() && !is_child {
                named = edit::field(object, field).and_then(text);
            }
        }
        if let Some(named) = named {
            return Ok(named);
        }
        let home = self.home(source).ok_or_else(|| homeless(source))?;
        if home.prefix.is_empty() && !home.steps.is_empty() {
            self.set_attribute(source, ID, Some(new_id))?;
        } else {
            let (text, file) = self.json(&home.file)?;
            let object = edit::at(&file, &home.steps).ok_or_else(|| gone(&home.file))?;
            let edit = self.place_field(&home, &text, object, "id", &Out::text(new_id));
            self.edit(&home.file, &text, vec![edit]);
        }
        Ok(new_id.to_owned())
    }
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
fn in_model(source: &Source) -> Option<(PathBuf, Vec<usize>)> {
    source
        .origins()
        .iter()
        .find_map(|origin| match &origin.place {
            Place::Model(way) => Some((origin.file.to_path_buf(), way.clone())),
            _ => None,
        })
}

fn at(dom: &WeakDom, way: &[usize]) -> Option<rbx_types::Ref> {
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
