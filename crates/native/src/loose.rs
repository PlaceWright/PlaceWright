//! A place played with no pack: the files of its assets folder, which are named for the
//! asset ids the place asks for, taken as the packager would take them. Whoever plays the
//! place opens it and finds the folder, with `placewright-project`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::value::asset::{asset_id, references_to};
use placewright_core::DataModel;
use placewright_pack::{ids, FileType, Kind, Loader, Location, MemoryFetch, PackBuilder, Side};
use placewright_payments::Sales;
use placewright_place::{make_unions, pack_animation, supply, ModelFile, StandsFor, Unions};
use placewright_roles::PlaceId;

use crate::details::Details;
use crate::{files, sounds};

/// Where what a place played with no pack needs is, beside what is in it.
#[derive(Clone, Debug)]
pub struct Around {
    /// What the place is called.
    pub name: String,
    /// The assets folder. It may not be there.
    pub assets: PathBuf,
    /// The project file of the game, which says what is sold, if there is one.
    pub game: Option<PathBuf>,
}

/// Adds every file of an assets folder that the engine can use, under the ways a place
/// writes its reference, made into what a pack holds as the packager makes it. A model
/// file goes in as a model, as an animation if it holds one, and as the image or the
/// animation it names in place of being one. A file the engine cannot use is left out, and
/// so is one of a kind `wanted` does not name.
pub fn add(
    builder: &mut PackBuilder,
    folder: &Path,
    wanted: impl Fn(Kind) -> bool,
) -> Result<(), String> {
    let mut classes = None;
    // The assets that others stand for, and those that are in the pack as they are.
    let mut stand_ins = HashMap::new();
    let mut held = HashSet::new();
    let files = files::numbered(folder);
    for (id, path) in files.iter().cloned() {
        let bytes = files::read(&path)?;
        let ours = ids::asset(id);
        if FileType::of(&bytes) == FileType::Model {
            let classes = classes.get_or_insert_with(|| Rc::new(placewright_classdata::class_db()));
            let Ok(mut file) = ModelFile::open(&bytes, classes) else {
                continue;
            };
            if wanted(Kind::Animation) && file.has_animation() {
                if let Ok(animation) = pack_animation(&bytes) {
                    builder.add(&ours, Kind::Animation, animation);
                    held.insert(id);
                }
            }
            if !held.contains(&id) {
                let named = file.stands_for(true).or_else(|| file.stands_for(false));
                let of = named.and_then(|named| match named {
                    StandsFor::Image(of) | StandsFor::Animation(of) => asset_id(&of),
                });
                stand_ins.extend(of.map(|of| (id, of)));
            }
            if wanted(Kind::Model) && !file.is_animation() {
                let unions = file.make_unions(&|reference| asset(&files, reference));
                add_unions(builder, &unions);
                if let Ok(model) = file.write() {
                    builder.add(&ids::model(id), Kind::Model, model);
                }
            }
            continue;
        }
        if let Ok((kind, made)) = supply(&bytes) {
            if wanted(kind) {
                builder.add(&ours, kind, made.into_owned());
                held.insert(id);
            }
        }
    }
    for id in &held {
        for reference in references_to(*id) {
            builder.alias(&reference, &ids::asset(*id));
        }
    }
    for (&id, &first) in &stand_ins {
        let mut of = first;
        // One may name another that names a third, and two may name each other.
        for _ in 0..stand_ins.len() {
            of = stand_ins.get(&of).copied().unwrap_or(of);
        }
        if held.contains(&of) {
            let ours = ids::asset(of);
            builder.alias(&ids::asset(id), &ours);
            for reference in references_to(id) {
                builder.alias(&reference, &ours);
            }
        }
    }
    for scheme in ids::NAMED_FOLDERS {
        for (name, path) in files::under(&folder.join(scheme)) {
            let Some(reference) = ids::reference_of(&format!("{scheme}/{name}")) else {
                continue;
            };
            let bytes = files::read(&path)?;
            match supply(&bytes) {
                Ok((kind, made)) if kind != Kind::Model && wanted(kind) => {
                    let ours = ids::named(&reference);
                    builder.add(&ours, kind, made.into_owned());
                    builder.alias(&reference, &ours);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Makes the unions of a place into meshes, with the files of the assets folder.
pub fn mesh_unions(model: &mut DataModel, assets: &Path) -> Unions {
    // The folder is listed once, however many parts of however many unions are looked for.
    let files = std::cell::OnceCell::new();
    make_unions(model, &|reference| {
        asset(files.get_or_init(|| files::numbered(assets)), reference)
    })
}

/// The bytes of an asset, of the files of an assets folder in order, by the reference a
/// place has to it.
fn asset(files: &[(u64, PathBuf)], reference: &str) -> Option<Vec<u8>> {
    let id = asset_id(reference)?;
    let (known, path) = files.get(files.partition_point(|(known, _)| *known < id))?;
    (*known == id).then(|| files::read(path).ok()).flatten()
}

/// Adds the meshes a place's unions were made into.
pub fn add_unions(builder: &mut PackBuilder, unions: &Unions) {
    for (id, mesh) in &unions.meshes {
        builder.add(id, Kind::Mesh, mesh.clone());
    }
}

/// Adds what a place played with no pack shows beside the engine's own: the meshes of its
/// unions, and the files of its assets folder.
pub fn add_place(
    builder: &mut PackBuilder,
    around: &Around,
    unions: &Unions,
) -> Result<(), String> {
    add_place_of(builder, around, &by_itself(around), unions)
}

/// The same for a place of a game that has `places`, each named and with its id.
pub fn add_place_of(
    builder: &mut PackBuilder,
    around: &Around,
    places: &[(String, u64)],
    unions: &Unions,
) -> Result<(), String> {
    add_unions(builder, unions);
    add(builder, &around.assets, |_| true)?;
    details(around, places).add(builder, &around.assets)
}

/// The places there are where one is played by itself.
fn by_itself(around: &Around) -> Vec<(String, u64)> {
    vec![(around.name.clone(), PlaceId::default().0)]
}

/// What the game's project file says is sold, if there is one: names and prices are nowhere
/// in a place, and a script that sells asks for them.
fn sales(game: Option<&Path>) -> Sales {
    let text = game.and_then(|file| std::fs::read_to_string(file).ok());
    let text = text.unwrap_or_default();
    let document: Option<toml_edit::DocumentMut> = text.parse().ok();
    let table = document
        .as_ref()
        .and_then(|document| document.get("purchases"));
    let table = table.and_then(|purchases| purchases.as_table_like());
    table.map(Sales::read).unwrap_or_default()
}

/// What is said of a place played with no pack, but for what its assets folder says.
fn details(around: &Around, places: &[(String, u64)]) -> Details {
    Details {
        places: places.to_vec(),
        sales: sales(around.game.as_deref()),
        ..Details::default()
    }
}

/// What a host that draws nothing reads of a place's assets folder while it runs:
/// the meshes parts collide as, those of its unions among them, the animations, the models,
/// and how long the sounds are.
#[derive(Clone)]
pub struct Beside {
    files: MemoryFetch,
    build: String,
}

/// Reads a place's assets folder and the meshes of its unions, for a host that draws nothing.
pub fn beside(around: &Around, unions: &Unions, build: &str) -> Result<Beside, String> {
    beside_of(around, &by_itself(around), unions, build)
}

/// The same for a place of a game that has `places`, each named and with its id.
pub fn beside_of(
    around: &Around,
    places: &[(String, u64)],
    unions: &Unions,
    build: &str,
) -> Result<Beside, String> {
    let mut builder = PackBuilder::new();
    builder.store_plain();
    add_unions(&mut builder, unions);
    add(&mut builder, &around.assets, |kind| {
        matches!(
            kind,
            Kind::Mesh | Kind::Animation | Kind::Model | Kind::Sound | Kind::Video
        )
    })?;
    details(around, places).add(&mut builder, &around.assets)?;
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

    /// One white pixel.
    const BMP: &[u8] = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\
        \x01\0\x18\0\0\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xff\xff\xff\0";

    fn decal(of: u64) -> String {
        format!(
            "<roblox version=\"4\"><Item class=\"Decal\" referent=\"A\"><Properties>\
             <Content name=\"Texture\"><url>rbxassetid://{of}</url></Content>\
             </Properties></Item></roblox>"
        )
    }

    #[test]
    fn a_place_played_alone_takes_what_is_in_its_assets_folder() {
        let around = Around {
            name: "Place".to_owned(),
            assets: std::env::temp_dir()
                .join(format!("pw-loose-{}", std::process::id()))
                .join("assets"),
            game: None,
        };
        let folder = around.assets.clone();
        std::fs::create_dir_all(&folder).unwrap();
        let png = image::encode_png(1, 1, &[1, 2, 3, 255]).unwrap();
        std::fs::write(folder.join("42.png"), &png).unwrap();
        std::fs::write(folder.join("43.rbxm"), b"<roblox!").unwrap();
        std::fs::write(folder.join("45.rbxmx"), RAISE).unwrap();
        std::fs::write(folder.join("44.mesh"), b"version 1.00\n0\n").unwrap();
        std::fs::write(folder.join("notes.png"), &png).unwrap();
        std::fs::write(folder.join("46.bmp"), BMP).unwrap();
        // A decal names another's image, and one that names itself is of no use.
        std::fs::write(folder.join("47.rbxmx"), decal(42)).unwrap();
        std::fs::write(folder.join("48.rbxmx"), decal(48)).unwrap();
        std::fs::create_dir_all(folder.join("rbxasset/textures")).unwrap();
        std::fs::write(folder.join("rbxasset/textures/Star.png"), &png).unwrap();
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
        assert!(every.resolve("rbxassetid://46").is_some());
        assert_eq!(
            every.resolve("rbxassetid://47"),
            every.resolve("rbxassetid://42")
        );
        assert!(every.resolve(&ids::model(47)).is_some());
        assert!(every.resolve("rbxassetid://48").is_none());
        assert!(every.resolve("rbxasset://textures/Star.png").is_some());
        assert!(meshes.resolve("rbxassetid://44").is_some());
        assert!(meshes.resolve("rbxassetid://42").is_none());
        // No folder is no assets, and no fault.
        add(&mut PackBuilder::new(), &folder, |_| true).unwrap();
        assert!(beside(&around, &Unions::default(), "test").is_ok());
    }
}
