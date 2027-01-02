//! Joining three versions of one file: the one two sides began from, and what each made of
//! it. It is done instance by instance and property by property, and asks only where both
//! changed one thing differently or one changed what the other deleted.
//!
//! [`merge`] gives a [`Merge`], with its [`Question`]s. Once each has an answer,
//! [`Merge::file`] is the joined file: ours, with what theirs changed.

mod decide;
mod model;
mod pair;
mod shape;
mod terrain;
mod text;
mod version;
mod words;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use placewright_core::ClassDb;
use placewright_place::{detect, Format};
pub use placewright_terrain::join::{Area, Moved, Side};
use rbx_types::Variant;

use crate::rules::{by_ending, Kind as File};
use crate::source::Place;
use crate::writer::disk;
use crate::writer::values::Defaults;
use crate::Problem;
use version::{Key, Kind, Val, Version};

const SIDES: [Side; 3] = [Side::Common, Side::Ours, Side::Theirs];

/// What a question is about.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum What {
    /// A property, by its name for scripts. Some are asked about together, as what makes the
    /// shape of a union is: it is then the first of them.
    Property(String),
    Attribute(String),
    /// A field of a JSON file that is neither, by the name it has there, such as `id`.
    Field(String),
    Name,
    /// The class, and with it everything that is stated of the instance itself: one side
    /// changed the class and the other something else of it.
    Class,
    /// What it is in. Where each side moved an instance into what the other moved, it is
    /// asked once for all of them.
    Parent,
    /// The order of its children.
    Order,
    /// One side deleted it, and the other changed it or something in it, or refers to it.
    Deleted {
        by: Side,
    },
    /// Voxels of a terrain.
    Area(Area),
    /// A material slot of a terrain.
    Slot(u8),
    /// The comments in a JSON file. The answer is the version whose text is kept where
    /// nothing else says what it is to be.
    Comments,
}

/// What a version has of what is asked about.
#[derive(Clone, Debug, PartialEq)]
pub enum Stated {
    /// It states nothing: for a property, that it is at its default.
    Nothing,
    Value(Variant),
    /// In words, for what is not one value.
    Words(String),
}

/// Something both sides changed, that one of the three versions is to be chosen for.
#[derive(Clone, Debug)]
pub struct Question {
    /// The names of the instance and of all it is in, from the top of the file, with dots
    /// between. Empty for one about the whole file.
    pub path: String,
    pub class: String,
    pub what: What,
    /// What the common version, ours and theirs have.
    pub values: [Stated; 3],
    /// Where the instance is in each version of the file, as [`crate::Source`] tells it.
    pub at: [Option<Place>; 3],
    pub answer: Option<Side>,
}

/// An instance of the joined file.
#[derive(Clone, Debug)]
pub struct Joined {
    pub name: String,
    pub class: String,
    /// Which of the list it is in. None for one at the top.
    pub parent: Option<usize>,
    /// Where it is in the common version, ours and theirs. In none but one for what a side
    /// added.
    pub at: [Option<Place>; 3],
}

/// Three versions of a file, joined but for its questions.
pub struct Merge {
    path: PathBuf,
    versions: [Version; 3],
    nodes: Vec<Node>,
    /// The instance of the joined file that each of a version is.
    of: [Vec<usize>; 3],
    questions: Vec<Question>,
    asks: Vec<Ask>,
    /// Whose text a JSON file is written over.
    base: Pick,
    terrains: Vec<terrain::Ground>,
    /// The joined file where no more than one side changed it.
    settled: Option<Side>,
}

/// An instance, in the versions that have it.
#[derive(Default)]
struct Node {
    of: [Option<usize>; 3],
    /// What is not the same in all versions that have it.
    picks: BTreeMap<Key, Pick>,
    parent: Pick,
    order: Pick,
    /// Deleted with nothing to ask.
    is_gone: bool,
    /// The question whether it is deleted, and who would.
    deleted: Option<usize>,
}

/// Where a value of the joined file is from.
#[derive(Clone, Debug)]
enum Pick {
    From(Side),
    Ask(usize),
    /// Made of both.
    Made(Val),
    Ground(usize),
}

impl Default for Pick {
    fn default() -> Pick {
        Pick::From(Side::Ours)
    }
}

/// What the answer to a question settles.
enum Ask {
    /// What picks name it, or whether instances are there.
    Picks,
    Parent(Vec<usize>),
    Area(usize, usize),
    Slot(usize, usize),
}

/// Joins what two sides made of a file. `path` says what kind of file it is, by its ending:
/// a `.model.json`, `.meta.json` or `.project.json`, or a model or place file. A version
/// with no bytes is for a file that was not there.
pub fn merge(
    path: &Path,
    [common, ours, theirs]: [&[u8]; 3],
    classes: &ClassDb,
) -> Result<Merge, Problem> {
    let (kind, name) = kind_of(path, [common, ours, theirs])?;
    let mut defaults = Defaults::new(classes);
    let mut read = |bytes: &[u8], whose: &str| {
        let read = Version::read(kind, bytes, &name, &mut defaults);
        read.map_err(|(line, what)| {
            let fix = "Correct it there, and join them again";
            Problem::new(path, line, format!("{whose}: {what}"), fix)
        })
    };
    let versions = [
        read(common, "in the common version")?,
        read(ours, "in our version")?,
        read(theirs, "in their version")?,
    ];
    let settled = if common == theirs || ours == theirs {
        Some(Side::Ours)
    } else if common == ours {
        Some(Side::Theirs)
    } else {
        None
    };
    Ok(decide::decide(path.to_owned(), versions, settled, classes))
}

fn kind_of(path: &Path, versions: [&[u8]; 3]) -> Result<(Kind, String), Problem> {
    let refused = |what: &str, fix: &str| Err(Problem::new(path, None, what, fix));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if name.ends_with(".jsonc") {
        return refused(
            "files that end in `.jsonc` are not joined, since the comments in them could then \
             say what is no longer so",
            "Join it in a code editor, or rename it to end in `.json`",
        );
    }
    if let Some(short) = name.strip_suffix(".meta.json") {
        return Ok((Kind::Meta, short.to_owned()));
    }
    let lower = name.to_ascii_lowercase();
    let is_place = lower.ends_with(".rbxl") || lower.ends_with(".rbxlx");
    match by_ending(&name) {
        Some((File::Project, short)) => return Ok((Kind::Project, short.to_owned())),
        Some((File::JsonModel, short)) => return Ok((Kind::Model, short.to_owned())),
        Some((File::Model, _)) => {}
        _ if is_place => {}
        _ => {
            return refused(
                "it is not a file of instances",
                "Name a .model.json, .meta.json, .project.json, .rbxm or .rbxmx file",
            )
        }
    }
    // What ours is in is what it is written in.
    let [common, ours, theirs] = versions.map(detect);
    let format = ours.or(theirs).or(common).unwrap_or(Format::Binary);
    Ok((Kind::Dom(format), String::new()))
}

impl Merge {
    /// What is asked, answered or not. An answer may add one at the end: where the answers
    /// put two instances into each other, what each is in is asked for both together.
    pub fn questions(&self) -> &[Question] {
        &self.questions
    }

    /// Answers a question, by its place in [`Merge::questions`]. It may be answered again.
    pub fn answer(&mut self, index: usize, side: Side) {
        self.questions[index].answer = Some(side);
        match self.asks[index] {
            Ask::Area(ground, area) => self.terrains[ground].join.answer_area(area, side),
            Ask::Slot(ground, slot) => self.terrains[ground].join.answer_slot(slot, side),
            _ => {}
        }
        self.find_circles();
    }

    /// How many questions have no answer yet.
    pub fn open(&self) -> usize {
        let open = self.questions.iter().filter(|it| it.answer.is_none());
        open.count()
    }

    /// The instances of the joined file by the answers so far, each after its parent. What
    /// has no answer yet is as in `unanswered`.
    pub fn instances(&self, unanswered: Side) -> Vec<Joined> {
        let shape = self.shape(unanswered);
        let mut found = Vec::new();
        let mut left = vec![(version::ROOT, None)];
        while let Some((node, parent)) = left.pop() {
            let mut here = None;
            // The object of a project file is no instance.
            if node != version::ROOT && !self.is_file(node) {
                here = Some(found.len());
                found.push(Joined {
                    name: self.name_of(node, &shape),
                    class: self.class_of(node, &shape),
                    parent,
                    at: self.places(node),
                });
            }
            let children = shape.children[node].iter().rev();
            left.extend(children.map(|child| (*child, here)));
        }
        found
    }

    /// The joined file, once every question has an answer. It is ours, byte for byte, where
    /// theirs changed nothing that ours has not.
    pub fn file(&self) -> Result<Option<Vec<u8>>, Problem> {
        if self.open() > 0 {
            return Ok(None);
        }
        self.preview(Side::Ours).map(Some)
    }

    /// The joined file by the answers so far, with what has none as in `unanswered`.
    pub fn preview(&self, unanswered: Side) -> Result<Vec<u8>, Problem> {
        match self.settled {
            Some(side) => Ok(self.versions[side as usize].bytes.clone()),
            None if self.versions[0].kind.is_json() => self.json(unanswered),
            None => self.model(unanswered),
        }
    }

    /// Writes the joined file, in the place of what is there, if it is not that already.
    /// It is an error while a question has no answer.
    pub fn write(&self, to: &Path) -> Result<(), Problem> {
        let Some(bytes) = self.file()? else {
            return Err(Problem::new(
                to,
                None,
                "both sides changed the same things in it, and it is not said whose to keep",
                "Answer every question first",
            ));
        };
        if disk::read(to)?.as_ref() == Some(&bytes) {
            return Ok(());
        }
        disk::replace(to, &bytes)
    }

    /// The material slots of their terrain that got another number, as ours has another
    /// material there. A script that names such a slot by its number is to be changed.
    pub fn moved_slots(&self) -> Vec<Moved> {
        let all = self.terrains.iter();
        all.flat_map(|ground| ground.join.moved().iter().copied())
            .collect()
    }

    /// The places of a terrain where the work of two versions meets, by the answers so far:
    /// nobody has seen them side by side.
    pub fn borders(&self) -> Vec<Area> {
        let all = self.terrains.iter();
        all.flat_map(|ground| ground.join.borders()).collect()
    }

    fn places(&self, node: usize) -> [Option<Place>; 3] {
        SIDES.map(|side| {
            let item = self.nodes[node].of[side as usize]?;
            Some(self.versions[side as usize].place(item))
        })
    }

    /// Whether it is the object of a project file, which the tree is in.
    fn is_file(&self, node: usize) -> bool {
        let is_project = self.versions[0].kind == Kind::Project;
        is_project && self.parent_in_any(node) == Some(version::ROOT)
    }

    fn parent_in_any(&self, node: usize) -> Option<usize> {
        SIDES.iter().find_map(|side| self.parent_in(node, *side))
    }

    /// What an instance is in, in one version.
    fn parent_in(&self, node: usize, side: Side) -> Option<usize> {
        let side = side as usize;
        let item = self.nodes[node].of[side]?;
        (item != version::ROOT).then(|| self.of[side][self.versions[side].items[item].parent])
    }

    fn unreadable(&self, why: &str) -> Problem {
        let what = format!("the joined file cannot be written: {why}");
        Problem::new(&self.path, None, what, "Join it by hand, and report this")
    }
}

impl fmt::Debug for Merge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut merge = f.debug_struct("Merge");
        merge.field("path", &self.path);
        merge.field("questions", &self.questions);
        merge.finish_non_exhaustive()
    }
}
