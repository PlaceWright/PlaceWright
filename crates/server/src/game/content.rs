//! What a game server reads of its game's content while it runs: the animations of the
//! game's own, from its server pack or from the assets folder beside a place file.

use std::path::Path;

use placewright_core::value::asset::references_to;
use placewright_native::files;
use placewright_pack::{
    ids, Fetch, FetchError, Kind, Loader, Location, MemoryFetch, PackBuilder, Reply, Side, Span,
};
use placewright_roles::BUILD_ID;
use placewright_simulation::animations::AnimationFeed;

/// Reads the files of a pack laid out as a folder, each as it is asked for. A server
/// reads few and small ones, so it waits for each.
struct FolderFetch;

impl Fetch for FolderFetch {
    /// Answers with the whole file, which the loader cuts a span out of.
    fn fetch(&mut self, location: &str, _: Option<Span>, reply: Reply) {
        reply.send(std::fs::read(location).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => FetchError::NotFound,
            _ => FetchError::Failed(error.to_string()),
        }));
    }
}

/// A loader over the server pack in `folder`. Checked as a game reads any pack: its
/// build, its side, and each piece's hash.
pub fn pack_loader(folder: &Path) -> Loader {
    let location = Location::Folder(folder.display().to_string());
    Loader::new(Box::new(FolderFetch), location)
        .expect_build(BUILD_ID)
        .expect_side(Side::Server)
}

/// The animations in the `assets` folder beside a place file: each model file there
/// that is named for an asset's id and holds one.
pub fn animations_beside(place: &Path) -> Result<AnimationFeed, String> {
    let mut pack = PackBuilder::new();
    pack.store_plain();
    let mut any = false;
    for (id, path) in files::numbered(&place.with_file_name("assets")) {
        let bytes = files::read(&path)?;
        let Ok(animation) = placewright_place::pack_animation(&bytes) else {
            continue;
        };
        let ours = ids::asset(id);
        pack.add(&ours, Kind::Animation, animation);
        for reference in references_to(id) {
            pack.alias(&reference, &ours);
        }
        any = true;
    }
    if !any {
        return Ok(AnimationFeed::default());
    }
    let pack = pack
        .build(BUILD_ID, Side::Server.into())
        .map_err(|error| error.to_string())?;
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("beside", pack.folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("beside".to_owned()));
    Ok(AnimationFeed::new(loader))
}
