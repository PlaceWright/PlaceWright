//! Where a game keeps what it saves on this machine, when no folder is given.

use std::path::{Path, PathBuf};

/// What the player is told when no folder can be found.
pub const NOWHERE: &str = "there is no folder to save in: give one with `--save`";

/// A folder of the user's own application data.
pub fn in_user_data(folder: impl AsRef<Path>) -> Result<PathBuf, String> {
    placewright_store::save_folder(folder).ok_or_else(|| NOWHERE.to_owned())
}

/// Where a player joining a coordinator keeps its guest key when no folder is
/// given: the user's own application data, in `PlaceWright`, in a folder named for
/// the coordinator's host and port.
pub fn joined_folder(coordinator: &str) -> Result<PathBuf, String> {
    let name: String = coordinator
        .split("://")
        .last()
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    in_user_data(Path::new("PlaceWright").join(name))
}

/// Where a place opened from a file saves when no folder is given: the user's own
/// application data, in `PlaceWright`, in a folder named for the place file.
pub fn place_folder(place: &str) -> Result<PathBuf, String> {
    let name = Path::new(place).file_stem().unwrap_or_default();
    in_user_data(Path::new("PlaceWright").join(name))
}
