//! The attributes of an instance, as core values.

use placewright_core::value::{FontStyle, UDim};
use placewright_core::{DataModel, Error, InstanceId, Value};
use rbx_types::{
    Attributes, BinaryString, ColorSequence, ColorSequenceKeypoint, EnumItem, NumberRange,
    NumberSequence, NumberSequenceKeypoint, Variant,
};

use crate::{convert, opaque, other_variant};

/// The property the attributes are kept in.
const PROPERTY: &str = "Attributes";

/// The longest name of one, in characters.
const NAME_LIMIT: usize = 100;

/// An instance's attributes, by name, in the names' order.
pub fn attributes(model: &DataModel, id: InstanceId) -> Vec<(String, Value)> {
    let Ok(properties) = model.properties(id) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (_, value) in properties {
        let Value::Other(other) = value else {
            continue;
        };
        if let Some(Variant::Attributes(attributes)) = other_variant(other) {
            for (name, value) in attributes.iter() {
                // A text attribute is kept as bytes.
                let value = match value {
                    Variant::BinaryString(bytes) => {
                        Value::string(String::from_utf8_lossy(bytes.as_ref()))
                    }
                    value => convert(value, None, &|_| None),
                };
                found.push((name.clone(), value));
            }
        }
    }
    found
}

/// Gives an instance an attribute, or with no value takes it away. It is kept as the number
/// it was, where it was a shorter one than scripts have. Fails for a value no attribute can
/// have, which is then told.
pub fn set_attribute(
    model: &mut DataModel,
    id: InstanceId,
    name: &str,
    value: Option<&Value>,
) -> Result<Result<(), Value>, Error> {
    let held = model.set_value(id, PROPERTY)?;
    let held = match held.and_then(other_of) {
        Some(Variant::Attributes(all)) => Some(all),
        _ => None,
    };
    let mut all = held.cloned().unwrap_or_else(Attributes::new);
    let before = all.remove(name);
    if let Some(value) = value {
        let Some(mut new) = to_variant(value) else {
            return Ok(Err(value.clone()));
        };
        if let Variant::Float64(n) = new {
            new = match before {
                Some(Variant::Float32(_)) => Variant::Float32(n as f32),
                Some(Variant::Int32(_)) if n.fract() == 0.0 => Variant::Int32(n as i32),
                Some(Variant::Int64(_)) if n.fract() == 0.0 => Variant::Int64(n as i64),
                _ => new,
            };
        }
        all.insert(name.to_owned(), new);
    }
    model.set_unchecked(id, PROPERTY, opaque(&Variant::Attributes(all)))?;
    Ok(Ok(()))
}

/// Why an attribute cannot be called that.
pub fn attribute_name_fault(name: &str) -> Option<&'static str> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '/' | '_');
    if name.is_empty() || !name.chars().all(allowed) {
        return Some(
            "Attribute names can only contain letters, digits, periods, hyphens, slashes \
             and underscores, and cannot be empty",
        );
    }
    if name.chars().count() > NAME_LIMIT {
        return Some("Attribute names cannot be longer than 100 characters");
    }
    name.starts_with("RBX")
        .then_some("Attribute names cannot start with RBX")
}

fn other_of(value: &Value) -> Option<&Variant> {
    match value {
        Value::Other(other) => other_variant(other),
        _ => None,
    }
}

fn udim(u: UDim) -> rbx_types::UDim {
    rbx_types::UDim::new(u.scale, u.offset)
}

/// A value as a place file keeps it in an attribute, or `None` if no attribute can hold
/// a value of its type.
pub fn to_variant(value: &Value) -> Option<Variant> {
    let vector2 = |v: [f32; 2]| rbx_types::Vector2::new(v[0], v[1]);
    let vector3 = |v: [f32; 3]| rbx_types::Vector3::new(v[0], v[1], v[2]);
    let color = |c: [f32; 3]| rbx_types::Color3::new(c[0], c[1], c[2]);
    Some(match value {
        Value::Bool(b) => Variant::Bool(*b),
        Value::Number(n) => Variant::Float64(*n),
        // A file keeps text as bytes, so that is how it is kept here too.
        Value::String(text) => Variant::BinaryString(BinaryString::from(text.as_bytes())),
        Value::Bytes(bytes) => Variant::BinaryString(BinaryString::from(&bytes[..])),
        Value::Vector2(v) => Variant::Vector2(vector2(*v)),
        Value::Vector3(v) => Variant::Vector3(vector3(*v)),
        Value::Color3(c) => Variant::Color3(color(*c)),
        Value::UDim(u) => Variant::UDim(udim(*u)),
        Value::UDim2(u) => Variant::UDim2(rbx_types::UDim2::new(udim(u.x), udim(u.y))),
        Value::Rect(r) => Variant::Rect(rbx_types::Rect::new(vector2(r.min), vector2(r.max))),
        Value::NumberRange(r) => Variant::NumberRange(NumberRange::new(r.min, r.max)),
        Value::CFrame(frame) => {
            let [x, y, z] = frame.rotation.map(vector3);
            Variant::CFrame(rbx_types::CFrame::new(
                vector3(frame.position),
                rbx_types::Matrix3::new(x, y, z),
            ))
        }
        Value::NumberSequence(points) => Variant::NumberSequence(NumberSequence {
            keypoints: points
                .iter()
                .map(|k| NumberSequenceKeypoint::new(k.time, k.value, k.envelope))
                .collect(),
        }),
        Value::ColorSequence(points) => Variant::ColorSequence(ColorSequence {
            keypoints: points
                .iter()
                .map(|k| ColorSequenceKeypoint::new(k.time, color(k.color)))
                .collect(),
        }),
        Value::Font(font) => Variant::Font(rbx_types::Font::new(
            &font.family,
            rbx_types::FontWeight::from_u16(font.weight).unwrap_or_default(),
            match font.style {
                FontStyle::Normal => rbx_types::FontStyle::Normal,
                FontStyle::Italic => rbx_types::FontStyle::Italic,
            },
        )),
        Value::Enum(item) => Variant::EnumItem(EnumItem {
            ty: item.enum_name.to_string(),
            value: item.value,
        }),
        other => match other_of(other) {
            Some(color @ Variant::BrickColor(_)) => color.clone(),
            _ => return None,
        },
    })
}
