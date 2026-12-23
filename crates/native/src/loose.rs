//! A place played with no pack: the place file, and the assets folder beside it, whose
//! files are named for the asset ids the place asks for, taken as the packager would take
//! them.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::value::asset::asset_id;
use placewright_core::{ClassDb, DataModel};
use placewright_pack::{ids, FileType, Kind, Loader, Location, MemoryFetch, PackBuilder, Side};
use placewright_place::{load_with_report, make_unions, may_hold_unions, Report, Unions};

use crate::files;

/// The assets folder beside a place file.
pub fn folder(place: impl AsRef<Path>) -> PathBuf {
    place.as_ref().with_file_name("assets")
}

/// Adds every file of an assets folder that the engine can use, under the ways a
/// place writes its id: a file named for an asset id that is a PNG or JPEG image, a
/// mesh or a WAV sound. Any other is left out, as the packager would leave it, and so is
/// one of a kind `wanted` does not name.
pub fn add(
    builder: &mut PackBuilder,
    folder: &Path,
    wanted: impl Fn(Kind) -> bool,
) -> Result<(), String> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|item| item.path()).collect();
    paths.sort();
    for path in paths {
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<u64>().ok());
        let (Some(id), true) = (id, path.is_file()) else {
            continue;
        };
        let bytes = files::read(&path)?;
        let Ok(kind) = FileType::of(&bytes).packed_as() else {
            continue;
        };
        if !wanted(kind) {
            continue;
        }
        let ours = ids::asset(id);
        builder.add(&ours, kind, bytes);
        for reference in [
            format!("rbxassetid://{id}"),
            format!("http://www.roblox.com/asset/?id={id}"),
            format!("https://www.roblox.com/asset/?id={id}"),
        ] {
            builder.alias(&reference, &ours);
        }
    }
    Ok(())
}

/// A place file as a tree, its unions made into meshes, with what the reader left out.
pub fn open(
    place: impl AsRef<Path>,
    classes: &Rc<ClassDb>,
) -> Result<(DataModel, Report, Unions), String> {
    let place = place.as_ref();
    let (mut model, report) = load_with_report(&files::read(place)?, classes)
        .map_err(|error| format!("cannot load `{}`: {error}", place.display()))?;
    let unions = make_unions(&mut model, &|reference| asset(&folder(place), reference));
    Ok((model, report, unions))
}

/// The bytes of an asset in an assets folder, by the reference a place has to it.
fn asset(folder: &Path, reference: &str) -> Option<Vec<u8>> {
    let id = asset_id(reference)?;
    let mut read = std::fs::read_dir(folder).ok()?.flatten();
    let named = |path: &PathBuf| {
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        stem.and_then(|stem| stem.parse().ok()) == Some(id)
    };
    let path = read.find_map(|item| Some(item.path()).filter(named))?;
    files::read(path).ok()
}

/// Adds the meshes a place's unions were made into.
pub fn add_unions(builder: &mut PackBuilder, unions: &Unions) {
    for (id, mesh) in &unions.meshes {
        builder.add(id, Kind::Mesh, mesh.clone());
    }
}

/// Adds what a place file played with no pack shows beside the engine's own: the meshes
/// of its unions, and the assets folder beside it.
pub fn add_place(
    builder: &mut PackBuilder,
    place: &Path,
    classes: &Rc<ClassDb>,
) -> Result<(), String> {
    // The place is read again only for its unions, of which most places have none.
    if may_hold_unions(&files::read(place)?) {
        add_unions(builder, &open(place, classes)?.2);
    }
    add(builder, &folder(place), |_| true)
}

/// A loader over the meshes beside a place file and those of its unions, for a host whose
/// parts collide as them and which draws none.
pub fn meshes(place: impl AsRef<Path>, unions: &Unions, build: &str) -> Result<Loader, String> {
    let mut builder = PackBuilder::new();
    builder.store_plain();
    add_unions(&mut builder, unions);
    add(&mut builder, &folder(place), |kind| kind == Kind::Mesh)?;
    let pack = builder
        .build(build, Side::Server.into())
        .map_err(|error| error.to_string())?;
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("beside", pack.folder());
    Ok(
        Loader::new(Box::new(fetch), Location::Folder("beside".to_owned()))
            .expect_build(build)
            .expect_side(Side::Server),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_pack::{image, Sides};

    #[test]
    fn a_place_played_alone_takes_the_assets_folder_beside_it() {
        let place = std::env::temp_dir()
            .join(format!("pw-loose-{}", std::process::id()))
            .join("Place.rbxlx");
        let folder = folder(&place);
        std::fs::create_dir_all(&folder).unwrap();
        let png = image::encode_png(1, 1, &[1, 2, 3, 255]).unwrap();
        std::fs::write(folder.join("42.png"), &png).unwrap();
        std::fs::write(folder.join("43.rbxm"), b"<roblox!").unwrap();
        std::fs::write(folder.join("44.mesh"), b"version 1.00\n0\n").unwrap();
        std::fs::write(folder.join("notes.png"), &png).unwrap();
        let all = |wanted: fn(Kind) -> bool| {
            let mut builder = PackBuilder::new();
            add(&mut builder, &folder, wanted).unwrap();
            builder.build("test", Sides::BOTH).unwrap().index
        };
        let (every, meshes) = (all(|_| true), all(|kind| kind == Kind::Mesh));
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
        assert!(every.resolve("rbxassetid://42").is_some());
        assert!(every
            .resolve("https://www.roblox.com/asset/?id=42")
            .is_some());
        assert!(every.resolve("rbxassetid://43").is_none());
        assert!(every.resolve("rbxassetid://44").is_some());
        assert!(meshes.resolve("rbxassetid://44").is_some());
        assert!(meshes.resolve("rbxassetid://42").is_none());
        // No folder is no assets, and no fault.
        add(&mut PackBuilder::new(), &folder, |_| true).unwrap();
        assert!(super::meshes(&place, &Unions::default(), "test").is_ok());
    }
}
