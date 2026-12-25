//! A place played with no pack: the place file, and the assets folder beside it, whose
//! files are named for the asset ids the place asks for, taken as the packager would take
//! them.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::value::asset::{asset_id, references_to};
use placewright_core::{ClassDb, DataModel};
use placewright_pack::{ids, FileType, Kind, Loader, Location, MemoryFetch, PackBuilder, Side};
use placewright_place::{load_with_report, make_unions, may_hold_unions, Report, Unions};

use crate::{files, sounds};

/// The assets folder beside a place file.
pub fn folder(place: impl AsRef<Path>) -> PathBuf {
    place.as_ref().with_file_name("assets")
}

/// Adds every file of an assets folder that the engine can use, under the ways a
/// place writes its id: a file named for an asset id that is a PNG or JPEG image, a
/// mesh, a WAV sound or a model file with an animation in it. Any other is left out, as
/// the packager would leave it, and so is one of a kind `wanted` does not name.
pub fn add(
    builder: &mut PackBuilder,
    folder: &Path,
    wanted: impl Fn(Kind) -> bool,
) -> Result<(), String> {
    for (id, path) in files::numbered(folder) {
        let mut bytes = files::read(&path)?;
        let Ok(kind) = FileType::of(&bytes).packed_as() else {
            continue;
        };
        if !wanted(kind) {
            continue;
        }
        if kind == Kind::Animation {
            bytes = match placewright_place::pack_animation(&bytes) {
                Ok(animation) => animation,
                Err(_) => continue,
            };
        }
        let ours = ids::asset(id);
        builder.add(&ours, kind, bytes);
        for reference in references_to(id) {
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
    let all = files::numbered(folder);
    let (_, path) = all.into_iter().find(|(known, _)| *known == id)?;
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

/// What a host that draws nothing reads of the assets beside a place file while it runs:
/// the meshes parts collide as, those of its unions among them, the animations, and how long
/// the sounds are.
pub struct Beside {
    files: MemoryFetch,
    build: String,
}

/// Reads the assets beside a place file and the meshes of its unions, for a host that draws nothing.
pub fn beside(place: impl AsRef<Path>, unions: &Unions, build: &str) -> Result<Beside, String> {
    let mut builder = PackBuilder::new();
    builder.store_plain();
    add_unions(&mut builder, unions);
    add(&mut builder, &folder(place), |kind| {
        matches!(kind, Kind::Mesh | Kind::Animation | Kind::Sound)
    })?;
    sounds::list(&mut builder);
    let pack = builder
        .build(build, Side::Server.into())
        .map_err(|error| error.to_string())?;
    let mut files = MemoryFetch::new();
    files.insert_folder("beside", pack.folder());
    Ok(Beside {
        files,
        build: build.to_owned(),
    })
}

impl Beside {
    /// A loader over them.
    pub fn loader(&self) -> Loader {
        let location = Location::Folder("beside".to_owned());
        Loader::new(Box::new(self.files.clone()), location)
            .expect_build(&self.build)
            .expect_side(Side::Server)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_pack::{image, Sides};

    const RAISE: &str = r#"<roblox version="4"><Item class="KeyframeSequence" referent="A">
        <Item class="Keyframe" referent="B"><Item class="Pose" referent="C">
        <Properties><string name="Name">Head</string></Properties>
        </Item></Item></Item></roblox>"#;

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
        std::fs::write(folder.join("45.rbxmx"), RAISE).unwrap();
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
        assert!(every.resolve("rbxassetid://45").is_some());
        assert!(meshes.resolve("rbxassetid://44").is_some());
        assert!(meshes.resolve("rbxassetid://42").is_none());
        // No folder is no assets, and no fault.
        add(&mut PackBuilder::new(), &folder, |_| true).unwrap();
        assert!(beside(&place, &Unions::default(), "test").is_ok());
    }
}
