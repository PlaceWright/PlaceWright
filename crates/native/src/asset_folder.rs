//! The folder of a project's own assets: the file each asset has there, named for its id,
//! and putting one in it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use placewright_core::value::asset::LARGEST_ID;
use placewright_pack::FileType;

/// What is added to the name of a file another has taken the place of. Such a file is
/// no longer read.
pub const REPLACED: &str = "replaced";

/// Whether a file is one another has taken the place of.
pub fn is_set_aside(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == REPLACED)
}

/// The asset id a file is named for: its name, less one extension, is the id's digits.
pub fn id_of_file(path: &Path) -> Option<u64> {
    let stem = path.file_stem()?.to_str()?;
    if is_set_aside(path) || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = stem.parse().ok()?;
    (1..=LARGEST_ID).contains(&id).then_some(id)
}

/// The ids the folder has a file for. A folder that is not there has none.
pub fn ids(folder: &Path) -> BTreeSet<u64> {
    let items = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = items.map(|item| item.path()).filter(|path| path.is_file());
    files.filter_map(|path| id_of_file(&path)).collect()
}

/// Puts an asset's bytes in the folder, named for its id and its type, whole or not at
/// all. A file the asset had is kept, `.replaced` added to its name. `extension` names
/// the file when its contents do not tell its type.
pub fn store(
    folder: &Path,
    id: u64,
    bytes: &[u8],
    extension: Option<&str>,
) -> Result<PathBuf, String> {
    let same = |old: &Path| id_of_file(old) == Some(id);
    store_as(folder, &id.to_string(), bytes, extension, &same)
}

/// Puts bytes in a folder as `stem` and the extension of their type. Every file there
/// that is for the `same` asset is set aside.
pub fn store_as(
    folder: &Path,
    stem: &str,
    bytes: &[u8],
    extension: Option<&str>,
    same: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    let failed =
        |path: &Path, error: std::io::Error| format!("cannot write {}: {error}", path.display());
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
    let name = match FileType::of(bytes).extension().or(extension) {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem.to_owned(),
    };
    let path = folder.join(name);
    let part = folder.join(format!(".{stem}.part"));
    std::fs::write(&part, bytes).map_err(|error| failed(&part, error))?;
    let had: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|error| failed(folder, error))?
        .flatten()
        .map(|item| item.path())
        .filter(|old| same(old) && old.is_file())
        .collect();
    for old in had {
        if old == path && std::fs::read(&old).is_ok_and(|old| old == bytes) {
            continue;
        }
        let aside = free_name(&old);
        std::fs::rename(&old, &aside).map_err(|error| failed(&aside, error))?;
    }
    std::fs::rename(&part, &path).map_err(|error| failed(&path, error))?;
    Ok(path)
}

/// `<name>.replaced`, or `<name>.2.replaced` and on when that is taken.
fn free_name(old: &Path) -> PathBuf {
    let name = old.file_name().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => format!("{name}.{REPLACED}"),
            n => format!("{name}.{n}.{REPLACED}"),
        })
        .map(|name| old.with_file_name(name))
        .find(|path| !path.exists())
        .expect("a name is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_for_an_id_by_its_digits_alone() {
        for (name, id) in [
            ("123.png", Some(123)),
            ("123", Some(123)),
            ("123.PNG", Some(123)),
            ("0.png", None),
            ("logo.png", None),
            ("123a.png", None),
            ("123.png.replaced", None),
            ("123.replaced", None),
            (".123.part", None),
            ("99999999999999999999999.png", None),
        ] {
            assert_eq!(id_of_file(Path::new(name)), id, "{name}");
        }
    }
}
