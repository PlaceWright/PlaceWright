//! A look as a pack and a message hold one: the properties of a `HumanoidDescription`
//! that are not as usual, as an object of JSON. A colour is a list of three numbers from
//! 0 to 1.
//!
//! The descriptions in a description are folded into its own properties: a limb into
//! that limb's asset and colour, an accessory into `AccessoryBlob`, make-up into
//! `Makeup`.

use placewright_core::{DataModel, Error, InstanceId, Value, ValueType};
use serde_json::{json, Map, Value as Json};

use super::body::LIMBS;
use super::description::{self, of_class, ACCESSORY, EMOTES, EQUIPPED, MAKEUP};
use super::DESCRIPTION;

/// The key that holds what a description's `MakeupDescription`s say.
const MAKEUP_LIST: &str = "Makeup";

/// The properties of a look that are not of the description itself but of any instance.
const NOT_LOOKS: [&str; 4] = ["Name", "Parent", "Archivable", "AccessoryBlob"];

fn number(value: f64) -> Json {
    // Told as it was written: a scale of 0.9 kept as 32 bits is not 0.8999999761581421.
    let short = (value as f32).to_string().parse().unwrap_or(value);
    json!(short)
}

fn vector(value: [f32; 3]) -> Json {
    Json::Array(value.map(|v| number(v.into())).to_vec())
}

/// What a description says, as an object. A property nobody set is left out.
pub fn write(model: &DataModel, description: InstanceId) -> Map<String, Json> {
    let mut look = Map::new();
    let names: Vec<String> = match model.properties(description) {
        Ok(all) => all.map(|(name, _)| name.to_owned()).collect(),
        Err(_) => return look,
    };
    for name in names {
        if NOT_LOOKS.contains(&name.as_str()) {
            continue;
        }
        let Ok(Some(value)) = model.set_value(description, &name) else {
            continue;
        };
        let told = match value {
            Value::Color3(color) => vector(*color),
            Value::Number(value) => number(*value),
            Value::Int(0) => continue,
            Value::Int(value) => json!(value),
            Value::String(text) if !text.is_empty() => json!(&**text),
            _ => continue,
        };
        look.insert(name, told);
    }
    let limbs = description::limbs(model, description);
    for (limb, said) in LIMBS.iter().zip(limbs) {
        if said.asset != 0 {
            look.insert(limb.name.to_owned(), json!(said.asset));
        }
        if let Some(color) = said.color {
            look.insert(format!("{}Color", limb.name), vector(color));
        }
    }
    let read = |id: InstanceId| model.read(id);
    let mut worn = read(description)
        .text("AccessoryBlob")
        .and_then(|blob| serde_json::from_str::<Vec<Json>>(&blob).ok())
        .unwrap_or_default();
    for source in of_class(model, description, ACCESSORY) {
        let of = read(source);
        let mut one = json!({
            "AssetId": of.whole("AssetId", 0),
            "AccessoryType": of.item("AccessoryType", 0),
            "IsLayered": of.flag("IsLayered", false),
            "Order": of.whole("Order", 0),
        });
        if let Some(Value::Number(puffiness)) = of.stored("Puffiness") {
            one["Puffiness"] = number(puffiness);
        }
        for (name, usual) in [("Position", 0.0), ("Rotation", 0.0), ("Scale", 1.0)] {
            if let Some(at) = of.vector(name).filter(|at| *at != [usual; 3]) {
                one[name] = vector(at);
            }
        }
        worn.push(one);
    }
    if !worn.is_empty() {
        let blob = Json::Array(worn).to_string();
        look.insert("AccessoryBlob".to_owned(), json!(blob));
    }
    let makeup: Vec<Json> = of_class(model, description, MAKEUP)
        .into_iter()
        .map(|source| {
            let of = read(source);
            json!({
                "AssetId": of.whole("AssetId", 0),
                "MakeupType": of.item("MakeupType", 0),
                "Order": of.whole("Order", 0),
            })
        })
        .collect();
    if !makeup.is_empty() {
        look.insert(MAKEUP_LIST.to_owned(), Json::Array(makeup));
    }
    look
}

/// The value of a property of that type that JSON tells.
fn value_of(of: &ValueType, told: &Json) -> Option<Value> {
    Some(match of {
        ValueType::Color3 => {
            let list = told.as_array().filter(|list| list.len() == 3)?;
            let mut color = [0.0; 3];
            for (channel, told) in color.iter_mut().zip(list) {
                *channel = told.as_f64()?.clamp(0.0, 1.0) as f32;
            }
            Value::Color3(color)
        }
        ValueType::Number => Value::Number(told.as_f64().filter(|n| n.is_finite())?),
        ValueType::Int => Value::Int(told.as_i64()?),
        ValueType::String => Value::string(told.as_str()?),
        _ => return None,
    })
}

/// Makes a `HumanoidDescription`, out of the tree, of what [`write`] wrote or a developer
/// did by hand. What is no property of one is passed over.
pub fn read(model: &mut DataModel, look: &Map<String, Json>) -> Result<InstanceId, Error> {
    let made = model.create(DESCRIPTION)?;
    for (name, told) in look {
        if name == MAKEUP_LIST {
            for one in told.as_array().into_iter().flatten() {
                let whole = |name: &str| one.get(name).and_then(Json::as_i64).unwrap_or(0);
                let source = model.create(MAKEUP)?;
                let kind = u32::try_from(whole("MakeupType")).unwrap_or(0);
                model.set(source, "AssetId", Value::Int(whole("AssetId")))?;
                model.set(source, "MakeupType", Value::enum_item("MakeupType", kind))?;
                model.set(source, "Order", Value::Int(whole("Order")))?;
                model.set_parent(source, Some(made))?;
            }
            continue;
        }
        let value = if [EMOTES, EQUIPPED].contains(&name.as_str()) {
            told.as_str().map(Value::string)
        } else {
            let info = model.class_db().property(DESCRIPTION, name);
            info.and_then(|info| value_of(&info.value_type, told))
        };
        if let Some(value) = value.filter(|_| !NOT_LOOKS[..3].contains(&name.as_str())) {
            // `AccessoryBlob` is no script's to write, but the file's.
            model.set_unchecked(made, name, value)?;
        }
    }
    Ok(made)
}
