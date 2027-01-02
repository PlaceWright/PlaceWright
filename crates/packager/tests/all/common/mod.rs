//! What the packager's tests share: folders of their own, a build and a pack's reader.

pub mod tree;

use std::path::{Path, PathBuf};

use placewright_pack::image::Effort;
use placewright_pack::{Loader, Location, MemoryFetch, Pack, Side};
use placewright_packager::assets::{self, Asset, Key, Seen};
use placewright_packager::{inspect, project, Built, Project};

/// The runtime's build id the tests' packs are stamped with.
pub const BUILD: &str = "test-build";

/// An empty folder of its own for a test, in its file's `group` under the build folder.
pub fn folder(group: &str, name: &str) -> PathBuf {
    placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), group, name)
}

/// A project of one place, `place`'s text, with id 1, in this folder. `game` is
/// more of the project file's `[game]`, and `more` is what follows its places.
pub fn project_in(folder: &Path, place: &str, game: &str, more: &str) -> Project {
    std::fs::write(folder.join("Test.rbxlx"), place).unwrap();
    let file = folder.join(project::FILE_NAME);
    let text = format!(
        "[game]\nname = \"Test\"\n{game}\n[[places]]\nid = 1\nfile = \"Test.rbxlx\"\n{more}"
    );
    std::fs::write(&file, text).unwrap();
    project::read(&file).unwrap()
}

/// Puts a file in a project's assets folder, in a folder there if its name says so.
pub fn supply(project: &Project, name: &str, bytes: &[u8]) -> PathBuf {
    let path = project.assets_folder().join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The assets a project's first place names.
pub fn look(project: &Project) -> Vec<Asset> {
    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    let looked = assets::of_project(project, &[report], &mut Seen::default());
    looked.unwrap().0
}

/// The one of these that an id names.
pub fn find(list: &[Asset], id: u64) -> &Asset {
    list.iter().find(|a| a.key == Key::Id(id)).unwrap()
}

/// Builds a project, compressing quickly and leaving the engine's fonts and terrain images out,
/// checking that every step is said.
pub fn bake(project: &Project) -> Built {
    bake_with(project, Effort::Bare)
}

/// [`bake`], with all that a game's packs have.
pub fn bake_whole(project: &Project) -> Built {
    bake_with(project, Effort::Quick)
}

fn bake_with(project: &Project, effort: Effort) -> Built {
    let mut steps = Vec::new();
    let built = placewright_packager::build_with(project, BUILD, effort, &mut |progress| {
        steps.push((progress.step, progress.steps));
    })
    .unwrap();
    let total = steps[0].1;
    assert_eq!(steps.len(), total, "every step is said");
    assert!(steps
        .iter()
        .enumerate()
        .all(|(i, (step, _))| *step == i + 1));
    built
}

/// Reads one asset out of a pack through the loader, as a game reads it.
pub fn load(pack: &Pack, side: Side, id: &str) -> Vec<u8> {
    read(pack, side, [id]).remove(0)
}

/// Reads every asset of a pack, in the order of its index.
pub fn load_all(pack: &Pack, side: Side) -> Vec<Vec<u8>> {
    read(pack, side, pack.index.assets.keys().map(String::as_str))
}

fn read<'a>(pack: &Pack, side: Side, ids: impl IntoIterator<Item = &'a str>) -> Vec<Vec<u8>> {
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    let mut loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()))
        .expect_build(BUILD)
        .expect_side(side);
    let ids: Vec<&str> = ids.into_iter().collect();
    for id in &ids {
        loader.request(id);
    }
    let mut loaded = std::collections::HashMap::new();
    while loader.pending() > 0 {
        for item in loader.poll(0.0) {
            loaded.insert(item.id, item.result.unwrap());
        }
    }
    ids.iter().map(|id| loaded.remove(*id).unwrap()).collect()
}
