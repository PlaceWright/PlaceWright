//! A whole game's folder, the one with `placewright.toml`: what a path that someone gives is
//! of, and making such a folder from a place file, from a Rojo project or from nothing.
//!
//! A program that works on projects asks [`look_at`] what it was given. Nothing here writes
//! to a place file it was given, or to a Rojo project's own files.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use placewright_core::ClassDb;
use toml_edit::{value, ArrayOfTables, DocumentMut, Item, Table};

use crate::open::{absolute, entry_of, is_project_file, is_same, place_bytes, GAME_FILE};
use crate::reader::DEFAULT_PROJECTS;
use crate::writer::disk;
use crate::{name_of, project_file, read, Folder, Options, Problem};

/// The folder that a game's places are in, each in one of its own.
const PLACES: &str = "places";

/// Where what is moved waits until all of it was, from the folder it was in.
const MOVING: &str = ".placewright-moving";

/// What a path that someone gave is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given {
    /// A game, and the place of it to begin with: the one given, or its start place.
    Game { game: PathBuf, place: PathBuf },
    /// A place file that no game lists, which can be [imported](import).
    PlaceFile(PathBuf),
    /// The file of a Rojo project in the folder of a game that does not list it, which can
    /// be [added](add) to it.
    Unlisted { game: PathBuf, project: PathBuf },
    /// The file of a Rojo project of no game, which one can be made [round](ways).
    Project(PathBuf),
    /// A folder with none of these. An empty one can be [begun](begin) in.
    Folder { empty: bool },
}

/// Finds what a path is of. What is in a game's folder is of that game.
pub fn look_at(path: &Path) -> Result<Given, Problem> {
    let path = absolute(path);
    if !path.exists() {
        return Err(Problem::new(
            &path,
            None,
            "it is not there",
            "Check its path",
        ));
    }
    if path.file_name() == Some(OsStr::new(GAME_FILE)) {
        return game(path);
    }
    if path.is_dir() {
        let own = path.join(GAME_FILE);
        if own.is_file() {
            return game(own);
        }
        if let Some(project) = project_in(&path)? {
            return of_project(project);
        }
        return match game_above(&path) {
            Some(file) => game(file),
            None => Ok(Given::Folder {
                empty: !disk::has_any(&path)?,
            }),
        };
    }
    if is_project_file(&path) {
        return of_project(path);
    }
    let ending = path.extension().map(OsStr::to_ascii_lowercase);
    if ending.is_some_and(|ending| ending == "rbxl" || ending == "rbxlx") {
        return Ok(match listing(&path)? {
            Some((game, place)) => Given::Game { game, place },
            None => Given::PlaceFile(path),
        });
    }
    Err(Problem::new(
        &path,
        None,
        "it is not a project, and none can be made of it",
        "Give a project's folder, a .rbxl or .rbxlx file, or a folder with a Rojo project",
    ))
}

fn game(file: PathBuf) -> Result<Given, Problem> {
    let place = start_place(&file)?;
    Ok(Given::Game { game: file, place })
}

/// The project file in a folder: the default one, or else the only one.
fn project_in(folder: &Path) -> Result<Option<PathBuf>, Problem> {
    let default = project_file(folder);
    if default != folder {
        return Ok(Some(default));
    }
    let mut found: Vec<PathBuf> = listed(folder)?
        .into_iter()
        .filter(|path| is_project_file(path) && path.is_file())
        .collect();
    found.sort();
    match found.len() {
        0 | 1 => Ok(found.pop()),
        _ => Err(Problem::new(
            folder,
            None,
            "there are several Rojo projects in it",
            format!("Give one of them, such as {}", found[0].display()),
        )),
    }
}

fn listed(folder: &Path) -> Result<Vec<PathBuf>, Problem> {
    let unreadable = |why: io::Error| {
        let what = format!("the folder cannot be read: {why}");
        Problem::new(folder, None, what, "Check its path")
    };
    let entries = fs::read_dir(folder).map_err(unreadable)?;
    entries
        .map(|entry| entry.map(|entry| entry.path()).map_err(unreadable))
        .collect()
}

fn of_project(project: PathBuf) -> Result<Given, Problem> {
    if let Some((game, place)) = listing(&project)? {
        return Ok(Given::Game { game, place });
    }
    let is_place = read(&project)?.is_place();
    match game_above(&project) {
        Some(game) if is_place => Ok(Given::Unlisted { game, project }),
        // Something that the game's places share.
        Some(file) => game(file),
        None if is_place => Ok(Given::Project(project)),
        None => Err(Problem::new(
            &project,
            None,
            "the Rojo project is a model and not a place",
            "Give a project whose `tree` has the `$className` \"DataModel\"",
        )),
    }
}

fn game_above(path: &Path) -> Option<PathBuf> {
    let mut files = path.ancestors().skip(1).map(|above| above.join(GAME_FILE));
    files.find(|file| file.is_file())
}

/// The nearest game that lists a place, by its own file or by the one its world is from, and
/// the place.
fn listing(file: &Path) -> Result<Option<(PathBuf, PathBuf)>, Problem> {
    for folder in file.ancestors().skip(1) {
        let game = folder.join(GAME_FILE);
        if !game.is_file() {
            continue;
        }
        let document = document(&game)?;
        let places = document.get("places").and_then(Item::as_array_of_tables);
        let has_world = |place: &&Table| {
            let world = place.get("world").and_then(Item::as_str);
            world.is_some_and(|world| is_same(&folder.join(world), file))
        };
        let of_world = || places.into_iter().flatten().find(has_world);
        if let Some(entry) = entry_of(&document, folder, file).or_else(of_world) {
            let place = entry.get("file").and_then(Item::as_str);
            return Ok(place.map(|place| (game, folder.join(place))));
        }
    }
    Ok(None)
}

fn document(game: &Path) -> Result<DocumentMut, Problem> {
    let bytes = disk::read(game)?.unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let broken = |why| crate::open::broken(game, &text, &why);
    text.parse().map_err(broken)
}

/// The place a game begins in, or its first.
pub fn start_place(game: &Path) -> Result<PathBuf, Problem> {
    let document = document(game)?;
    let places = document.get("places").and_then(Item::as_array_of_tables);
    let places: Vec<&Table> = places.into_iter().flatten().collect();
    let starts = |place: &&&Table| place.get("start").and_then(Item::as_bool) == Some(true);
    let first = places.iter().find(starts).or(places.first());
    let file = first.and_then(|place| place.get("file")?.as_str());
    let file = file.ok_or_else(|| {
        Problem::new(
            game,
            None,
            "it lists no place",
            "Add a [[places]] with the `file` of one",
        )
    })?;
    Ok(game.parent().unwrap_or(Path::new("")).join(file))
}

/// What a game is called by its file, or by its folder where that says nothing.
pub fn game_name(game: &Path) -> String {
    let said = document(game).ok().and_then(|document| {
        let name = document.get("game")?.get("name")?.as_str()?;
        Some(name.trim().to_owned()).filter(|name| !name.is_empty())
    });
    said.unwrap_or_else(|| last_name(game.parent().unwrap_or(game)))
}

fn last_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Where a game's file goes, for a Rojo project that is of none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// In the folder above the project's, which stays as it is.
    Above,
    /// Where the project's files were, which are moved into `places/`.
    Moved,
    /// Beside the project's files.
    Beside,
}

/// A way to make a game round a Rojo project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub to: Where,
    /// The game's folder.
    pub folder: PathBuf,
    /// The project's file from there, as it will be.
    pub file: String,
    /// The project's own file, as it is.
    project: PathBuf,
}

/// The ways to make a game round a Rojo project's file, the best first.
pub fn ways(project: &Path) -> Vec<Way> {
    let project = absolute(project);
    let own = project.parent().unwrap_or(Path::new("")).to_owned();
    let name = last_name(&project);
    let way = |to, folder: PathBuf, file| Way {
        to,
        folder,
        file,
        project: project.clone(),
    };
    let repository = repository(&own);
    let beside = way(Where::Beside, own.clone(), name.clone());
    let first = match folder_above(&own, repository.as_deref()) {
        Some(above) => {
            let from = own.strip_prefix(&above).unwrap_or(&own).join(&name);
            Some(way(Where::Above, above, with_slashes(&from)))
        }
        None if repository.is_none() => {
            let file = format!("{PLACES}/{}/{name}", last_name(&own));
            Some(way(Where::Moved, own, file))
        }
        // What is moved within a repository has to be told to git.
        None => None,
    };
    first.into_iter().chain([beside]).collect()
}

fn with_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The top of the git repository a folder is in. It is told by `.git`, which is a folder, or
/// a file in a worktree and a submodule. Git is not run for it.
pub fn repository(folder: &Path) -> Option<PathBuf> {
    let mut all = folder.ancestors();
    all.find(|above| above.join(".git").exists())
        .map(Path::to_owned)
}

/// The folder above a project's that can be the game's.
fn folder_above(own: &Path, repository: Option<&Path>) -> Option<PathBuf> {
    let mut above = own.parent()?;
    if above.file_name() == Some(OsStr::new(PLACES)) {
        above = above.parent()?;
    }
    let can = match repository {
        Some(top) => above.starts_with(top),
        None => above.parent().is_some() && holds_only_projects(above),
    };
    can.then(|| above.to_owned())
}

/// Whether there is nothing in a folder but Rojo projects, each in its own folder, there or in
/// `places`.
fn holds_only_projects(folder: &Path) -> bool {
    let is_project = |path: &Path| matches!(project_in(path), Ok(Some(_)) | Err(_));
    let of_the_system = ["desktop.ini", "thumbs.db", ".ds_store"];
    let inside = |folder: &Path| listed(folder).unwrap_or_default();
    let mut all = inside(folder).into_iter().filter(|path| {
        let name = last_name(path).to_ascii_lowercase();
        !of_the_system.contains(&name.as_str())
    });
    all.all(|path| {
        let places = path.file_name() == Some(OsStr::new(PLACES));
        path.is_dir()
            && (is_project(&path) || places && inside(&path).iter().all(|it| is_project(it)))
    })
}

impl Way {
    /// What a game made this way is called, if nobody says.
    pub fn name(&self) -> String {
        match self.to {
            Where::Above => last_name(&self.folder),
            Where::Moved | Where::Beside => name_of(&self.project),
        }
    }

    /// What is moved, and where it goes.
    pub fn moves(&self) -> Result<Vec<(PathBuf, PathBuf)>, Problem> {
        if self.to != Where::Moved {
            return Ok(Vec::new());
        }
        let into = self.place_folder();
        let mut all = listed(&self.folder)?;
        all.sort();
        let named = |path: PathBuf| {
            let to = into.join(path.file_name().unwrap_or_default());
            (path, to)
        };
        Ok(all.into_iter().map(named).collect())
    }

    fn place_folder(&self) -> PathBuf {
        let folder = self.file.rsplit_once('/').map_or("", |(folder, _)| folder);
        let names = folder.split('/').filter(|name| !name.is_empty());
        names.fold(self.folder.clone(), |all, name| all.join(name))
    }

    /// Makes the game, and gives its file. Nothing else is written, and if that fails what was
    /// moved is put back.
    pub fn make(&self, name: &str) -> Result<PathBuf, Problem> {
        let game = self.folder.join(GAME_FILE);
        if game.exists() {
            return Err(there_already(&game));
        }
        let text = new_game(name, &self.file);
        let moved = match self.to {
            Where::Moved => Some(move_down(
                &self.folder,
                &self.place_folder(),
                &|from, to| fs::rename(from, to),
            )?),
            Where::Above | Where::Beside => None,
        };
        disk::replace(&game, text.as_bytes()).inspect_err(|_| {
            if let Some(moved) = moved {
                moved.put_back();
            }
        })?;
        Ok(game)
    }
}

fn there_already(path: &Path) -> Problem {
    Problem::new(
        path,
        None,
        "it is there already",
        "Open it, or move it away",
    )
}

fn new_game(name: &str, file: &str) -> String {
    let mut document = DocumentMut::new();
    let mut game = Table::new();
    game["name"] = value(name);
    document["game"] = Item::Table(game);
    let mut place = Table::new();
    place["file"] = value(file);
    place["start"] = value(true);
    let mut places = ArrayOfTables::new();
    places.push(place);
    document["places"] = Item::ArrayOfTables(places);
    document.to_string()
}

type Rename<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

/// What was moved, each thing from where it was to where it is.
struct Moved<'a> {
    done: Vec<(PathBuf, PathBuf)>,
    /// The folders that were made for it, the outer first.
    made: Vec<PathBuf>,
    rename: Rename<'a>,
}

impl Moved<'_> {
    fn step(&mut self, from: &Path, to: &Path) -> Result<(), Problem> {
        (self.rename)(from, to).map_err(|why| {
            Problem::new(
                from,
                None,
                format!("it cannot be moved: {why}"),
                "Close the programs that have it open and try again. Everything is where it was",
            )
        })?;
        self.done.push((from.to_owned(), to.to_owned()));
        Ok(())
    }

    fn make(&mut self, folder: &Path) -> Result<(), Problem> {
        fs::create_dir(folder).map_err(|why| {
            let what = format!("the folder cannot be made: {why}");
            Problem::new(folder, None, what, "Check that the disk can be written to")
        })?;
        self.made.push(folder.to_owned());
        Ok(())
    }

    fn put_back(self) {
        for (from, to) in self.done.iter().rev() {
            // It was there a moment ago, so it can be there again.
            let _ = (self.rename)(to, from);
        }
        for folder in self.made.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
    }
}

/// Moves all that is in a folder into one further down in it, whole or not at all.
fn move_down<'a>(from: &Path, to: &Path, rename: Rename<'a>) -> Result<Moved<'a>, Problem> {
    let all = listed(from)?;
    let mut moved = Moved {
        done: Vec::new(),
        made: Vec::new(),
        rename,
    };
    // First aside, since one of them may be called `places` too.
    let aside = from.join(MOVING);
    let mut go = || {
        moved.make(&aside)?;
        for path in &all {
            moved.step(path, &aside.join(path.file_name().unwrap_or_default()))?;
        }
        moved.make(to.parent().unwrap_or(from))?;
        moved.step(&aside, to)
    };
    match go() {
        Ok(()) => Ok(moved),
        Err(why) => {
            moved.put_back();
            Err(why)
        }
    }
}

/// Adds a Rojo project to a game's places. The ids that teleports go by are made for those
/// that have none, as one place by itself needs none.
pub fn add(game: &Path, project: &Path) -> Result<(), Problem> {
    let mut document = document(game)?;
    let folder = game.parent().unwrap_or(Path::new(""));
    let file = absolute(project);
    let from = file.strip_prefix(folder).unwrap_or(&file);
    let places = document
        .entry("places")
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
    let places = places.as_array_of_tables_mut().ok_or_else(|| {
        let fix = "Write each place as a [[places]] of its own";
        Problem::new(game, None, "its `places` cannot be added to", fix)
    })?;
    let id = |place: &Table| place.get("id").and_then(Item::as_integer);
    let mut next = places.iter().filter_map(id).max().unwrap_or(0) + 1;
    let first = places.is_empty();
    for place in places.iter_mut().filter(|place| place.get("id").is_none()) {
        place["id"] = value(next);
        next += 1;
    }
    let mut place = Table::new();
    if !first {
        place["id"] = value(next);
    }
    place["file"] = value(with_slashes(from));
    if first {
        place["start"] = value(true);
    }
    places.push(place);
    disk::replace(game, document.to_string().as_bytes())
}

/// What was made of a place file.
#[derive(Debug)]
pub struct Imported {
    /// The game's file.
    pub game: PathBuf,
    /// What to tell the person: see [`Folder::notes`].
    pub notes: Vec<String>,
}

/// Makes a game of a place file in an empty folder, or one that is not there yet, with a copy
/// of the game's `assets`. If it fails the folder is as it was.
pub fn import(
    place: &Path,
    assets: Option<&Path>,
    to: &Path,
    classes: &ClassDb,
) -> Result<Imported, Problem> {
    make_game(
        &place_bytes(place)?,
        place,
        &name_of(place),
        assets,
        to,
        classes,
    )
}

/// Makes a game with a place to begin with, ground and somewhere to start, as [`import`] does
/// of a file.
pub fn begin(to: &Path, classes: &ClassDb) -> Result<Imported, Problem> {
    let first = include_bytes!("first_place.rbxlx");
    make_game(first, to, &last_name(&absolute(to)), None, to, classes)
}

fn make_game(
    place: &[u8],
    from: &Path,
    name: &str,
    assets: Option<&Path>,
    to: &Path,
    classes: &ClassDb,
) -> Result<Imported, Problem> {
    let to = absolute(to);
    if to.exists() && (!to.is_dir() || disk::has_any(&to)?) {
        return Err(Problem::new(
            &to,
            None,
            "there is something in it already",
            "Choose an empty folder, or a name that is not there yet",
        ));
    }
    let was_there = to.exists();
    let game = to.join(GAME_FILE);
    let write = || {
        let notes = write_place(place, from, name, &to, classes)?;
        if let Some(assets) = assets.filter(|assets| assets.is_dir()) {
            copy(assets, &to.join("assets"))?;
        }
        disk::replace(&game, new_game(name, DEFAULT_PROJECTS[0]).as_bytes())?;
        Ok(notes)
    };
    match write() {
        Ok(notes) => Ok(Imported { game, notes }),
        Err(why) => {
            // There was nothing in it before.
            let _ = fs::remove_dir_all(&to);
            if was_there {
                let _ = fs::create_dir(&to);
            }
            Err(why)
        }
    }
}

fn write_place(
    place: &[u8],
    from: &Path,
    name: &str,
    to: &Path,
    classes: &ClassDb,
) -> Result<Vec<String>, Problem> {
    let dom =
        placewright_place::read_dom(place).map_err(|why| crate::open::not_a_place(from, &why))?;
    let options = Options {
        name: name.to_owned(),
        ..Options::default()
    };
    let folder = Folder::of_place(dom, classes, &options);
    folder.write(to, false)?;
    Ok(folder.notes)
}

fn copy(from: &Path, to: &Path) -> Result<(), Problem> {
    let failed = |path: &Path, why: io::Error| {
        let what = format!("it cannot be copied: {why}");
        Problem::new(path, None, what, "Check that the disk has room for it")
    };
    fs::create_dir_all(to).map_err(|why| failed(to, why))?;
    for path in listed(from)? {
        let to = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy(&path, &to)?;
        } else {
            fs::copy(&path, &to).map_err(|why| failed(&path, why))?;
        }
    }
    Ok(())
}

/// Writes a place file that a game lists as a folder in the game's `places/`, and has the game
/// list that in its place. The file stays. Gives the place's project file, and the notes.
pub fn bring_in(
    game: &Path,
    place: &Path,
    classes: &ClassDb,
) -> Result<(PathBuf, Vec<String>), Problem> {
    let mut document = document(game)?;
    let folder = game.parent().unwrap_or(Path::new(""));
    let name = name_of(place);
    let free = |n: usize| match n {
        1 => name.clone(),
        n => format!("{name}-{n}"),
    };
    let mut names = (1..).map(free);
    let own = names.find(|name| !folder.join(PLACES).join(name).exists());
    let own = own.unwrap_or_else(|| name.clone());
    let places = document
        .get_mut("places")
        .and_then(Item::as_array_of_tables_mut);
    let entry = places
        .into_iter()
        .flat_map(ArrayOfTables::iter_mut)
        .find(|entry| {
            let file = entry.get("file").and_then(Item::as_str);
            file.is_some_and(|file| is_same(&folder.join(file), place))
        });
    let entry = entry.ok_or_else(|| {
        let what = format!("it does not list {}", place.display());
        Problem::new(
            game,
            None,
            what,
            "Open the place by the project that lists it",
        )
    })?;
    entry["file"] = value(format!("{PLACES}/{own}/{}", DEFAULT_PROJECTS[0]));
    let to = folder.join(PLACES).join(&own);
    let undo = |_: &Problem| drop(fs::remove_dir_all(&to));
    let notes = write_place(&place_bytes(place)?, place, &name, &to, classes).inspect_err(undo)?;
    disk::replace(game, document.to_string().as_bytes()).inspect_err(undo)?;
    Ok((to.join(DEFAULT_PROJECTS[0]), notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_that_fails_part_of_the_way_is_taken_back() {
        let folder = std::env::temp_dir().join(format!("placewright-move-{}", std::process::id()));
        fs::create_dir_all(folder.join("places/inner")).unwrap();
        for name in ["a.txt", "b.txt", "places/inner/c.txt"] {
            fs::write(folder.join(name), name).unwrap();
        }
        let names = || {
            let mut all = Vec::new();
            disk::files_in(&folder, &mut all).unwrap();
            all.sort();
            all
        };
        let before = names();
        // Each of the four moves in turn is the one that cannot be done.
        for fails in 0..4 {
            let count = std::cell::Cell::new(0);
            let rename = |from: &Path, to: &Path| {
                count.set(count.get() + 1);
                match count.get() == fails + 1 {
                    true => Err(io::Error::other("it is held")),
                    false => fs::rename(from, to),
                }
            };
            assert!(move_down(&folder, &folder.join("places/game"), &rename).is_err());
            assert_eq!(names(), before, "{fails}");
            assert!(!folder.join(MOVING).exists());
        }
        let rename = |from: &Path, to: &Path| fs::rename(from, to);
        assert!(move_down(&folder, &folder.join("places/game"), &rename).is_ok());
        assert!(folder.join("places/game/places/inner/c.txt").is_file());
        fs::remove_dir_all(&folder).unwrap();
    }
}
