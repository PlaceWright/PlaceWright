//! The content ids of a game's own pieces of a pack, which one crate writes and
//! another reads: its places, its icon and its assets.

/// What every content id of the engine's and of a packaged game starts with.
pub const SCHEME: &str = "placewright://";

/// The reference a pack's start place is read under, whatever its id: an alias of
/// [`place`] of the place players start in.
pub const START_PLACE: &str = "placewright://places/start";

/// The reference the start place's view is read under: an alias of its
/// [`place_view`].
pub const START_VIEW: &str = "placewright://places/start/view";

/// The game's icon, a PNG, where its project gives one. A client's pack carries it,
/// as every image; a server's does not.
pub const GAME_ICON: &str = "placewright://game/icon";

/// The list of how long each sound of the game is, which a server's pack has in place of
/// the sounds.
pub const SOUND_LENGTHS: &str = "placewright://sounds/lengths";

/// The content id of a baked place: the whole place as its game server holds it.
pub fn place(place: u64) -> String {
    format!("{SCHEME}places/{place}")
}

/// The content id of a place as a client is first told of it.
pub fn place_view(place: u64) -> String {
    format!("{SCHEME}places/{place}/view")
}

/// The content id of an asset of the game's own, by its number.
pub fn asset(id: u64) -> String {
    format!("{SCHEME}assets/{id}")
}

/// The content id of the mesh a union was made into, by the hash of the mesh.
pub fn union(hash: &crate::Hash) -> String {
    format!("{SCHEME}unions/{hash}")
}
