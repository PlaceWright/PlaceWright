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
        let mut worn = Worn::new(entry.get("AssetId")?.as_i64()?, kind, Some(order));
        worn.puffiness = entry.get("Puffiness").and_then(Json::as_f64);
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
