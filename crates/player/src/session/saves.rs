//! Where a game keeps what it saves on this machine, when no folder is given.

use std::path::{Path, PathBuf};

/// The file in the save folder that keeps how the player chose to look.
const LOOK: &str = "look.txt";

/// The most bytes such a file has: more is none of ours.
const LONGEST_LOOK: u64 = 4096;

/// What the player chose to look like in an earlier play, if they did.
pub fn look(folder: &Path) -> Option<String> {
    let path = folder.join(LOOK);
    let fits = std::fs::metadata(&path).is_ok_and(|file| file.len() <= LONGEST_LOOK);
    fits.then(|| std::fs::read_to_string(path).ok()).flatten()
}

/// Keeps what the player chose to look like for the next play.
pub fn keep_look(folder: &Path, look: &str) -> Result<(), String> {
    let path = folder.join(LOOK);
    let kept = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, look));
    kept.map_err(|error| format!("cannot keep your look in {}: {error}", path.display()))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_is_kept_in_the_save_folder() {
        let group = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tmp");
        let folder = Path::new(group).join(format!("look-{}", std::process::id()));
        assert_eq!(look(&folder), None);
        keep_look(&folder, "hair=-101").unwrap();
        assert_eq!(look(&folder).as_deref(), Some("hair=-101"));
        std::fs::write(folder.join(LOOK), "x".repeat(5000)).unwrap();
        assert_eq!(look(&folder), None, "it is none of ours");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
