//! What a game's source says by the paths of its assets, changed: a file renamed with all
//! that names it, and paths turned into other references, in the source files or in the tree
//! of a place that is to be written out.
//!
//! Only what is a path and nothing else is changed. What a script puts together, what is in
//! the middle of a longer text and what is in a file that is not ours to write is told of
//! and left.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::value::asset::{asset_id, canonical, reference_to_path, wrong_path};
use placewright_native::asset_folder::{self, id_of_file, is_kept_for_others};
use placewright_native::asset_lock::{self, Lock};
use placewright_native::files;
use placewright_place::Format;
use placewright_project::{each_text, json_texts, write_whole, TextAt};
use toml_edit::{DocumentMut, Item, Value};

use crate::asset_refs::references;
use crate::project::Project;
pub use crate::scripts::paths::Form;
use crate::scripts::paths::{in_source, replaced};

/// What is to become of a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// This takes its place.
    To(String),
    /// It stays, for a reason the developer is told.
    Stays(String),
    /// It stays, and is not what was asked of.
    Other,
}

/// Says what is to become of a path: given in the one way it is [written](canonical), and
/// with how it is there. A path that is not [whole](Form::Whole) stays whatever is said.
pub type Turner<'t> = dyn Fn(&str, Form) -> Turn + 't;

/// A path that was left.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Left {
    /// Where it is: a script and its line, a property, or a file and its line.
    pub at: String,
    /// The path, or the piece of one.
    pub reference: String,
    pub why: String,
    /// Whether it is the whole path, and would have been changed if it could be.
    pub whole: bool,
}

impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.at, self.reference, self.why)
    }
}

/// Why a path that is no whole text stays, in words. Empty for a whole one.
pub fn why_not(form: Form) -> &'static str {
    match form {
        Form::Whole => "",
        Form::Piece => "a script puts it together as it runs",
        Form::Within => "it is in the middle of a longer text",
    }
}

/// One text looked at: what takes its place, if anything does, and how many were changed.
struct Turning<'t> {
    turn: &'t Turner<'t>,
    left: Vec<Left>,
    turned: usize,
}

impl Turning<'_> {
    /// What takes the place of a path, if it is to be changed and can be.
    fn one(&mut self, reference: &str, form: Form, at: &dyn Fn() -> String) -> Option<String> {
        let why = match (self.turn)(&canonical(reference), form) {
            Turn::Other => return None,
            Turn::To(text) if form == Form::Whole => {
                self.turned += 1;
                return Some(text);
            }
            Turn::To(_) => why_not(form).to_owned(),
            Turn::Stays(why) => why,
        };
        self.left.push(Left {
            at: at(),
            reference: reference.trim().to_owned(),
            why,
            whole: form == Form::Whole,
        });
        None
    }

    fn source(&mut self, source: &str, at: &dyn Fn(usize) -> String) -> Option<String> {
        let found = in_source(source);
        let mut changes = Vec::new();
        for written in &found {
            let here = || at(written.line);
            if let Some(to) = self.one(&written.reference, written.form, &here) {
                changes.push((written, to));
            }
        }
        if changes.is_empty() {
            return None;
        }
        let made = replaced(source, &changes);
        if made.is_none() {
            self.turned -= changes.len();
            self.left.extend(changes.iter().map(|(written, _)| {
                Left {
                    at: at(written.line),
                    reference: written.reference.clone(),
                    why: "it is between `[[` and `]]`, where what takes its place cannot be \
                      written. Put it between quotes"
                        .to_owned(),
                    whole: true,
                }
            }));
        }
        made
    }

    /// A text that is no script's source.
    fn text(&mut self, text: &str, at: &dyn Fn() -> String) -> Option<String> {
        if references::is_by_path(text) && text.matches("://").count() == 1 {
            return self.one(text, Form::Whole, at);
        }
        let starts: Vec<usize> = references::starts(text).collect();
        for start in starts {
            let rest = &text[start..];
            if references::is_by_path(rest) {
                let ends = |c: char| c.is_whitespace() || "\"'`<>{}()[],;|\\".contains(c);
                let word = rest.split(ends).next().unwrap_or_default();
                self.one(word, Form::Within, at);
            }
        }
        None
    }
}

/// Turns the paths in the tree of a place, for a copy of it that is written out: see
/// [`placewright_project::Project::write_place`]. Returns how many, and what was left.
pub fn in_tree(
    project: &mut placewright_project::Project,
    turn: &Turner<'_>,
) -> (usize, Vec<Left>) {
    let mut turning = Turning {
        turn,
        left: Vec::new(),
        turned: 0,
    };
    each_text(&mut project.dom, &mut |at, text| {
        in_dom(&mut turning, at, text)
    });
    (turning.turned, turning.left)
}

/// The ids of the meshes that a model file's parts show.
pub fn meshes_of_model(bytes: &[u8]) -> Result<BTreeSet<u64>, String> {
    let mut dom = placewright_place::read_dom(bytes).map_err(|why| why.to_string())?;
    let mut ids = BTreeSet::new();
    each_text(&mut dom, &mut |at, text| {
        if ["MeshId", "MeshContent"].contains(&at.property) {
            ids.extend(asset_id(text));
        }
        None
    });
    Ok(ids)
}

fn in_dom(turning: &mut Turning<'_>, at: TextAt<'_>, text: &str) -> Option<String> {
    match at.is_source {
        true => turning.source(text, &|line| format!("{}:{line}", at.full_name())),
        false => turning.text(text, &|| format!("{}.{}", at.full_name(), at.property)),
    }
}

/// A source file and what it is to hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub path: PathBuf,
    /// How many paths in it are changed.
    pub turned: usize,
    old: Vec<u8>,
    new: Vec<u8>,
}

/// What changing the paths in a game's source files comes to. Nothing is written until
/// [`Edits::write`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edits {
    pub files: Vec<Edit>,
    pub left: Vec<Left>,
}

impl Edits {
    /// Writes the files, each whole. One that was changed since it was read stops it before
    /// any is written, and where one cannot be written those before it are put back.
    pub fn write(&self) -> Result<(), String> {
        for edit in &self.files {
            if std::fs::read(&edit.path).ok().as_ref() != Some(&edit.old) {
                return Err(format!(
                    "`{}` was changed meanwhile. Nothing was written: try again",
                    edit.path.display()
                ));
            }
        }
        for (at, edit) in self.files.iter().enumerate() {
            if let Err(why) = write_whole(&edit.path, &edit.new) {
                let back: Vec<bool> = self.files[..at].iter().map(Edit::put_back).collect();
                return Err(match back.contains(&false) {
                    true => format!("{why}. {NOT_PUT_BACK}"),
                    false => why.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Whether every file holds again what it held.
    fn put_back(&self) -> bool {
        let back: Vec<bool> = self.files.iter().map(Edit::put_back).collect();
        !back.contains(&false)
    }
}

/// What is said where some of what was written stays so.
const NOT_PUT_BACK: &str = "Some files were changed before that and cannot be put back now";

impl Edit {
    fn put_back(&self) -> bool {
        write_whole(&self.path, &self.old).is_ok()
    }
}

/// Which files of a game [`in_sources`] looks in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// Those its places are made from.
    Places,
    /// Those, and the files of the assets folder, as a model names its images.
    PlacesAndAssets,
}

/// Turns the paths in a game's source files: in every script, JSON file, text file and
/// binary model of its places. A place file, an XML model, and TOML and CSV files are read
/// and never changed: a path there is left, with why.
pub fn in_sources(project: &Project, which: Where, turn: &Turner<'_>) -> Result<Edits, String> {
    let classes = Rc::new(placewright_classdata::class_db());
    let mut sources: BTreeSet<PathBuf> = BTreeSet::new();
    for entry in &project.places {
        let world = project.world_path(entry);
        let path = project.place_path(entry);
        let opened = placewright_project::open_over(&path, world.as_deref(), &classes);
        sources.extend(opened.map_err(|why| why.to_string())?.files);
    }
    if which == Where::PlacesAndAssets {
        let folder = project.assets_folder();
        sources.extend(asset_folder::by_path(&folder).files.into_values());
    }
    let mut turning = Turning {
        turn,
        left: Vec::new(),
        turned: 0,
    };
    let mut edits = Edits::default();
    let folder = std::path::absolute(project.folder());
    let folder = folder.unwrap_or_else(|_| project.folder().to_owned());
    for path in sources.into_iter().filter(|path| path.is_file()) {
        let before = turning.turned;
        let old = placewright_native::files::read(&path)?;
        let called = path.strip_prefix(&folder).unwrap_or(&path);
        let called = called.display().to_string().replace('\\', "/");
        if let Some(new) = in_file(&mut turning, &path, &called, &old)? {
            edits.files.push(Edit {
                turned: turning.turned - before,
                path,
                old,
                new,
            });
        }
    }
    edits.left = turning.left;
    Ok(edits)
}

/// What a file is to hold, if anything in it is turned.
fn in_file(
    turning: &mut Turning<'_>,
    path: &Path,
    called: &str,
    old: &[u8],
) -> Result<Option<Vec<u8>>, String> {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let ending = ending.to_ascii_lowercase();
    let at = |line: usize| format!("{called}:{line}");
    let here = || called.to_owned();
    let unread = |why: &dyn fmt::Display| format!("`{}` cannot be read: {why}", path.display());
    if ["rbxm", "rbxmx", "rbxl", "rbxlx"].contains(&&*ending) {
        let Ok(mut dom) = placewright_place::read_dom(old) else {
            // A model of the assets folder that is damaged is told of where it is listed.
            return Ok(None);
        };
        if ending == "rbxm" {
            let in_model = |line: usize| format!("{called}, line {line} of a script");
            let turned = each_text(&mut dom, &mut |text_at, text| match text_at.is_source {
                true => turning.source(text, &in_model),
                false => turning.text(text, &|| format!("{called}: {}", text_at.full_name())),
            });
            if turned == 0 {
                return Ok(None);
            }
            let top = dom.root().children().to_vec();
            let made = placewright_place::write_dom(&dom, &top, Format::Binary);
            return made.map(Some).map_err(|why| unread(&why));
        }
        let what = match &*ending {
            "rbxmx" => "a model kept as XML",
            _ => "a place file",
        };
        only_told(turning, what, |turning| {
            each_text(&mut dom, &mut |text_at, text| {
                let name = || format!("{called}: {}", text_at.full_name());
                match text_at.is_source {
                    true => turning.source(text, &|line| format!("{}:{line}", name())),
                    false => turning.text(text, &name),
                };
                None
            });
        });
        return Ok(None);
    }
    let Ok(text) = std::str::from_utf8(old) else {
        return Ok(None);
    };
    Ok(match &*ending {
        "lua" | "luau" => turning.source(text, &at).map(String::into_bytes),
        "txt" => turning.text(text, &here).map(String::into_bytes),
        "json" | "jsonc" => {
            // One that is not JSON, among the assets, is no font family either.
            let Ok(texts) = json_texts(text) else {
                return Ok(None);
            };
            let mut made = String::with_capacity(text.len());
            let mut from = 0;
            for found in texts {
                if let Some(to) = turning.text(&found.text, &|| at(found.line)) {
                    made.push_str(&text[from..found.range.start]);
                    made.push_str(&serde_json::Value::from(to).to_string());
                    from = found.range.end;
                }
            }
            made.push_str(&text[from..]);
            (from > 0).then(|| made.into_bytes())
        }
        "toml" | "csv" | "yaml" | "yml" => {
            only_told(
                turning,
                &format!("a {} file", ending.to_uppercase()),
                |it| {
                    for (line, text) in text.lines().enumerate() {
                        it.text(text, &|| at(line + 1));
                    }
                },
            );
            None
        }
        _ => None,
    })
}

/// Looks in a file that is not to be changed: each path that would have been is left.
fn only_told(turning: &mut Turning<'_>, what: &str, look: impl FnOnce(&mut Turning<'_>)) {
    let turn = turning.turn;
    let told = |reference: &str, form: Form| match turn(reference, form) {
        // A line of a file is not one text, so what is in it may be the whole of one.
        Turn::To(_) => Turn::Stays(format!("it is in {what}, which is not changed here")),
        other => other,
    };
    let mut inner = Turning {
        turn: &told,
        left: Vec::new(),
        turned: 0,
    };
    look(&mut inner);
    turning.left.extend(inner.left.into_iter().map(|mut left| {
        left.whole = true;
        left
    }));
}

/// A file of the assets folder given another path, with all that names it.
#[derive(Clone, Debug)]
pub struct Rename {
    /// The source files that name it.
    pub edits: Edits,
    /// Each file that gets another path, with the new one: the file, and the one kept beside
    /// it for Roblox, as the MP4 of a WebM.
    pub moves: Vec<(PathBuf, PathBuf)>,
    /// The record of uploads, as it is to be.
    lock: Option<(PathBuf, Lock)>,
    /// The same as `moves`, by the paths in the assets folder.
    renamed: Vec<(String, String)>,
    /// The project's folder, where a rename that is under way is noted.
    project: PathBuf,
}

/// The endings of a file that Roblox is given in the place of another, by that one's.
pub const SENT_FOR: [(&str, &[&str]); 2] =
    [("webm", &["mp4", "mov"]), ("mesh", &["fbx", "gltf", "glb"])];

/// The file beside another, by its path, that Roblox is given in its place, if there is one.
pub fn sent_for<'p>(paths: &'p asset_folder::Paths, path: &str) -> Option<&'p str> {
    let (stem, ending) = path.rsplit_once('.')?;
    let (_, others) = (SENT_FOR.iter()).find(|(of, _)| of.eq_ignore_ascii_case(ending))?;
    others.iter().find_map(|other| {
        let name = format!("{stem}.{other}");
        paths
            .files
            .get_key_value(&name)
            .map(|(name, _)| name.as_str())
    })
}

/// Works out what giving an asset file another path comes to, both paths being in the assets
/// folder. Nothing is written until [`Rename::apply`]. A path of the file's own that stands
/// in a file that is not ours to change is an error, as it would then name nothing; what a
/// script puts together that may name it is in `edits.left`.
pub fn rename(project: &Project, from: &str, to: &str) -> Result<Rename, String> {
    let folder = project.assets_folder();
    let paths = asset_folder::by_path(&folder);
    let Some(old) = paths.files.get(from) else {
        return Err(match paths.in_other_case(from) {
            Some(other) => format!("there is no file `{from}` in the assets folder, but `{other}`"),
            None => format!("there is no file `{from}` in the assets folder"),
        });
    };
    if let Some(why) = wrong_path(to) {
        return Err(format!("no file can be called `{to}`: {why}"));
    }
    if is_kept_for_others(to) {
        return Err(format!(
            "`{to}` is in a folder whose files stand for other references. Choose another"
        ));
    }
    let of_id = |path: &str| !path.contains('/') && id_of_file(Path::new(path)).is_some();
    if of_id(from) || of_id(to) {
        return Err(
            "a file in the assets folder itself whose name is a number is the one of the asset \
             with that id, and is not renamed"
                .to_owned(),
        );
    }
    let mut renamed = vec![(from.to_owned(), to.to_owned())];
    if let (Some(beside), Some((stem, _))) = (sent_for(&paths, from), to.rsplit_once('.')) {
        let ending = beside.rsplit_once('.').map_or("", |(_, ending)| ending);
        renamed.push((beside.to_owned(), format!("{stem}.{ending}")));
    }
    for (from, to) in &renamed {
        let taken = match paths.files.contains_key(to) {
            true => Some(to.as_str()),
            false => paths.in_other_case(to),
        };
        if let Some(taken) = taken.filter(|taken| *taken != from.as_str()) {
            return Err(format!("there is a file `{taken}` already"));
        }
        if from == to {
            return Err(format!("`{from}` is what it is called already"));
        }
    }

    let turn = |reference: &str, form: Form| {
        for (from, to) in &renamed {
            let from = reference_to_path(from);
            if reference == from {
                return Turn::To(reference_to_path(to));
            }
            if form == Form::Piece && from.starts_with(reference) {
                return Turn::Stays(
                    "a script puts a path together from it, which may be this file's".to_owned(),
                );
            }
        }
        Turn::Other
    };
    let mut edits = in_sources(project, Where::PlacesAndAssets, &turn)?;
    let fixed: Vec<String> = (edits.left.iter().filter(|left| left.whole))
        .map(|left| format!("  {left}"))
        .collect();
    if !fixed.is_empty() {
        return Err(format!(
            "`{from}` is named where it cannot be changed here, and would be missing there:\n{}",
            fixed.join("\n")
        ));
    }
    if let Some(edit) = in_project_file(project, &renamed)? {
        edits.files.push(edit);
    }
    let lock_file = asset_lock::beside(&project.path);
    let mut lock = Lock::read(&lock_file)?;
    let before = lock.clone();
    for (from, to) in &renamed {
        lock.rename(from, to);
    }
    let moves = renamed.iter().filter_map(|(from, to)| {
        let old = if from == &renamed[0].0 {
            old
        } else {
            paths.files.get(from)?
        };
        Some((
            old.clone(),
            to.split('/').fold(folder.clone(), |at, part| at.join(part)),
        ))
    });
    Ok(Rename {
        edits,
        moves: moves.collect(),
        lock: (lock != before).then_some((lock_file, lock)),
        project: project.folder().to_owned(),
        renamed,
    })
}

/// The project file with the files it names, as its icon, under their new paths.
fn in_project_file(
    project: &Project,
    renamed: &[(String, String)],
) -> Result<Option<Edit>, String> {
    fn each(item: &mut Item, turn: &mut dyn FnMut(&mut Value)) {
        fn value(of: &mut Value, turn: &mut dyn FnMut(&mut Value)) {
            match of {
                Value::Array(items) => items.iter_mut().for_each(|it| value(it, turn)),
                Value::InlineTable(table) => table.iter_mut().for_each(|(_, it)| value(it, turn)),
                other => turn(other),
            }
        }
        match item {
            Item::Value(of) => value(of, turn),
            Item::Table(table) => table.iter_mut().for_each(|(_, it)| each(it, turn)),
            Item::ArrayOfTables(tables) => tables
                .iter_mut()
                .flat_map(|table| table.iter_mut().map(|(_, it)| it).collect::<Vec<_>>())
                .for_each(|it| each(it, turn)),
            Item::None => {}
        }
    }
    let Ok(old) = std::fs::read(&project.path) else {
        // A project that is not saved yet names nothing.
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&old).into_owned();
    let mut document: DocumentMut = text
        .parse()
        .map_err(|why| format!("`{}` cannot be read: {why}", project.path.display()))?;
    let plain = |path: &str| path.replace('\\', "/").trim_start_matches("./").to_owned();
    let assets = plain(&project.assets.to_string_lossy());
    let assets = assets.trim_end_matches('/').to_owned();
    let mut turned = 0;
    for (from, to) in renamed {
        let from = format!("{assets}/{from}");
        each(document.as_item_mut(), &mut |value| {
            if value.as_str().is_some_and(|text| plain(text) == from) {
                let mut made = Value::from(format!("{assets}/{to}"));
                *made.decor_mut() = value.decor().clone();
                *value = made;
                turned += 1;
            }
        });
    }
    Ok((turned > 0).then(|| Edit {
        path: project.path.clone(),
        turned,
        old,
        new: document.to_string().into_bytes(),
    }))
}

/// The file in the project's own folder that says which rename is under way.
fn note_of(project: &Path) -> PathBuf {
    project.join(files::OWN_FOLDER).join("renaming")
}

impl Rename {
    /// Does it: all of it, or where something cannot be written, none of it. Before anything
    /// is changed it is noted, so that one the computer went off in is
    /// [found](unfinished) and can be finished.
    pub fn apply(&self) -> Result<(), String> {
        let note = files::own_folder(&self.project)?.join("renaming");
        let renamed = serde_json::to_vec(&self.renamed).map_err(|why| why.to_string())?;
        write_whole(&note, &renamed).map_err(|why| why.to_string())?;
        let done = self.apply_noted();
        // What could not be put back is finished later.
        let whole = done.as_ref().err();
        if !whole.is_some_and(|why| why.ends_with(NOT_PUT_BACK)) {
            let _ = std::fs::remove_file(&note);
        }
        done
    }

    fn apply_noted(&self) -> Result<(), String> {
        self.edits.write()?;
        let mut moved = Vec::new();
        let undo = |moved: &[&(PathBuf, PathBuf)], why: String| {
            // Each is tried, whatever became of the one before.
            let back = moved.iter().map(|(from, to)| std::fs::rename(to, from));
            let back: Vec<bool> = back.map(|one| one.is_ok()).collect();
            let back = !back.contains(&false);
            match self.edits.put_back() && back {
                true => format!("{why}. Nothing was changed"),
                false => format!("{why}. {NOT_PUT_BACK}"),
            }
        };
        for pair in &self.moves {
            let (from, to) = pair;
            if let Err(why) = move_file(from, to) {
                return Err(undo(&moved, why));
            }
            moved.push(pair);
        }
        if let Some((file, lock)) = &self.lock {
            if let Err(why) = lock.write(file) {
                return Err(undo(&moved, why));
            }
        }
        Ok(())
    }
}

/// Gives a file another path, and never that of one that is there.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    let failed = |why: &dyn fmt::Display| format!("`{}` cannot be renamed: {why}", from.display());
    // In other letters it may be the file itself.
    let is_itself = || matches!((from.canonicalize(), to.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if to.exists() && !is_itself() {
        return Err(failed(&format!("there is a file `{}` now", to.display())));
    }
    let folder = to.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::rename(from, to))
        .map_err(|why| failed(&why))
}

/// A rename that was begun and never ended, as where the computer went off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    /// Each file and its new path, in the assets folder.
    pub renamed: Vec<(String, String)>,
}

/// The rename of a project that was cut short, if one was.
pub fn unfinished(project: &Project) -> Option<Unfinished> {
    let note = std::fs::read(note_of(project.folder())).ok()?;
    let renamed: Vec<(String, String)> = serde_json::from_slice(&note).ok()?;
    (!renamed.is_empty()).then_some(Unfinished { renamed })
}

impl Unfinished {
    /// Does what is left of it. What is done already is not done again, at whatever moment
    /// it was cut short.
    pub fn finish(&self, project: &Project) -> Result<(), String> {
        let folder = project.assets_folder();
        let there = |path: &String| asset_folder::by_path(&folder).files.contains_key(path);
        let Some((from, to)) = self.renamed.first() else {
            return Ok(());
        };
        if there(from) {
            // The source files come first, so some of them may name the old path still.
            return rename(project, from, to)?.apply();
        }
        let at = |path: &str| {
            path.split('/')
                .fold(folder.clone(), |at, part| at.join(part))
        };
        for (from, to) in self.renamed.iter().filter(|(from, _)| there(from)) {
            move_file(&at(from), &at(to))?;
        }
        let lock_file = asset_lock::beside(&project.path);
        let mut lock = Lock::read(&lock_file)?;
        let before = lock.clone();
        for (from, to) in &self.renamed {
            lock.rename(from, to);
        }
        if lock != before {
            lock.write(&lock_file)?;
        }
        let note = note_of(project.folder());
        std::fs::remove_file(&note).map_err(|why| files::cannot_write(&note, &why))
    }
}
