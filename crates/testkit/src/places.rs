//! The saved places of `fixtures/places`, and finding things in a tree.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId};

/// The Baseplate, by its path in `fixtures/places`.
pub const BASEPLATE: &str = "01-baseplate/Baseplate.rbxlx";
/// The terrain place, which has a pond and Studio's record of it beside it.
pub const TERRAIN: &str = "04-terrain/Terrain.rbxlx";

/// The place of assets, whose files are in its folder.
pub const ASSETS: &str = "13-assets/Assets.rbxlx";
/// A script for the client of [`ASSETS`]: a picture of all a renderer is given that stands
/// still, and a line `steps …` every half second from then on.
pub const STILL: &str = include_str!("still.luau");

/// The class data of every class there is.
pub fn classes() -> Rc<ClassDb> {
    Rc::new(placewright_classdata::class_db())
}

/// Where a file or folder of `fixtures/places` is.
pub fn path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places")
        .join(path)
}

/// A copy of a folder of `fixtures/projects` at `to`, for a test that writes beside its
/// files.
pub fn copy_of_project(name: &str, to: &Path) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects");
    copy(&from.join(name), to);
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// The bytes of a file of `fixtures/places`.
pub fn bytes(file: &str) -> Vec<u8> {
    let file = path(file);
    std::fs::read(&file).unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()))
}

/// A text file of `fixtures/places`, as Studio's records are.
pub fn text(file: &str) -> String {
    String::from_utf8(bytes(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
}

/// A place of `fixtures/places`, loaded.
pub fn load(file: &str) -> DataModel {
    placewright_place::load(&bytes(file), &classes())
        .unwrap_or_else(|error| panic!("{file}: {error}"))
}

/// The environment variable that names a Baseplate to test with in place of the fixture.
pub const BASEPLATE_VARIABLE: &str = "PLACEWRIGHT_BASEPLATE";

/// The Baseplate's file: the one [`BASEPLATE_VARIABLE`] names, or the fixture. Each
/// test passes what the variable holds, since only a program's start reads one.
pub fn baseplate_file(named: Option<OsString>) -> PathBuf {
    named.map_or_else(|| path(BASEPLATE), PathBuf::from)
}

/// The constraints place with that station and no other, and the station.
pub fn constraints_station(number: usize) -> (DataModel, InstanceId) {
    let mut model = load("08-constraints/Constraints.rbxlx");
    let all = stations(&model);
    for (at, station) in all.iter().enumerate() {
        if at + 1 != number {
            model.destroy(*station).unwrap();
        }
    }
    (model, all[number - 1])
}

/// What is in a place's `Stations` folder, in order.
pub fn stations(model: &DataModel) -> Vec<InstanceId> {
    let folder = find(model, "Workspace.Stations").expect("a Stations folder");
    model.children(folder).unwrap()
}

/// The instance at a path of names joined by dots, as `Workspace.Floor`.
pub fn find(model: &DataModel, path: &str) -> Option<InstanceId> {
    find_in(model, model.root(), path)
}

/// The instance at a path of names joined by dots, from `from`.
pub fn find_in(model: &DataModel, from: InstanceId, path: &str) -> Option<InstanceId> {
    path.split('.')
        .try_fold(from, |at, name| model.find_first_child(at, name).ok()?)
}

/// The terrain place, and its `Terrain`.
pub fn terrain_place() -> (DataModel, InstanceId) {
    let model = load(TERRAIN);
    let terrain = terrain(&model);
    (model, terrain)
}

/// What Studio found under a point of the terrain place, casting a ray straight down.
pub struct TerrainRay {
    pub x: f32,
    pub z: f32,
    /// The ground's height.
    pub ground: f32,
    pub material: String,
    /// The water's height, where there is water over the ground.
    pub water: Option<f32>,
}

/// Studio's record of the terrain place.
pub fn terrain_rays() -> Vec<TerrainRay> {
    text("04-terrain/record/rays.csv")
        .lines()
        .skip(1)
        .map(|line| {
            let fields: Vec<&str> = line.split(',').collect();
            TerrainRay {
                x: fields[0].parse().unwrap(),
                z: fields[1].parse().unwrap(),
                ground: fields[2].parse().unwrap(),
                material: fields[3].to_owned(),
                water: fields.get(4).and_then(|water| water.parse().ok()),
            }
        })
        .collect()
}

/// The place's `Terrain`.
pub fn terrain(model: &DataModel) -> InstanceId {
    let workspace = model.service("Workspace").expect("a Workspace");
    model
        .find_first_child_of_class(workspace, "Terrain")
        .unwrap()
        .expect("a Terrain")
}
