//! Opening a place, whatever kind of file holds it. Every program of ours that takes a
//! place opens it here, so that a project folder works wherever a place file does.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_place::{load_with_report, may_hold_unions, Format, Skipped, Unions};
use toml_edit::{DocumentMut, Item, Table};

use crate::reader::{without_prefix, DEFAULT_PROJECTS};
use crate::rules::{by_ending, Kind};
use crate::source::Source;
use crate::{over, read, Problem, Project, Stated};

/// The file that says what a whole game is.
pub(crate) const GAME_FILE: &str = "placewright.toml";

/// Where a game's assets are when its file does not say, from that file's folder.
const ASSETS: &str = "assets";

/// What a place was in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A binary place file (`.rbxl`).
    Binary,
    /// An XML place file (`.rbxlx`).
    Xml,
    /// A project folder.
    Project,
}

/// A `placeId` in a Rojo project, and where it is. It is for syncing with Rojo: nothing
/// here goes by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatedId {
    pub id: u64,
    pub file: PathBuf,
    pub line: usize,
}

/// A place, opened.
pub struct Opened {
    pub model: DataModel,
    pub form: Form,
    /// What was left out of a place file. Of what is in a project, `warnings` says it.
    pub skipped: Vec<Skipped>,
    /// Where each instance came from. Empty for a place file by itself.
    pub sources: HashMap<InstanceId, Source>,
    pub warnings: Vec<Problem>,
    /// Every file and folder that was read, as absolute paths.
    pub files: BTreeSet<PathBuf>,
    pub stated_id: Option<StatedId>,
    /// What [`Files`](crate::Files) saves a project by. None for a place file by itself.
    pub stated: Option<Stated>,
    /// What its unions were made into already, for [a copy](crate::Copying) of a place.
    pub unions: Unions,
    /// The number each instance had where a copy was made, by
    /// [`InstanceId::number`](placewright_core::InstanceId::number). Empty for what is none.
    pub numbers: HashMap<InstanceId, u64>,
}

/// Opens a place: a `.rbxl` or `.rbxlx` file, a `.project.json` file, or a folder with a
/// default one.
pub fn open(path: &Path, classes: &Rc<ClassDb>) -> Result<Opened, Problem> {
    open_over(path, None, classes)
}

/// Opens a place as [`open`] does. With a place file as `world`, `path` is a project, and is
/// laid over what that holds.
pub fn open_over(
    path: &Path,
    world: Option<&Path>,
    classes: &Rc<ClassDb>,
) -> Result<Opened, Problem> {
    if is_project(path) {
        return open_project(path, world, classes);
    }
    if world.is_some() {
        return Err(Problem::new(
            path,
            None,
            "a place file holds its own world, and is given one from another file",
            "Take out `world`, or name a Rojo project's .project.json as the `file`",
        ));
    }
    let bytes = place_bytes(path)?;
    let (model, report) =
        load_with_report(&bytes, classes).map_err(|why| not_a_place(path, &why))?;
    Ok(Opened {
        model,
        form: match report.format {
            Format::Binary => Form::Binary,
            Format::Xml => Form::Xml,
        },
        skipped: report.skipped,
        sources: HashMap::new(),
        warnings: Vec::new(),
        files: [absolute(path)].into(),
        stated_id: None,
        stated: None,
        unions: Unions::default(),
        numbers: HashMap::new(),
    })
}

/// Reads a project, over the place file it takes its world from if it takes it from one.
fn read_over(path: &Path, world: Option<&Path>, classes: &ClassDb) -> Result<Project, Problem> {
    let project = read(path)?;
    match world {
        None => Ok(project),
        Some(world) if is_project(world) => Err(Problem::new(
            world,
            None,
            "a world is taken from a place file, and this is a project",
            "Give a .rbxl or .rbxlx file, or put what it holds in the place's own project \
             by a `$path`",
        )),
        Some(world) => {
            project.wants_place()?;
            let bytes = place_bytes(world)?;
            // One file has one path, by whatever way it was come to.
            let world = whole(world);
            over::lay(project, &world, &bytes, classes)
        }
    }
}

fn open_project(
    path: &Path,
    world: Option<&Path>,
    classes: &Rc<ClassDb>,
) -> Result<Opened, Problem> {
    let mut project = read_over(path, world, classes)?;
    let stated_id = project.place_id.take().map(|(id, line)| StatedId {
        id,
        file: absolute(&project_file(path)),
        line,
    });
    let loaded = project.into_place(classes)?;
    Ok(Opened {
        model: loaded.model,
        form: Form::Project,
        skipped: loaded.skipped,
        sources: loaded.sources,
        warnings: loaded.warnings,
        files: loaded.files,
        stated_id,
        stated: Some(loaded.stated),
        unions: Unions::default(),
        numbers: HashMap::new(),
    })
}

pub(crate) fn place_bytes(path: &Path) -> Result<Vec<u8>, Problem> {
    std::fs::read(path).map_err(|why| {
        let what = format!("the place file cannot be read: {why}");
        Problem::new(path, None, what, "Check its path")
    })
}

pub(crate) fn not_a_place(path: &Path, why: &placewright_place::Error) -> Problem {
    Problem::new(
        path,
        None,
        format!("it is not a place this can read: {why}"),
        "Give a place saved from Studio, .rbxl or .rbxlx, or a Rojo project's .project.json",
    )
}

pub(crate) fn not_a_world(path: &Path, why: &placewright_place::Error) -> Problem {
    Problem::new(
        path,
        None,
        format!("the world cannot be taken from it: {why}"),
        "Give a place saved from Studio, .rbxl or .rbxlx",
    )
}

pub(crate) fn is_project_file(path: &Path) -> bool {
    project_name(path).is_some()
}

/// Whether a path is of a project folder and not of a place file: any folder, or a
/// `.project.json`.
pub fn is_project(path: &Path) -> bool {
    path.is_dir() || project_name(path).is_some()
}

/// What a project file's name says it is called.
fn project_name(path: &Path) -> Option<&str> {
    match by_ending(path.file_name()?.to_str()?) {
        Some((Kind::Project, name)) => Some(name),
        _ => None,
    }
}

/// The file a path is of: for a folder with a default project, that project's file.
pub fn project_file(path: &Path) -> PathBuf {
    let mut files = DEFAULT_PROJECTS.iter().map(|name| path.join(name));
    let inside = files.find(|file| file.is_file());
    inside.unwrap_or_else(|| path.to_owned())
}

/// What a place is called by its path: its file's name without the ending, or for a
/// default project, which are all called alike, its folder's name.
pub fn name_of(path: &Path) -> String {
    let file = absolute(&project_file(path));
    let is_default = |file: &Path| {
        let name = file.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| DEFAULT_PROJECTS.contains(&name))
    };
    let folder = file.parent().and_then(Path::file_name);
    if let Some(folder) = folder.filter(|_| is_default(&file)) {
        return folder.to_string_lossy().into_owned();
    }
    let name = project_name(&file).map(str::to_owned);
    name.unwrap_or_else(|| {
        let stem = file.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    })
}

pub(crate) fn whole(path: &Path) -> PathBuf {
    let whole = std::fs::canonicalize(path).map(without_prefix);
    whole.unwrap_or_else(|_| absolute(path))
}

pub(crate) fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
}

/// A place played by itself, with what the game it is of has for it.
///
/// The game is that of the `placewright.toml` beside the place, or in a folder that the
/// place's is in, which lists the place. A place that none lists has the assets folder
/// beside it, and the `placewright.toml` beside it still says what it sells.
#[derive(Clone, Debug)]
pub struct Alone {
    /// The place, as it was given.
    pub place: PathBuf,
    /// What it is called: see [`name_of`].
    pub name: String,
    /// The folder the game's own files are in.
    pub folder: PathBuf,
    /// The place file the game takes the place's world from, if it takes it from one.
    pub world: Option<PathBuf>,
    /// The assets folder, which may not be there.
    pub assets: PathBuf,
    /// The game's `placewright.toml`, if there is one.
    pub game: Option<PathBuf>,
    /// The file with [a copy](crate::Copying) of the place, where that is to be opened and
    /// not the place itself.
    pub copy: Option<PathBuf>,
    /// A `placewright.toml` that could not be read, which is as good as none.
    broken: Option<Problem>,
}

/// Finds what there is for a place that is played by itself.
pub fn alone(place: &Path) -> Alone {
    let file = absolute(&project_file(place));
    let folder = file.parent().unwrap_or(Path::new("")).to_owned();
    let mut found = Alone {
        place: place.to_owned(),
        name: name_of(place),
        assets: folder.join(ASSETS),
        world: None,
        game: None,
        copy: None,
        broken: None,
        folder: folder.clone(),
    };
    for above in folder.ancestors() {
        let game = above.join(GAME_FILE);
        let Ok(text) = std::fs::read_to_string(&game) else {
            continue;
        };
        if above == folder {
            found.game = Some(game.clone());
        }
        let document: DocumentMut = match text.parse() {
            Ok(document) => document,
            Err(why) => {
                found
                    .broken
                    .get_or_insert_with(|| broken(&game, &text, &why));
                continue;
            }
        };
        if let Some(entry) = entry_of(&document, above, &file) {
            let world = entry.get("world").and_then(Item::as_str);
            found.world = world.map(|world| above.join(world));
            let assets = document
                .get("assets")
                .and_then(|assets| assets.get("folder"));
            let assets = assets.and_then(Item::as_str).unwrap_or(ASSETS);
            found.assets = above.join(assets);
            found.game = Some(game);
            found.folder = above.to_owned();
            found.broken = None;
            break;
        }
    }
    found
}

/// Which line of a text a stretch of it begins on.
pub(crate) fn line_of(text: &str, span: Option<std::ops::Range<usize>>) -> Option<usize> {
    let before = text.as_bytes().iter().take(span?.start);
    Some(before.filter(|byte| **byte == b'\n').count() + 1)
}

pub(crate) fn broken(game: &Path, text: &str, why: &toml_edit::TomlError) -> Problem {
    let line = line_of(text, why.span());
    let what = format!(
        "it is not TOML, so nothing it says is used: {}",
        why.message()
    );
    Problem::new(game, line, what, "Correct it there")
}

/// Whether two paths are of one place.
pub fn is_same(one: &Path, other: &Path) -> bool {
    let whole = |path: &Path| {
        let file = project_file(path);
        file.canonicalize().unwrap_or(file)
    };
    whole(one) == whole(other)
}

/// What a game's file, in `folder`, says of this place, if it has it among its own.
pub(crate) fn entry_of<'d>(
    document: &'d DocumentMut,
    folder: &Path,
    place: &Path,
) -> Option<&'d Table> {
    let places = document.get("places").and_then(Item::as_array_of_tables);
    places.into_iter().flatten().find(|entry| {
        let file = entry.get("file").and_then(Item::as_str);
        file.is_some_and(|file| is_same(&folder.join(file), place))
    })
}

impl Alone {
    /// Opens the place, over its world where the game takes that from a place file.
    pub fn open(&self, classes: &Rc<ClassDb>) -> Result<Opened, Problem> {
        let mut opened = match &self.copy {
            Some(copy) => crate::copy::open(copy, &self.place, classes)?,
            None => open_over(&self.place, self.world.as_deref(), classes)?,
        };
        opened.warnings.extend(self.broken.clone());
        Ok(opened)
    }

    /// Reads a place that is a project, over its world, without making the tree of it: for
    /// [`Project::write_place`].
    pub fn read(&self, classes: &ClassDb) -> Result<Project, Problem> {
        let mut project = read_over(&self.place, self.world.as_deref(), classes)?;
        project.warnings.extend(self.broken.clone());
        Ok(project)
    }

    /// Whether the place may hold a union, where that can be told without opening it.
    pub fn may_hold_unions(&self) -> Result<bool, Problem> {
        let is_any = self.copy.is_some() || is_project(&self.place);
        Ok(is_any || may_hold_unions(&place_bytes(&self.place)?))
    }
}
