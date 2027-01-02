//! Which places are made by roblox-ts, whose own compiler writes their Luau.

use std::path::{Path, PathBuf};

use crate::{project_file, Alone};

const PACKAGE: &str = "roblox-ts";

/// The folder of the roblox-ts project that a place is made by: the nearest with a
/// `tsconfig.json` and a `package.json` that wants roblox-ts, from the place's folder up to
/// its game's.
pub fn typescript_of(alone: &Alone) -> Option<PathBuf> {
    let file = project_file(&alone.place);
    let file = std::path::absolute(file).ok()?;
    let inside = file.ancestors().skip(1);
    let inside = inside.take_while(|folder| folder.starts_with(&alone.folder));
    let mut folders = inside.chain([alone.folder.as_path()]);
    folders.find(|folder| wants_it(folder)).map(Path::to_owned)
}

fn wants_it(folder: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(folder.join("package.json")) else {
        return false;
    };
    let package: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let mut lists = ["devDependencies", "dependencies", "peerDependencies"].into_iter();
    let wants = lists.any(|list| package[list].get(PACKAGE).is_some());
    wants && folder.join("tsconfig.json").is_file()
}
