//! What the packager's tests share: folders of their own, a build and a pack's reader.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use placewright_pack::{Loader, Location, MemoryFetch, Pack, Side};
use placewright_packager::{Built, Project};

/// The runtime's build id the tests' packs are stamped with.
pub const BUILD: &str = "test-build";

/// An empty folder of its own for a test, in its file's `group` under the build folder.
pub fn folder(group: &str, name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(group)
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Builds a project, checking that every step is said.
pub fn bake(project: &Project) -> Built {
    let mut steps = Vec::new();
    let built = placewright_packager::build(project, BUILD, &mut |progress| {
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
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    let mut loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()))
        .expect_build(BUILD)
        .expect_side(side);
    loader.request(id);
    loader.poll(0.0).remove(0).result.unwrap()
}
