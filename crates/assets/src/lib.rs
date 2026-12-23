//! The native side of packs.
//!
//! - [`content`] is the engine's own assets as a pack's content.
//! - [`FileFetch`] and [`HttpFetch`] are the native hosts' [`Fetch`]: files on a
//!   thread of their own, and plain HTTP, a thread a fetch.
//! - [`open`] picks the fetch and location a pack's address names, and [`built_in`]
//!   makes the engine's own pack in memory.
//! - [`write_folder`] and [`write_bundle`] put a pack on disk.
//! - [`serve::StaticServer`] serves a folder on this machine, for development and
//!   tests.
//!
//! This crate touches only the pack files and folders it is given.

pub mod content;
mod file;
mod http;
pub mod serve;

use std::path::Path;

use placewright_pack::{Fetch, Loader, Location, MemoryFetch, Pack, Side, Sides};

pub use file::FileFetch;
pub use http::{get, HttpFetch, CONNECT_TIMEOUT, READ_TIMEOUT};

/// What a pack laid out as one file is named with.
pub const BUNDLE_EXTENSION: &str = "pwpack";

/// The fetch and the location for a pack's address: an `http://` URL of a folder or
/// of a `.pwpack` file, a folder on disk, or a `.pwpack` file on disk.
pub fn open(address: &str) -> Result<(Box<dyn Fetch>, Location), String> {
    let bundle = address
        .rsplit(['/', '\\'])
        .next()
        .is_some_and(|name| name.ends_with(&format!(".{BUNDLE_EXTENSION}")));
    if address.starts_with("http://") {
        let location = if bundle {
            Location::Bundle(address.to_owned())
        } else {
            Location::Folder(address.trim_end_matches('/').to_owned())
        };
        return Ok((Box::new(HttpFetch::new()), location));
    }
    if address.contains("://") {
        return Err(format!(
            "`{address}`: a pack is read from a folder, a .{BUNDLE_EXTENSION} file or an http:// URL"
        ));
    }
    let path = Path::new(address);
    if path.is_dir() {
        Ok((
            Box::new(FileFetch::new()),
            Location::Folder(address.to_owned()),
        ))
    } else if path.is_file() {
        Ok((
            Box::new(FileFetch::new()),
            Location::Bundle(address.to_owned()),
        ))
    } else {
        Err(format!("there is no pack at `{address}`"))
    }
}

/// The engine's own pack for one side, made in memory, and a loader over it: what a
/// player that is given no pack reads. Its images are compressed quickly and the rest
/// not at all, since it is made as the player starts.
pub fn built_in(build: &str, side: Side) -> Result<Loader, String> {
    Ok(built_in_over(
        build,
        side,
        built_in_files(build, side, |_| Ok(()))?,
    ))
}

/// The files of the engine's own pack for one side, made in memory: what
/// [`built_in`] reads. Making them takes a while, as its images are compressed, so a
/// player makes them once, away from its window, and reads them with
/// [`built_in_over`]. `add` puts in what else the pack is to hold: the loose files of
/// a place played with no pack of its own.
pub fn built_in_files(
    build: &str,
    side: Side,
    add: impl FnOnce(&mut placewright_pack::PackBuilder) -> Result<(), String>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let sides = match side {
        Side::Client => Sides::CLIENT,
        Side::Server => Sides::SERVER,
    };
    let mut builder = content::engine_with(placewright_pack::image::Effort::Quick)?;
    builder.store_plain();
    add(&mut builder)?;
    let pack = builder
        .build(build, sides)
        .map_err(|error| error.to_string())?;
    Ok(pack.folder())
}

/// A loader over files [`built_in_files`] made.
pub fn built_in_over(build: &str, side: Side, files: Vec<(String, Vec<u8>)>) -> Loader {
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("built-in", files);
    Loader::new(Box::new(fetch), Location::Folder("built-in".to_owned()))
        .expect_build(build)
        .expect_side(side)
}

/// Writes a pack as a folder, adding to what the folder holds: pieces already there
/// are kept, since a piece's name says what it holds.
pub fn write_folder(pack: &Pack, folder: &Path) -> Result<(), String> {
    for (path, bytes) in pack.folder() {
        let file = folder.join(&path);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot make `{}`: {error}", parent.display()))?;
        }
        if path.starts_with("pieces/") && file.is_file() {
            continue;
        }
        std::fs::write(&file, bytes)
            .map_err(|error| format!("cannot write `{}`: {error}", file.display()))?;
    }
    Ok(())
}

/// Writes a pack as one file.
pub fn write_bundle(pack: &Pack, file: &Path) -> Result<(), String> {
    if let Some(parent) = file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot make `{}`: {error}", parent.display()))?;
    }
    std::fs::write(file, pack.bundle())
        .map_err(|error| format!("cannot write `{}`: {error}", file.display()))
}
