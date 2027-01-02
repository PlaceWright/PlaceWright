//! The folder of a project's own assets: the file each asset has there, named for its id or
//! by its own path, and putting one in it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use placewright_core::value::asset::{wrong_path, LARGEST_ID};
use placewright_pack::{ids, FileType};

use crate::details;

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

/// The files of an assets folder that are named by their paths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paths {
    /// Each by its path in the folder, `/` between its parts.
    pub files: BTreeMap<String, PathBuf>,
    /// Those no reference can name, with why.
    pub wrong: Vec<(String, &'static str)>,
}

/// Whether a file there stands for a reference of its own, or says what the game is told of
/// an asset or of somebody: it is in one of the folders the engine keeps for those.
pub fn is_kept_for_others(path: &str) -> bool {
    let first = path.split_once('/').map_or("", |(first, _)| first);
    (ids::NAMED_FOLDERS.iter().chain(&details::FOLDERS))
        .any(|kept| first.eq_ignore_ascii_case(kept))
}

/// Lists the files of a folder that have paths: those in it and in the folders there, but
/// for hidden files, those [set aside](is_set_aside) and those [kept for
/// others](is_kept_for_others). A link to elsewhere is passed over, so that nothing out of
/// the folder is ever named. A file named for an id is among them too.
pub fn by_path(folder: &Path) -> Paths {
    fn list(folder: &Path, before: &str, paths: &mut Paths) {
        for item in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = item.path();
            let name = format!("{before}{}", item.file_name().to_string_lossy());
            let Ok(kind) = item.file_type() else {
                continue;
            };
            let hidden = item.file_name().to_string_lossy().starts_with('.');
            if hidden || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                let inner = format!("{name}/");
                if !is_kept_for_others(&inner) {
                    list(&path, &inner, paths);
                }
            } else if !is_set_aside(&path) {
                match wrong_path(&name) {
                    None => drop(paths.files.insert(name, path)),
                    Some(why) => paths.wrong.push((name, why)),
                }
            }
        }
    }
    let mut paths = Paths::default();
    list(folder, "", &mut paths);
    paths.wrong.sort();
    paths
}

impl Paths {
    /// The path of a file here that only its case keeps from being `path`.
    pub fn in_other_case(&self, path: &str) -> Option<&str> {
        let lower = path.to_lowercase();
        let mut names = self.files.keys().map(String::as_str);
        names.find(|name| *name != path && name.to_lowercase() == lower)
    }

    /// The files that differ by their case alone, which not every system can keep.
    pub fn alike(&self) -> Vec<Vec<&str>> {
        let mut of: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for name in self.files.keys() {
            of.entry(name.to_lowercase()).or_default().push(name);
        }
        of.into_values().filter(|names| names.len() > 1).collect()
    }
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

    #[test]
    fn every_file_has_its_path_but_those_kept_for_others() {
        let folder = std::env::temp_dir().join(format!("pw-by-path-{}", std::process::id()));
        for name in [
            "a.png",
            "12.png",
            "images/Door one.png",
            "images/users/b.png",
            ".hidden",
            "images/.part",
            "images/c.png.replaced",
            "rbxasset/textures/a.png",
            "Details/5.toml",
            "users/5.json",
            "images/ d.png",
        ] {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        let paths = by_path(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        let names: Vec<_> = paths.files.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "12.png",
                "a.png",
                "images/Door one.png",
                "images/users/b.png"
            ]
        );
        assert_eq!(paths.wrong.len(), 1);
        assert_eq!(paths.wrong[0].0, "images/ d.png");
        assert_eq!(paths.in_other_case("A.PNG"), Some("a.png"));
        assert_eq!(paths.in_other_case("a.png"), None);
        assert_eq!(by_path(&folder), Paths::default());
        let mut both = Paths::default();
        for name in ["a.png", "A.png", "b.png"] {
            both.files.insert(name.to_owned(), PathBuf::new());
        }
        assert_eq!(both.alike(), [["A.png", "a.png"]]);
    }
}
