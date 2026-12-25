//! What the packager's tests share: folders of their own, a build and a pack's reader.

#![allow(dead_code)]

pub mod tree;

use std::path::PathBuf;

use placewright_pack::image::Effort;
use placewright_pack::{Loader, Location, MemoryFetch, Pack, Side};
use placewright_packager::{Built, Project};

/// The runtime's build id the tests' packs are stamped with.
pub const BUILD: &str = "test-build";

/// An empty folder of its own for a test, in its file's `group` under the build folder.
pub fn folder(group: &str, name: &str) -> PathBuf {
    placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), group, name)
}

/// Builds a project, compressing quickly, checking that every step is said.
pub fn bake(project: &Project) -> Built {
    let mut steps = Vec::new();
    let built = placewright_packager::build_with(project, BUILD, Effort::Quick, &mut |progress| {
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
