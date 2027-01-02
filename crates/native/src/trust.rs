//! Which folders a person lets programs be run from. A game's folder may bring programs of
//! its own, such as the compiler of a roblox-ts project, and one that came from somebody else
//! could do anything with them; so each folder is asked about once.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::files;

/// The file's name in [`settings_folder`]: the folders, one a line.
const FILE: &str = "trusted-folders.txt";

/// The folder of our programs in the user's own settings. `None` if the computer does not say
/// where those are.
pub fn settings_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = if cfg!(windows) {
        PathBuf::from(var("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Application Support")
    } else {
        match var("XDG_CONFIG_HOME") {
            Some(config) => PathBuf::from(config),
            None => PathBuf::from(var("HOME")?).join(".config"),
        }
    };
    Some(base.join("PlaceWright"))
}

/// The folders that are trusted, as they are on the disk now.
pub struct Trusted {
    file: PathBuf,
}

impl Trusted {
    /// Those of the person whose programs these are.
    pub fn of_user() -> Option<Trusted> {
        let file = settings_folder()?.join(FILE);
        Some(Trusted { file })
    }

    /// Whether programs in `folder` may be run: it, or a folder it is in, was trusted.
    pub fn has(&self, folder: &Path) -> bool {
        let Ok(folder) = folder.canonicalize() else {
            return false;
        };
        let known = fs::read_to_string(&self.file).unwrap_or_default();
        known
            .lines()
            .filter(|line| !line.is_empty())
            .any(|line| folder.starts_with(line))
    }

    /// Trusts `folder` from now on.
    pub fn add(&self, folder: &Path) -> Result<(), String> {
        let cannot = |why: io::Error| files::cannot_write(&self.file, &why);
        let folder = folder.canonicalize().map_err(cannot)?;
        // A path that is no text, or has a line's end in it, would be read back as another.
        let name = folder.to_str().filter(|name| !name.contains(['\n', '\r']));
        let name = name.ok_or_else(|| {
            let folder = folder.display();
            format!("`{folder}` cannot be remembered as trusted, for the letters in its name")
        })?;
        if let Some(settings) = self.file.parent() {
            files::make_folder(settings)?;
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file);
        file.and_then(|mut file| file.write_all(format!("{name}\n").as_bytes()))
            .map_err(cannot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_trusted_with_what_is_in_it_and_nothing_beside_it() {
        let home = std::env::temp_dir().join(format!("placewright-trust-{}", std::process::id()));
        let (game, beside) = (home.join("game"), home.join("game-2"));
        fs::create_dir_all(game.join("places")).unwrap();
        fs::create_dir_all(&beside).unwrap();
        let trusted = Trusted {
            file: home.join("settings").join(FILE),
        };
        assert!(!trusted.has(&game));
        trusted.add(&game).unwrap();
        assert!(trusted.has(&game));
        assert!(trusted.has(&game.join("places").join("..").join("places")));
        assert!(!trusted.has(&beside));
        assert!(!trusted.has(&home));
        assert!(!trusted.has(&home.join("gone")));
        trusted.add(&beside).unwrap();
        assert!(trusted.has(&game) && trusted.has(&beside));
        fs::remove_dir_all(home).unwrap();
    }
}
