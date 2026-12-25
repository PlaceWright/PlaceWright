//! The server pack the packager writes, as `place` and `run` read it: its build,
//! which the server says and compares from startup on, and the game's places.

use std::path::Path;
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel};
use placewright_native::files;
use placewright_pack::ids;
use placewright_pack::{Fetch, FetchError, Index, Loader, Location, Reply, Side, Span, INDEX_PATH};
use placewright_replication::snapshot;
use placewright_roles::{GameId, PlaceId, BUILD_ID};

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

/// Which game and which of its places a command is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub game: GameId,
    /// The place players who join the game start in.
    pub start: PlaceId,
    /// Each place, and the most players a server of it takes where that is known.
    pub all: Vec<(PlaceId, Option<usize>)>,
    /// Whether the game has the engine's list of players.
    pub player_list: bool,
}

/// The places of what is at `path`: those a server pack's index names, or for a place
/// file, or for nothing, the one with the ids given, 0 without. The ids are a pack's to
/// say: others given beside it are an error.
pub fn places(
    path: Option<&Path>,
    game: Option<GameId>,
    place: Option<PlaceId>,
) -> Result<Places, String> {
    let index = match path.filter(|path| is_pack(path)) {
        Some(folder) => Some(read_index(folder)?),
        None => None,
    };
    let Some((index, start)) = index
        .as_ref()
        .and_then(|index| Some((index, index.start_place()?)))
    else {
        let start = place.unwrap_or_default();
        return Ok(Places {
            game: game.unwrap_or_default(),
            start,
            all: vec![(start, None)],
            player_list: true,
        });
    };
    if let Some(other) = game.filter(|game| game.0 != index.game_id) {
        return Err(format!(
            "the pack is of the game with the id {}, not {other}: leave the game's id out",
            index.game_id
        ));
    }
    let all: Vec<_> = index
        .places
        .iter()
        .map(|place| (PlaceId(place.id), Some(place.max_players as usize)))
        .collect();
    if let Some(other) = place.filter(|id| all.iter().all(|(known, _)| known != id)) {
        return Err(format!("the pack has no place with the id {other}"));
    }
    Ok(Places {
        game: GameId(index.game_id),
        start: place.unwrap_or(PlaceId(start.id)),
        all,
        player_list: index.options.player_list,
    })
}

/// A place of the server pack in `folder`, read into a tree.
pub fn place(folder: &Path, place: PlaceId, classes: &Rc<ClassDb>) -> Result<DataModel, String> {
    let index = read_index(folder)?;
    let id = match index.places.is_empty() {
        true => ids::START_PLACE.to_owned(),
        false => ids::place(place.0),
    };
    if index.resolve(&id).is_none() {
        return Err(format!("`{}` holds no place {place}", folder.display()));
    }
    let mut loader = loader(folder);
    loader.request(&id);
    // The index comes with the first poll and the place with the next.
    let loaded = (0..3)
        .find_map(|_| loader.poll(0.0).pop())
        .ok_or_else(|| format!("`{}`: place {place} did not load", folder.display()))?;
    let bytes = loaded
        .result
        .map_err(|error| format!("cannot read place {place}: {error}"))?;
    let decode_other = Some(placewright_classdata::wire::decode_other as _);
    snapshot::read_place(&bytes, classes, decode_other)
}
