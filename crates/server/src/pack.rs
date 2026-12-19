//! The server pack the packager writes, as `place` and `run` read it: its build,
//! which the server says and compares from startup on, and its start place.

use std::path::Path;
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel};
use placewright_pack::{piece_path, Index, Loader, Location, MemoryFetch, Side, INDEX_PATH};
use placewright_replication::Mirror;
use placewright_roles::BUILD_ID;

/// The id the packager makes stand for the start place's baked place, as
/// `placewright_assets::content::START_PLACE` names it.
pub const START_PLACE: &str = "placewright://places/start";

/// Whether `path` is a pack laid out as a folder rather than a place file.
pub fn is_pack(path: &Path) -> bool {
    path.join(INDEX_PATH).is_file()
}

/// A server pack's build id, from its index alone. Fails for a pack this server
/// cannot read.
pub fn build_of(folder: &Path) -> Result<String, String> {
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

/// The game's name the server pack in `folder` was made for, if it names one.
pub fn game_of(folder: &Path) -> Option<String> {
    read_index(folder).ok()?.game
}

fn read_index(folder: &Path) -> Result<Index, String> {
    let path = folder.join(INDEX_PATH);
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
    Index::parse(&bytes).map_err(|error| format!("`{}`: {error}", path.display()))
}

/// The start place of the server pack in `folder`, read into a tree. Checked as a
/// game reads any pack: its build, its side, and the piece's hash.
pub fn start_place(folder: &Path, classes: &Rc<ClassDb>) -> Result<DataModel, String> {
    let index = read_index(folder)?;
    let (_, asset) = index
        .resolve(START_PLACE)
        .ok_or_else(|| format!("`{}` holds no start place", folder.display()))?;
    let piece = piece_path(&asset.piece);
    let read = |path: &str| {
        let file = folder.join(path);
        std::fs::read(&file).map_err(|error| format!("cannot read `{}`: {error}", file.display()))
    };
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder(
        "pack",
        vec![
            (INDEX_PATH.to_owned(), read(INDEX_PATH)?),
            (piece.clone(), read(&piece)?),
        ],
    );
    let mut loader = Loader::new(Box::new(fetch), Location::Folder("pack".to_owned()))
        .expect_build(BUILD_ID)
        .expect_side(Side::Server);
    loader.request(START_PLACE);
    let loaded = loader
        .poll(0.0)
        .pop()
        .ok_or_else(|| format!("`{}`: the start place did not load", folder.display()))?;
    let bytes = loaded
        .result
        .map_err(|error| format!("cannot read the start place: {error}"))?;
    read_place(&bytes, classes)
}

/// Reads a baked place into a new tree, as `placewright_assets::content::read_place`
/// does: that crate draws images, which no server links.
fn read_place(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<DataModel, String> {
    let mut model = DataModel::new(Rc::clone(classes));
    let mut mirror = Mirror::new();
    mirror.set_other_coder(placewright_classdata::wire::decode_other);
    placewright_replication::snapshot::apply(bytes, &mut model, &mut mirror)
        .map_err(|error| format!("cannot read the place: {error}"))?;
    model.take_pending();
    Ok(model)
}
