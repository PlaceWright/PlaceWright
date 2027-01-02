//! Where an instance came from: what a change to it is to be written to.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A step into a JSON file: the name of a field, or the number of an item from 0.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Field(Rc<str>),
    Item(usize),
}

impl From<&str> for Step {
    fn from(name: &str) -> Step {
        Step::Field(name.into())
    }
}

/// A place in a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// All of it: a script's text, or a folder.
    File,
    /// The name of the file or folder, or its ending.
    FileName,
    /// The value these steps lead to in a JSON file. No steps lead to the whole of it.
    Json(Vec<Step>),
    /// The name of the last of these steps, which is a field: in a project file an
    /// instance's name is the name of its field.
    JsonName(Vec<Step>),
    /// An instance in a model file: from the one at its top, the number of the child from
    /// 0 to go to each time. In a place file, which has many at its top, the first number
    /// is which of those.
    Model(Vec<usize>),
}

/// A file and a place in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    /// The file or folder, as an absolute path. One file has one path, by whatever way a
    /// project came to it.
    pub file: Rc<Path>,
    pub place: Place,
}

/// Where a property is in the origin that states it.
#[derive(Clone, Debug)]
enum At {
    Here,
    FileName,
    Name,
    Under(Vec<Step>),
    /// From the top of the file, and not from the origin's place.
    FromTop(Vec<Step>),
}

/// Where an instance came from.
///
/// One instance may be made by several files: a folder, the script in it that the folder
/// becomes, its `init.meta.json`, and the project file that puts the folder in the tree.
#[derive(Clone, Debug, Default)]
pub struct Source {
    origins: Vec<Origin>,
    said: HashMap<Rc<str>, (usize, At)>,
    /// The folder on disk whose files are this instance's children, where it has one.
    pub folder: Option<PathBuf>,
    /// What its files say of instances that they do not know of: true to keep them, false
    /// to remove them. None where they do not say.
    pub keeps_unknown: Option<bool>,
    /// A node of a project file says what it is with no `$path`.
    pub(crate) without_path: bool,
}

impl Source {
    /// All that made the instance. Each was laid over the ones before it.
    pub fn origins(&self) -> &[Origin] {
        &self.origins
    }

    /// Where a property the instance has is stated, by its name for scripts; `Name` and
    /// `ClassName` too. None for what nothing stated, such as a class that was inferred
    /// from a service's name.
    ///
    /// What a model file holds is not told apart: it is at the instance's place there.
    pub fn of(&self, property: &str) -> Option<Origin> {
        let Some((index, at)) = self.said.get(property) else {
            let in_model = |origin: &&Origin| matches!(origin.place, Place::Model(_));
            return self.origins.iter().find(in_model).cloned();
        };
        let origin = self.origins.get(*index)?;
        let steps = || match &origin.place {
            Place::Json(steps) => steps.clone(),
            _ => Vec::new(),
        };
        let place = match at {
            At::Here => origin.place.clone(),
            At::FileName => Place::FileName,
            At::Name => Place::JsonName(steps()),
            At::FromTop(steps) => Place::Json(steps.clone()),
            At::Under(more) => Place::Json([steps(), more.clone()].concat()),
        };
        Some(Origin {
            file: origin.file.clone(),
            place,
        })
    }

    /// Whether the instances that its files do not know of are kept, in a place the project
    /// is laid over: as they say, and where they do not, only where the instance is from a
    /// node with no `$path`.
    pub fn keeps(&self) -> bool {
        self.keeps_unknown.unwrap_or(self.without_path)
    }

    pub(crate) fn add(&mut self, file: Rc<Path>, place: Place) {
        self.origins.push(Origin { file, place });
    }

    /// The names of the properties that are stated, where that is told apart.
    pub(crate) fn stated(&self) -> impl Iterator<Item = &str> {
        self.said.keys().map(|name| &**name)
    }

    /// Whether the last origin states the property.
    pub(crate) fn just_said(&self, property: &str) -> bool {
        let said = self.said.get(property);
        said.is_some_and(|(index, _)| index + 1 == self.origins.len())
    }

    fn say(&mut self, property: &str, at: At) {
        let last = self.origins.len().saturating_sub(1);
        self.said.insert(property.into(), (last, at));
    }

    /// The last origin is what states the property.
    pub(crate) fn say_here(&mut self, property: &str) {
        self.say(property, At::Here);
    }

    /// The last origin's file name states it.
    pub(crate) fn say_by_file_name(&mut self, property: &str) {
        self.say(property, At::FileName);
    }

    /// The field that the last origin is the value of states it, by its name.
    pub(crate) fn say_by_name(&mut self, property: &str) {
        self.say(property, At::Name);
    }

    /// These fields of the last origin state it.
    pub(crate) fn say_under(&mut self, property: &str, steps: &[&str]) {
        let steps = steps.iter().map(|step| Step::from(*step)).collect();
        self.say(property, At::Under(steps));
    }

    /// This field of the last origin's file states it.
    pub(crate) fn say_from_top(&mut self, property: &str, field: &str) {
        self.say(property, At::FromTop(vec![field.into()]));
    }

    /// A reference is stated by an attribute, wherever the attributes are.
    pub(crate) fn say_by_attribute(&mut self, property: &str, attribute: &str) {
        let Some((index, at)) = self.said.get("Attributes") else {
            return;
        };
        let at = match at {
            At::Under(steps) => {
                let attribute = Step::from(attribute);
                At::Under([steps.as_slice(), &[attribute]].concat())
            }
            other => other.clone(),
        };
        self.said.insert(property.into(), (*index, at));
    }

    /// Has what a model file states of the instance, which is not told apart there, stated by
    /// that file, as is needed where the instance is also in another.
    pub(crate) fn say_of_model<'a>(&mut self, properties: impl Iterator<Item = &'a str>) {
        let in_model = |origin: &Origin| matches!(origin.place, Place::Model(_));
        let Some(index) = self.origins.iter().position(in_model) else {
            return;
        };
        let names = ["ClassName"].into_iter().chain(properties);
        for name in names {
            self.said.entry(name.into()).or_insert((index, At::Here));
        }
    }

    /// Takes in what made another copy of the same instance, laid over this one.
    pub(crate) fn join(&mut self, other: Source) {
        let before = self.origins.len();
        self.origins.extend(other.origins);
        let said = other.said.into_iter();
        self.said
            .extend(said.map(|(name, (index, at))| (name, (before + index, at))));
        self.folder = other.folder.or(self.folder.take());
        self.keeps_unknown = other.keeps_unknown.or(self.keeps_unknown);
        self.without_path |= other.without_path;
    }
}
