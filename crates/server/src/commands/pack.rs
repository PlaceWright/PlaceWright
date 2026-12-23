//! The server pack the packager writes, as `place` and `run` read it: its build,
//! which the server says and compares from startup on, and its start place.

use std::path::Path;
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel};
use placewright_native::files;
use placewright_pack::ids::START_PLACE;
use placewright_pack::{Fetch, FetchError, Index, Loader, Location, Reply, Side, Span, INDEX_PATH};
use placewright_replication::snapshot;
use placewright_roles::BUILD_ID;

/// Whether `path` is a pack laid out as a folder rather than a place file.
fn is_pack(path: &Path) -> bool {
    path.join(INDEX_PATH).is_file()
}

/// A server pack's build id, from its index alone. Fails for a pack this server
/// cannot read.
fn build_of(folder: &Path) -> Result<String, String> {
    let index = read_index(folder)?;
    if placewright_pack::build_fits(&index.build, BUILD_ID) {
        Ok(index.build)
    } else {
        Err(placewright_roles::build::wrong_build(
            BUILD_ID,
            &index.build,
        ))
    }
}

/// Makes a pack's build this process's, which it says and compares from now on.
/// Returns whether `path` is a pack; a place file, which has no build, changes nothing.
pub fn take_build(path: &Path) -> Result<bool, String> {
    let pack = is_pack(path);
    if pack {
        placewright_roles::build::set_game(&build_of(path)?)?;
    }
    Ok(pack)
}

/// The game's name the server pack in `folder` was made for, if it names one.
pub fn game_of(folder: &Path) -> Option<String> {
    read_index(folder).ok()?.game
}

fn read_index(folder: &Path) -> Result<Index, String> {
    let path = folder.join(INDEX_PATH);
    let bytes = files::read(&path)?;
    Index::parse(&bytes).map_err(|error| format!("`{}`: {error}", path.display()))
}

/// Files of a pack laid out as a folder, read as they are asked for.
struct FolderFetch;

impl Fetch for FolderFetch {
    fn fetch(&mut self, location: &str, _: Option<Span>, reply: Reply) {
        // The loader cuts a span out of the whole.
        reply.send(files::read(location).map_err(FetchError::Failed));
    }
}

/// A loader over the server pack in `folder`. Checked as a game reads any pack: its
/// build, its side, and each piece's hash.
pub fn loader(folder: &Path) -> Loader {
    let location = Location::Folder(folder.display().to_string());
    Loader::new(Box::new(FolderFetch), location)
        .expect_build(BUILD_ID)
        .expect_side(Side::Server)
}

/// The start place of the server pack in `folder`, read into a tree.
pub fn start_place(folder: &Path, classes: &Rc<ClassDb>) -> Result<DataModel, String> {
    let index = read_index(folder)?;
    if index.resolve(START_PLACE).is_none() {
        return Err(format!("`{}` holds no start place", folder.display()));
    }
    let mut loader = loader(folder);
    loader.request(START_PLACE);
    // The index comes with the first poll and the place with the next.
    let loaded = (0..3)
        .find_map(|_| loader.poll(0.0).pop())
        .ok_or_else(|| format!("`{}`: the start place did not load", folder.display()))?;
    let bytes = loaded
        .result
        .map_err(|error| format!("cannot read the start place: {error}"))?;
    let decode_other = Some(placewright_classdata::wire::decode_other as _);
    snapshot::read_place(&bytes, classes, decode_other)
}
