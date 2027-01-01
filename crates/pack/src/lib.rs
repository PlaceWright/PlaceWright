//! The pack: what a game carries besides the engine, laid out so that each piece can
//! be fetched on its own.
//!
//! A pack is an [index](Index) and pieces. The index maps content ids, such as
//! `placewright://sky/side`, to pieces, and each piece is named by the SHA-256 of its
//! bytes. A pack is written as a folder, the index at [`INDEX_PATH`] and each piece at
//! [`piece_path`], or as one file, a [bundle](bundle), which can also be attached to
//! the end of an executable.
//!
//! The [`Loader`] reads either form through a [`Fetch`], the one function a host
//! supplies: a native one reads files or speaks HTTP on a thread, the browser's calls
//! the page's `fetch`. Asking never waits: a host requests a content id and polls.
//!
//! The crate is client-safe: no files, threads, sockets or clock. The host passes the
//! time in.

pub mod blocks;
pub mod bundle;
pub mod eac;
mod encoding;
mod fetch;
mod fetches;
mod file_type;
mod hash;
pub mod ids;
pub mod image;
mod index;
mod loader;
mod memory;
mod write;

pub use fetch::{Answer, Fetch, FetchError, Reply, Span};
pub use fetches::{FetchState, Fetches};
pub use file_type::FileType;
pub use hash::Hash;
pub use index::{
    Asset, Encoding, GameOptions, Index, IndexError, Kind, Piece, Place, RelayAt, Saves, Side,
    Sides, VERSION,
};
pub use loader::{
    LoadError, Loaded, Loader, Location, ATTEMPT_TIMEOUT, HURRY, MAX_ATTEMPTS, MAX_IN_FLIGHT,
    RETRY_DELAYS,
};
pub use memory::MemoryFetch;
pub use placewright_roles::{Logins, PlayerKeys};
pub use write::{Pack, PackBuilder, Stored, WriteError};

/// What a game's build id carries after the runtime's, as `placewright_roles::build`
/// writes it: `<runtime build>-game-<hex>`.
pub const GAME_MARK: &str = "-game-";

/// Whether a pack of the build `pack` fits a reader expecting `ours`: the same build,
/// or, for a reader expecting a runtime's build, a game's build of that runtime, as
/// the packager stamps on every pack of one game's build.
pub fn build_fits(pack: &str, ours: &str) -> bool {
    pack == ours
        || pack
            .strip_prefix(ours)
            .and_then(|rest| rest.strip_prefix(GAME_MARK))
            .is_some_and(|hex| !hex.is_empty())
}

/// Where a pack laid out as a folder keeps its index, from the folder.
pub const INDEX_PATH: &str = "index";

/// Where a pack laid out as a folder keeps a piece, from the folder.
pub fn piece_path(hash: &Hash) -> String {
    format!("pieces/{hash}")
}
