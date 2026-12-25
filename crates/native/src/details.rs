//! What a pack says of a game's assets, bundles, places and people, where Roblox's
//! platform would be asked: one list of JSON, which both sides of a pack hold.
//!
//! It is worked out from the assets folder. An asset's name and type come from its file,
//! and `details/<id>.json` there may say more. `bundles/<id>.json` is what
//! `AssetService:GetBundleDetailsAsync` gives for a bundle. `outfits/<id>.rbxm` and
//! `users/<id>.rbxm`, or the same as `.rbxmx`, hold the `HumanoidDescription` of an outfit
//! and of a user.

use std::path::Path;
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_pack::{ids, FileType, Kind, PackBuilder};
use placewright_place::ModelFile;
use placewright_players::appearance::{description, look, DESCRIPTION};
use serde_json::{json, Map, Value as Json};

use crate::files;

/// The folders in an assets folder that say something of the game by id.
pub const FOLDERS: [&str; 4] = [DETAILS, BUNDLES, OUTFITS, USERS];

const DETAILS: &str = "details";
const BUNDLES: &str = "bundles";
/// The folder of the game's outfits, each a saved `HumanoidDescription`.
pub const OUTFITS: &str = "outfits";
/// The folder of how the game says some users look.
pub const USERS: &str = "users";

/// The list, as it is put together.
#[derive(Debug, Default)]
pub struct Details {
    /// The game's places: each name and id.
    pub places: Vec<(String, u64)>,
    /// The outfit everyone wears of whom nothing else is known.
    pub everyone: Option<u64>,
    /// What a player may choose to look like, if players choose.
    pub choice: Option<Json>,
}

/// The type of an asset, by its number and its class in the tree, as `AssetType` has it.
fn type_of(model: &DataModel, id: InstanceId) -> u32 {
    const TYPES: [(&str, u32); 14] = [
        ("Accoutrement", 8),
        ("Shirt", 11),
        ("Pants", 12),
        ("ShirtGraphic", 2),
        ("Decal", 13),
        ("KeyframeSequence", 24),
        ("CurveAnimation", 24),
        ("Animation", 24),
        ("Tool", 19),
        ("SpecialMesh", 17),
        ("ModuleScript", 10),
        ("PVInstance", 10),
        ("Folder", 10),
        ("Instance", 10),
    ];
    let read = model.read(id);
    if read.is("Accessory") {
        return description::accessory_asset_type(read.item("AccessoryType", 0));
    }
    let known = TYPES.iter().find(|(class, _)| read.is(class));
    known.map_or(10, |(_, number)| *number)
}

/// The name and the type of the asset in a file, and how long it is if it is a sound.
fn of_file(bytes: &[u8], classes: &Rc<ClassDb>) -> Option<(Option<String>, u32, Option<f64>)> {
    if FileType::of(bytes) == FileType::Model {
        let file = ModelFile::open(bytes, classes).ok()?;
        let top = *file.top().first()?;
        let name = file.model.name(top).ok().map(|name| name.to_string());
        return Some((name, type_of(&file.model, top), None));
    }
    let (kind, _) = placewright_place::supply(bytes).ok()?;
    Some(match kind {
        Kind::Image => (None, 1, None),
        Kind::Sound => (None, 3, placewright_sound::seconds(bytes).ok()),
        Kind::Mesh => (None, 4, None),
        Kind::Animation => (None, 24, None),
        Kind::Video => (None, 62, None),
        Kind::Font => (None, 73, None),
        _ => return None,
    })
}

/// The object a file of JSON holds.
fn object(path: &Path) -> Result<Map<String, Json>, String> {
    let read = serde_json::from_slice(&files::read(path)?);
    read.map_err(|error| {
        format!(
            "{}: this is not a JSON object with an asset's details: {error}",
            path.display()
        )
    })
}

/// The `HumanoidDescription` a model file holds, as a look.
fn look_in(path: &Path, classes: &Rc<ClassDb>) -> Result<Map<String, Json>, String> {
    let failed = |why: &str| format!("{}: {why}", path.display());
    let file = ModelFile::open(&files::read(path)?, classes);
    let file = file.map_err(|error| failed(&error.to_string()))?;
    let all = file.model.descendants(file.holder).unwrap_or_default();
    let mut all = all.into_iter();
    let described = all.find(|id| file.model.is_a(*id, DESCRIPTION) == Ok(true));
    let described = described.ok_or_else(|| {
        failed("it holds no HumanoidDescription. Save one from Studio, as a model file")
    })?;
    Ok(look::write(&file.model, described))
}

impl Details {
    /// The list for the assets folder.
    pub fn of(&self, folder: &Path) -> Result<Json, String> {
        let classes = Rc::new(placewright_classdata::class_db());
        let mut assets = Map::new();
        for (id, path) in files::numbered(folder) {
            let Some((name, kind, seconds)) = of_file(&files::read(&path)?, &classes) else {
                continue;
            };
            let mut one = json!({
                "Name": name.unwrap_or_else(|| id.to_string()),
                "Description": "",
                "AssetId": id,
                "AssetTypeId": kind,
                "ProductType": "User Product",
                "Creator": {
                    "Id": 0, "CreatorTargetId": 0, "CreatorType": "User", "Name": "",
                    "HasVerifiedBadge": false,
                },
                "IconImageAssetId": 0,
                "IsForSale": false,
                "IsLimited": false,
                "IsLimitedUnique": false,
                "IsNew": false,
                "IsPublicDomain": false,
                "MinimumMembershipLevel": 0,
                "ContentRatingTypeId": 0,
                "Sales": 0,
            });
            if let Some(seconds) = seconds {
                one["Duration"] = json!(seconds);
            }
            assets.insert(id.to_string(), one);
        }
        for (id, path) in files::numbered(&folder.join(DETAILS)) {
            let said = object(&path)?;
            let one = assets.entry(id.to_string());
            let one = one.or_insert_with(|| json!({ "Name": id.to_string(), "AssetId": id }));
            if let Some(one) = one.as_object_mut() {
                one.extend(said);
            }
        }
        let mut bundles = Map::new();
        for (id, path) in files::numbered(&folder.join(BUNDLES)) {
            let mut one = object(&path)?;
            one.insert("Id".to_owned(), json!(id));
            bundles.insert(id.to_string(), Json::Object(one));
        }
        let looks = |of: &str| -> Result<Map<String, Json>, String> {
            let files = files::numbered(&folder.join(of)).into_iter();
            let read = |(id, path): (u64, std::path::PathBuf)| {
                Ok((id.to_string(), look_in(&path, &classes)?.into()))
            };
            files.map(read).collect()
        };
        let outfits = looks(OUTFITS)?;
        let mut list = json!({});
        if let Some(everyone) = self.everyone {
            let outfit = outfits.get(&everyone.to_string()).ok_or_else(|| {
                format!(
                    "[avatar] everyone = {everyone} names an outfit that is not there: give \
                     its HumanoidDescription as {OUTFITS}/{everyone}.rbxm in the assets folder"
                )
            })?;
            list["Everyone"] = outfit.clone();
        }
        let places = self.places.iter();
        let places: Vec<Json> = places
            .map(|(name, id)| json!({ "Name": name, "PlaceId": id }))
            .collect();
        list["Assets"] = assets.into();
        list["Bundles"] = bundles.into();
        list["Outfits"] = outfits.into();
        list["Users"] = looks(USERS)?.into();
        list["Places"] = places.into();
        if let Some(choice) = &self.choice {
            list["Choice"] = choice.clone();
        }
        Ok(list)
    }

    /// Puts the list in a pack.
    pub fn add(&self, builder: &mut PackBuilder, folder: &Path) -> Result<(), String> {
        let list = self.of(folder)?.to_string();
        builder.add(ids::DETAILS, Kind::Details, list.into_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAT: &str = r#"<roblox version="4"><Item class="Accessory" referent="A">
        <Properties><string name="Name">Tall Hat</string>
        <token name="AccessoryType">1</token></Properties></Item></roblox>"#;

    const LOOK: &str = r#"<roblox version="4"><Item class="HumanoidDescription" referent="A">
        <Properties><int64 name="Shirt">41</int64><float name="HeightScale">1.1</float>
        <Color3 name="HeadColor"><R>1</R><G>0.5</G><B>0</B></Color3>
        <string name="HatAccessory">40</string></Properties>
        <Item class="BodyPartDescription" referent="B"><Properties>
        <token name="BodyPart">1</token><int64 name="AssetId">77</int64></Properties></Item>
        </Item></roblox>"#;

    #[test]
    fn the_list_is_of_what_the_folder_holds() {
        let folder = std::env::temp_dir().join(format!("pw-details-{}", std::process::id()));
        for inner in FOLDERS {
            std::fs::create_dir_all(folder.join(inner)).unwrap();
        }
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
        write("40.rbxmx", HAT);
        write("details/40.json", r#"{"Description": "It is tall."}"#);
        write("details/9.json", r#"{"Name": "Elsewhere"}"#);
        write("bundles/5.json", r#"{"Name": "All", "Items": []}"#);
        write("outfits/7.rbxmx", LOOK);
        let mut details = Details {
            places: vec![("Start".to_owned(), 3)],
            everyone: Some(7),
            choice: None,
        };
        let list = details.of(&folder).unwrap();
        details.everyone = Some(8);
        let missing = details.of(&folder).unwrap_err();
        write("outfits/8.rbxmx", HAT);
        let none = details.of(&folder).unwrap_err();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(list["Assets"]["40"]["Name"], "Tall Hat");
        assert_eq!(list["Assets"]["40"]["Description"], "It is tall.");
        assert_eq!(list["Assets"]["40"]["AssetTypeId"], 8);
        assert_eq!(list["Assets"]["9"]["Name"], "Elsewhere");
        assert_eq!(list["Bundles"]["5"]["Id"], 5);
        assert_eq!(list["Places"][0]["PlaceId"], 3);
        let look = &list["Everyone"];
        assert_eq!(look, &list["Outfits"]["7"]);
        assert_eq!(look["Shirt"], 41);
        assert_eq!(look["HeightScale"], 1.1);
        assert_eq!(look["HeadColor"], json!([1.0, 0.5, 0.0]));
        assert_eq!(look["Torso"], 77);
        assert_eq!(look["HatAccessory"], "40");
        assert!(missing.contains("outfits/8.rbxm"), "{missing}");
        assert!(none.contains("no HumanoidDescription"), "{none}");
    }
}
