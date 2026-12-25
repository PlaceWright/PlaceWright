//! What a `HumanoidDescription` says, read from its properties and from the
//! descriptions in it.

use placewright_core::value::asset::asset_id;
use placewright_core::{DataModel, Error, InstanceId, Value};
use serde_json::Value as Json;

use super::body::{colors_of, LIMBS};
use super::scale::{sizes_of, NUMBERS};
use super::{character_of, DESCRIPTION};

/// The hidden properties that hold its emotes, as JSON: each name with its ids, and
/// each name that is equipped with its slot.
pub const EMOTES: &str = "EmoteList";
/// See [`EMOTES`].
pub const EQUIPPED: &str = "EquippedEmoteList";

/// The class of one accessory in a description, and of one limb.
pub(crate) const ACCESSORY: &str = "AccessoryDescription";
pub(crate) const BODY_PART: &str = "BodyPartDescription";

/// The class of one piece of make-up in a description.
pub(crate) const MAKEUP: &str = "MakeupDescription";

/// The property that lists the rigid accessories of each kind, with the kind's number
/// in the `AccessoryType` enum.
const RIGID: [(&str, u32); 8] = [
    ("HatAccessory", 1),
    ("HairAccessory", 2),
    ("FaceAccessory", 3),
    ("NeckAccessory", 4),
    ("ShouldersAccessory", 5),
    ("FrontAccessory", 6),
    ("BackAccessory", 7),
    ("WaistAccessory", 8),
];

/// The clothes and the face: the property, and the class, the name and the property of
/// what shows it.
pub(crate) const CLOTHES: [(&str, &str, &str, &str); 3] = [
    ("Shirt", "Shirt", "Shirt", "ShirtTemplate"),
    ("Pants", "Pants", "Pants", "PantsTemplate"),
    ("GraphicTShirt", "ShirtGraphic", "Shirt Graphic", "Graphic"),
];

/// One accessory a description names.
#[derive(Clone, Debug, PartialEq)]
pub struct Worn {
    /// The asset; zero for one that is given as an instance.
    pub asset: i64,
    /// Its number in the `AccessoryType` enum.
    pub kind: u32,
    /// Where a layered one goes among the others. A rigid one has none.
    pub order: Option<i64>,
    /// How far a layered one stands off, if that is said.
    pub puffiness: Option<f64>,
    /// How it is moved, turned (in degrees) and sized from where it would hang.
    pub position: [f32; 3],
    /// See `position`.
    pub rotation: [f32; 3],
    /// See `position`.
    pub scale: [f32; 3],
    /// The `AccessoryDescription` that names it.
    pub(crate) source: Option<InstanceId>,
}

impl Worn {
    /// An accessory hung where it is made for.
    pub fn new(asset: i64, kind: u32, order: Option<i64>) -> Worn {
        Worn {
            asset,
            kind,
            order,
            puffiness: None,
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            source: None,
        }
    }
}

/// The ids in a list separated by commas. An address of an asset counts as its id.
fn ids_in(list: &str) -> Vec<i64> {
    let ids = list.split(',').map(str::trim);
    ids.filter_map(|id| id.parse().ok().or_else(|| Some(asset_id(id)? as i64)))
        .filter(|id| *id != 0)
        .collect()
}

/// The accessory type of that name.
fn kind_named(model: &DataModel, name: &str) -> Option<u32> {
    let item = model.class_db().enum_item("AccessoryType", name)?;
    Some(item.value)
}

/// The layered accessories a place file keeps as text.
fn in_blob(model: &DataModel, text: &str) -> Vec<Worn> {
    let Ok(Json::Array(entries)) = serde_json::from_str(text) else {
        return Vec::new();
    };
    let entries = entries.iter().filter_map(|entry| {
        let kind = match entry.get("AccessoryType")? {
            Json::String(name) => kind_named(model, name)?,
            other => u32::try_from(other.as_u64()?).ok()?,
        };
        let order = entry.get("Order").and_then(Json::as_i64).unwrap_or(0);
        // Those of a place file are layered, and do not say so.
        let layered = entry.get("IsLayered").and_then(Json::as_bool);
        let order = layered.unwrap_or(true).then_some(order);
        let mut worn = Worn::new(entry.get("AssetId")?.as_i64()?, kind, order);
        worn.puffiness = entry.get("Puffiness").and_then(Json::as_f64);
        for (name, to) in [
            ("Position", &mut worn.position),
            ("Rotation", &mut worn.rotation),
            ("Scale", &mut worn.scale),
        ] {
            let told = entry.get(name).and_then(Json::as_array);
            for (axis, told) in to.iter_mut().zip(told.into_iter().flatten()) {
                *axis = told.as_f64().map_or(*axis, |told| told as f32);
            }
        }
        Some(worn)
    });
    entries.collect()
}

/// The children of a description of one class.
pub(crate) fn of_class(model: &DataModel, id: InstanceId, class: &str) -> Vec<InstanceId> {
    let mut found = model.children(id).unwrap_or_default();
    found.retain(|child| model.is_a(*child, class) == Ok(true));
    found
}

/// Every accessory the description names, the rigid ones first and each asset once.
pub fn accessories(model: &DataModel, description: InstanceId) -> Vec<Worn> {
    let read = model.read(description);
    let mut all: Vec<Worn> = Vec::new();
    for (property, kind) in RIGID {
        let ids = read.text(property).map(|list| ids_in(&list));
        let ids = ids.unwrap_or_default().into_iter();
        all.extend(ids.map(|id| Worn::new(id, kind, None)));
    }
    if let Some(blob) = read.text("AccessoryBlob") {
        all.extend(in_blob(model, &blob));
    }
    for source in of_class(model, description, ACCESSORY) {
        let read = model.read(source);
        let layered = read.flag("IsLayered", false);
        all.push(Worn {
            asset: read.whole("AssetId", 0),
            kind: read.item("AccessoryType", 0),
            order: layered.then(|| read.whole("Order", 0)),
            // One that nobody set leaves the garment its own.
            puffiness: read
                .stored("Puffiness")
                .and_then(|puffiness| match puffiness {
                    Value::Number(puffiness) => Some(puffiness),
                    _ => None,
                }),
            position: read.vector("Position").unwrap_or([0.0; 3]),
            rotation: read.vector("Rotation").unwrap_or([0.0; 3]),
            scale: read.vector("Scale").unwrap_or([1.0; 3]),
            source: Some(source),
        });
    }
    let mut seen = std::collections::BTreeSet::new();
    all.retain(|worn| worn.asset == 0 || seen.insert(worn.asset));
    all
}

/// `HumanoidDescription:SetAccessories`: the layered accessories become these, and with
/// `rigid` the others too: one with no order is a rigid one.
pub fn set_accessories(
    model: &mut DataModel,
    description: InstanceId,
    list: &[Worn],
    rigid: bool,
) -> Result<(), Error> {
    for old in of_class(model, description, ACCESSORY) {
        if rigid || model.read(old).flag("IsLayered", false) {
            model.destroy(old)?;
        }
    }
    model.set_unchecked(description, "AccessoryBlob", Value::string(""))?;
    if rigid {
        for (property, kind) in RIGID {
            let ids = list
                .iter()
                .filter(|worn| worn.order.is_none() && worn.kind == kind);
            let ids: Vec<String> = ids.map(|worn| worn.asset.to_string()).collect();
            model.set(description, property, Value::string(ids.join(",")))?;
        }
    }
    let shown = |worn: &&Worn| {
        worn.order.is_some() || rigid && RIGID.iter().all(|(_, kind)| *kind != worn.kind)
    };
    for worn in list.iter().filter(shown) {
        let made = model.create(ACCESSORY)?;
        for (name, value) in [
            ("AssetId", Value::Int(worn.asset)),
            (
                "AccessoryType",
                Value::enum_item("AccessoryType", worn.kind),
            ),
            ("IsLayered", Value::Bool(worn.order.is_some())),
            ("Order", Value::Int(worn.order.unwrap_or(0))),
            ("Position", Value::Vector3(worn.position)),
            ("Rotation", Value::Vector3(worn.rotation)),
            ("Scale", Value::Vector3(worn.scale)),
        ] {
            model.set(made, name, value)?;
        }
        if let Some(puffiness) = worn.puffiness {
            model.set(made, "Puffiness", Value::Number(puffiness))?;
        }
        model.set_parent(made, Some(description))?;
    }
    Ok(())
}

/// What a description says of one limb.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct OfLimb {
    /// The asset it is made of; zero for the one the character has.
    pub(crate) asset: i64,
    /// The limb itself, given as an instance.
    pub(crate) instance: Option<InstanceId>,
    /// Its colour, if one was ever set.
    pub(crate) color: Option<[f32; 3]>,
}

/// What the description says of each limb, in the order of [`LIMBS`].
pub(crate) fn limbs(model: &DataModel, description: InstanceId) -> [OfLimb; 6] {
    let color_set = |id: InstanceId, name: &str| match model.set_value(id, name) {
        Ok(Some(Value::Color3(color))) => Some(*color),
        _ => None,
    };
    let mut limbs = LIMBS.map(|limb| OfLimb {
        asset: model.read(description).whole(limb.name, 0),
        instance: None,
        color: color_set(description, &format!("{}Color", limb.name)),
    });
    for part in of_class(model, description, BODY_PART) {
        let read = model.read(part);
        let Some(limb) = limbs.get_mut(read.item("BodyPart", 0) as usize) else {
            continue;
        };
        let asset = read.whole("AssetId", 0);
        limb.asset = if asset == 0 { limb.asset } else { asset };
        limb.instance = read.instance("Instance").or(limb.instance);
        limb.color = color_set(part, "Color").or(limb.color);
    }
    limbs
}

/// One piece of make-up a description names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Makeup {
    pub(crate) asset: i64,
    /// The make-up itself, given as an instance.
    pub(crate) instance: Option<InstanceId>,
}

/// The make-up of a description, what lies lowest first.
pub(crate) fn makeup(model: &DataModel, description: InstanceId) -> Vec<Makeup> {
    let mut all: Vec<(i64, Makeup)> = of_class(model, description, MAKEUP)
        .into_iter()
        .map(|source| {
            let read = model.read(source);
            let one = Makeup {
                asset: read.whole("AssetId", 0),
                instance: read.instance("Instance"),
            };
            (read.whole("Order", 0), one)
        })
        .collect();
    all.sort_by_key(|(order, one)| (*order, one.asset));
    all.into_iter().map(|(_, one)| one).collect()
}

/// Every asset a character wears by a description, with its number in the `AssetType`
/// enum and that type's name.
pub fn assets(model: &DataModel, description: InstanceId) -> Vec<(i64, u32, &'static str)> {
    let read = model.read(description);
    let mut all: Vec<(i64, u32, &'static str)> = limbs(model, description)
        .iter()
        .zip(LIMB_TYPES)
        .filter(|(limb, _)| limb.instance.is_none())
        .map(|(limb, (kind, name))| (limb.asset, kind, name))
        .collect();
    for (property, kind, name) in [
        ("Shirt", 11, "Shirt"),
        ("Pants", 12, "Pants"),
        ("GraphicTShirt", 2, "T-Shirt"),
        ("Face", 18, "Face"),
    ] {
        all.push((read.whole(property, 0), kind, name));
    }
    for worn in accessories(model, description) {
        let own = worn
            .source
            .and_then(|id| model.read(id).instance("Instance"));
        let kind = ACCESSORY_TYPES.get(worn.kind as usize);
        if own.is_none() {
            let (kind, name) = kind.copied().unwrap_or((8, "Hat"));
            all.push((worn.asset, kind, name));
        }
    }
    for one in makeup(model, description) {
        if one.instance.is_none() {
            all.push((one.asset, 88, "Face Makeup"));
        }
    }
    all.retain(|(asset, _, _)| *asset != 0);
    all
}

/// The `AssetType` of each limb, in the order of [`LIMBS`].
const LIMB_TYPES: [(u32, &str); 6] = [
    (17, "Head"),
    (27, "Torso"),
    (29, "Left Arm"),
    (28, "Right Arm"),
    (30, "Left Leg"),
    (31, "Right Leg"),
];

/// The `AssetType` of each item of `AccessoryType`.
const ACCESSORY_TYPES: [(u32, &str); 20] = [
    (8, "Hat"),
    (8, "Hat"),
    (41, "Hair Accessory"),
    (42, "Face Accessory"),
    (43, "Neck Accessory"),
    (44, "Shoulder Accessory"),
    (45, "Front Accessory"),
    (46, "Back Accessory"),
    (47, "Waist Accessory"),
    (64, "T-Shirt Accessory"),
    (65, "Shirt Accessory"),
    (66, "Pants Accessory"),
    (67, "Jacket Accessory"),
    (68, "Sweater Accessory"),
    (69, "Shorts Accessory"),
    (70, "Left Shoe Accessory"),
    (71, "Right Shoe Accessory"),
    (72, "Dress Skirt Accessory"),
    (76, "Eyebrow Accessory"),
    (77, "Eyelash Accessory"),
];

/// The number in the `AssetType` enum of an accessory, by its number in `AccessoryType`.
pub fn accessory_asset_type(kind: u32) -> u32 {
    ACCESSORY_TYPES.get(kind as usize).map_or(8, |(id, _)| *id)
}

/// The scales a description gives, in the order of [`NUMBERS`].
pub(crate) fn sizes(model: &DataModel, description: InstanceId) -> [f64; 6] {
    let read = model.read(description);
    NUMBERS.map(|(_, property, usual)| read.wide_number(property, usual))
}

/// The emotes of a description: each name with its ids, in the order they were added.
pub fn emotes(model: &DataModel, description: InstanceId) -> Vec<(String, Vec<i64>)> {
    let text = model.read(description).text(EMOTES);
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Sets the emotes of a description.
pub fn set_emotes(
    model: &mut DataModel,
    description: InstanceId,
    emotes: &[(String, Vec<i64>)],
) -> Result<(), Error> {
    let text = serde_json::to_string(emotes).unwrap_or_default();
    model.set_unchecked(description, EMOTES, Value::string(text))
}

/// The emotes that are equipped: each name with its slot.
pub fn equipped(model: &DataModel, description: InstanceId) -> Vec<(String, i64)> {
    let text = model.read(description).text(EQUIPPED);
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Sets which emotes are equipped.
pub fn set_equipped(
    model: &mut DataModel,
    description: InstanceId,
    equipped: &[(String, i64)],
) -> Result<(), Error> {
    let text = serde_json::to_string(equipped).unwrap_or_default();
    model.set_unchecked(description, EQUIPPED, Value::string(text))
}

/// The description that was last put on a `Humanoid`: the one it holds.
pub(crate) fn applied(model: &DataModel, humanoid: InstanceId) -> Option<InstanceId> {
    model
        .find_first_child_of_class(humanoid, DESCRIPTION)
        .ok()?
}

/// `Humanoid:GetAppliedDescription`: a copy of the description it wears, or, if none
/// was ever put on it, one that says how it looks.
pub fn describe(model: &mut DataModel, humanoid: InstanceId) -> Result<InstanceId, Error> {
    if let Some(applied) = applied(model, humanoid) {
        return model.clone_tree(applied);
    }
    let made = model.create(DESCRIPTION)?;
    let Some(character) = character_of(model, humanoid) else {
        return Ok(made);
    };
    for (limb, color) in LIMBS.iter().zip(colors_of(model, character)) {
        model.set(made, &format!("{}Color", limb.name), Value::Color3(color))?;
    }
    let sizes = sizes_of(model, humanoid);
    for ((_, property, _), size) in NUMBERS.into_iter().zip(sizes) {
        model.set(made, property, Value::Number(size))?;
    }
    for (property, class, _, template) in CLOTHES {
        let clothing = model.find_first_child_of_class(character, class)?;
        let image = clothing.map(|clothing| model.read(clothing).content_id(template));
        if let Some(id) = image.and_then(|image| asset_id(&image)) {
            model.set(made, property, Value::Int(id as i64))?;
        }
    }
    Ok(made)
}
