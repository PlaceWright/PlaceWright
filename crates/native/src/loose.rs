//! A place played with no pack: the files of its assets folder, which are named for the
//! asset ids the place asks for or by their own paths, taken as the packager would take them. Whoever plays the
//! place opens it and finds the folder, with `placewright-project`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::value::asset::{
    asset_id, canonical, project_path, reference_to_path, references_to,
};
use placewright_core::DataModel;
use placewright_pack::{ids, FileType, Kind, Loader, Location, MemoryFetch, PackBuilder, Side};
use placewright_payments::Sales;
use placewright_place::{make_unions, pack_animation, supply, ModelFile, StandsFor, Unions};
use placewright_roles::PlaceId;

use crate::asset_lock::{self, Lock};
use crate::details::Details;
use crate::{asset_folder, files, sounds};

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

/// A file of an assets folder, and every way the game may name it.
struct Named {
    path: PathBuf,
    /// Its content id in the pack.
    ours: String,
    /// The ids it stands for: the one it is named for, or those it was uploaded under.
    ids: Vec<u64>,
    /// Its own path in the folder, as a reference.
    by_path: Option<String>,
}

impl Named {
    fn references(&self) -> impl Iterator<Item = String> + '_ {
        let by_id = self.ids.iter().flat_map(|id| references_to(*id));
        by_id.chain(self.by_path.clone())
    }
}

/// The files of an assets folder that are named for ids or by their paths.
fn named(around: &Around) -> Result<Vec<Named>, String> {
    let folder = &around.assets;
    let mut paths = asset_folder::by_path(folder).files;
    let mut all = Vec::new();
    for (id, path) in files::numbered(folder) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let by_path = paths.remove(&*name).map(|_| reference_to_path(&name));
        all.push(Named {
            ours: ids::asset(id),
            ids: vec![id],
            by_path,
            path,
        });
    }
    let taken: HashSet<u64> = all.iter().flat_map(|file| file.ids.clone()).collect();
    let lock = match &around.game {
        Some(game) => Lock::read(&asset_lock::beside(game))?,
        None => Lock::default(),
    };
    all.extend(paths.into_iter().map(|(name, path)| {
        let reference = reference_to_path(&name);
        let uploaded = lock
            .ids()
            .filter(|(id, file)| *file == name && !taken.contains(id));
        Named {
            ours: ids::named(&reference),
            ids: uploaded.map(|(id, _)| id).collect(),
            by_path: Some(reference),
            path,
        }
    }));
    Ok(all)
}

/// Adds every file of the assets folder that the engine can use, under the ways a place
/// writes its reference, made into what a pack holds as the packager makes it. A model
/// file goes in as a model, as an animation if it holds one, and as the image or the
/// animation it names in place of being one. A file the engine cannot use is left out, and
/// so is one of a kind `wanted` does not name.
pub fn add(
    builder: &mut PackBuilder,
    around: &Around,
    wanted: impl Fn(Kind) -> bool,
) -> Result<(), String> {
    let folder = &around.assets;
    let mut classes = None;
    let all = named(around)?;
    // Every way of naming a file, to the file's place in the list.
    let mut known: HashMap<String, usize> = HashMap::new();
    for (at, file) in all.iter().enumerate() {
        known.extend(
            file.references()
                .map(|reference| (canonical(&reference), at)),
        );
    }
    // The files that others stand for, and those that are in the pack as they are.
    let mut stand_ins = HashMap::new();
    let mut held = HashSet::new();
    for (at, file) in all.iter().enumerate() {
        let bytes = files::read(&file.path)?;
        if FileType::of(&bytes) == FileType::Model {
            let classes = classes.get_or_insert_with(|| Rc::new(placewright_classdata::class_db()));
            let Ok(mut model) = ModelFile::open(&bytes, classes) else {
                continue;
            };
            if wanted(Kind::Animation) && model.has_animation() {
                if let Ok(animation) = pack_animation(&bytes) {
                    builder.add(&file.ours, Kind::Animation, animation);
                    held.insert(at);
                }
            }
            if !held.contains(&at) {
                let named = model.stands_for(true).or_else(|| model.stands_for(false));
                let of = named.and_then(|named| match named {
                    StandsFor::Image(of) | StandsFor::Animation(of) => {
                        known.get(&canonical(&of)).copied()
                    }
                });
                stand_ins.extend(of.map(|of| (at, of)));
            }
            // A model is loaded by its id alone.
            if wanted(Kind::Model) && !model.is_animation() && !file.ids.is_empty() {
                let unions = model.make_unions(&|reference| asset(&all, &known, reference));
                add_unions(builder, &unions);
                if let Ok(made) = model.write() {
                    for id in &file.ids {
                        builder.add(&ids::model(*id), Kind::Model, made.clone());
                    }
                }
            }
            continue;
        }
        if let Ok((kind, made)) = supply(&bytes) {
            if wanted(kind) {
                builder.add(&file.ours, kind, made.into_owned());
                held.insert(at);
            }
        }
    }
    let mut alias = |file: &Named, ours: &str| {
        for reference in file.references() {
            builder.alias(&reference, ours);
        }
        // A thumbnail of it is looked for under the id of its own.
        for id in &file.ids {
            if ids::asset(*id) != ours {
                builder.alias(&ids::asset(*id), ours);
            }
        }
    };
    for (at, file) in all.iter().enumerate() {
        let mut of = at;
        // One may name another that names a third, and two may name each other.
        for _ in 0..=stand_ins.len() {
            of = stand_ins.get(&of).copied().unwrap_or(of);
        }
        if held.contains(&of) {
            alias(file, &all[of].ours);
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

/// The bytes of an asset of the listed files, by the reference a place has to it.
fn asset(all: &[Named], known: &HashMap<String, usize>, reference: &str) -> Option<Vec<u8>> {
    files::read(&all[*known.get(&canonical(reference))?].path).ok()
}

/// Makes the unions of a place into meshes, with the files of the assets folder.
pub fn mesh_unions(model: &mut DataModel, assets: &Path) -> Unions {
    // The folder is listed once, however many parts of however many unions are looked for.
    let listed = std::cell::OnceCell::new();
    make_unions(model, &|reference| {
        let (numbered, paths): &(BTreeMap<u64, PathBuf>, _) = listed.get_or_init(|| {
            let numbered = files::numbered(assets).into_iter().collect();
            (numbered, asset_folder::by_path(assets).files)
        });
        let path = match project_path(reference) {
            Some(path) => paths.get(path)?,
            None => numbered.get(&asset_id(reference)?)?,
        };
        files::read(path).ok()
    })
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
    add(builder, around, |_| true)?;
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
    add(&mut builder, around, |kind| {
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
            add(&mut builder, &around, wanted).unwrap();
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
        add(&mut PackBuilder::new(), &around, |_| true).unwrap();
        assert!(beside(&around, &Unions::default(), "test").is_ok());
    }

    #[test]
    fn a_file_is_found_by_its_path_and_by_the_ids_it_was_uploaded_under() {
        let root = std::env::temp_dir().join(format!("pw-loose-paths-{}", std::process::id()));
        let around = Around {
            name: "Place".to_owned(),
            assets: root.join("assets"),
            game: Some(root.join("placewright.toml")),
        };
        let folder = around.assets.join("images");
        std::fs::create_dir_all(&folder).unwrap();
        let png = image::encode_png(1, 1, &[1, 2, 3, 255]).unwrap();
        std::fs::write(folder.join("Door one.png"), &png).unwrap();
        std::fs::write(around.assets.join("42.png"), &png).unwrap();
        let shows = "<roblox version=\"4\"><Item class=\"Decal\" referent=\"A\"><Properties>\
             <Content name=\"Texture\"><url>asset://images/Door one.png</url></Content>\
             </Properties></Item></roblox>";
        std::fs::write(around.assets.join("decal.rbxmx"), shows).unwrap();
        let uploaded = |file: &str, id, was| asset_lock::Uploaded {
            sent: asset_lock::Sent {
                file: file.to_owned(),
                to: asset_lock::To::User(1),
                from: None,
                kind: "Image".to_owned(),
                sha256: "0".repeat(64),
            },
            id,
            model: None,
            was,
            reviewing: false,
        };
        let lock = Lock {
            uploaded: vec![
                uploaded("images/Door one.png", 900, vec![800, 42]),
                uploaded("decal.rbxmx", 700, vec![]),
            ],
            attempts: vec![],
        };
        lock.write(&asset_lock::beside(around.game.as_ref().unwrap()))
            .unwrap();
        let mut builder = PackBuilder::new();
        add(&mut builder, &around, |_| true).unwrap();
        let index = builder.build("test", Sides::BOTH).unwrap().index;
        std::fs::write(root.join(asset_lock::FILE_NAME), "<<<<<<<").unwrap();
        let damaged = add(&mut PackBuilder::new(), &around, |_| true);
        std::fs::remove_dir_all(&root).unwrap();
        let door = index.resolve("asset://images/Door one.png");
        assert!(door.is_some());
        for named in [
            "rbxassetid://900",
            "rbxassetid://800",
            "asset://decal.rbxmx",
            "rbxassetid://700",
            "rbxthumb://type=Asset&id=900&w=150&h=150",
        ] {
            assert_eq!(index.resolve(named), door, "{named}");
        }
        // A file named for an id goes before one uploaded under it.
        let own = index.resolve("rbxassetid://42");
        assert!(own.is_some() && own != door);
        assert_eq!(index.resolve("asset://42.png"), own);
        assert!(index.resolve("asset://images/door one.png").is_none());
        assert!(index.resolve(&ids::model(700)).is_some());
        assert!(damaged.unwrap_err().contains("conflict"));
    }
}
