//! A value of the tree as a file has it, which is what the loader made it from.

use placewright_classdata::names::data_type;
use placewright_classdata::{other_variant, to_variant};
use placewright_core::tags::Tags;
use placewright_core::Value;
use rbx_reflection::DataType;
use rbx_types::{
    BinaryString, Content, ContentId, CustomPhysicalProperties, Enum, PhysicalProperties,
    SharedString, Variant, VariantType,
};

/// The value of a property by its name for scripts. None for no value, for a reference, and
/// for what files have no form for.
pub(crate) fn variant(class: &str, name: &str, value: &Value) -> Option<Variant> {
    let kind = match data_type(class, name) {
        Some(DataType::Value(kind)) => Some(*kind),
        _ => None,
    };
    Some(match value {
        Value::Nil | Value::Instance(_) => return None,
        Value::Other(other) => match Tags::of(value) {
            Some(tags) => {
                let tags = tags.iter().map(|tag| tag.to_string());
                Variant::Tags(tags.collect::<Vec<String>>().into())
            }
            None => other_variant(other)?.clone(),
        },
        Value::Enum(item) => match data_type(class, name) {
            Some(DataType::Enum(_)) => Enum::from_u32(item.value).into(),
            _ => to_variant(value)?,
        },
        Value::Int(n) => match kind {
            Some(VariantType::Int64) => Variant::Int64(*n),
            Some(VariantType::Float32) => Variant::Float32(*n as f32),
            Some(VariantType::Float64) => Variant::Float64(*n as f64),
            _ => Variant::Int32(i32::try_from(*n).ok()?),
        },
        Value::Number(n) => match kind {
            Some(VariantType::Float32) => Variant::Float32(*n as f32),
            Some(VariantType::Int32) => Variant::Int32(*n as i32),
            Some(VariantType::Int64) => Variant::Int64(*n as i64),
            _ => Variant::Float64(*n),
        },
        Value::String(text) => match kind {
            Some(VariantType::ContentId) => ContentId::from(text.as_ref()).into(),
            Some(VariantType::Content) if text.is_empty() => Content::none().into(),
            Some(VariantType::Content) => Content::from_uri(text.as_ref()).into(),
            Some(VariantType::BinaryString) => BinaryString::from(text.as_bytes()).into(),
            Some(VariantType::SharedString) => SharedString::new(text.as_bytes().to_vec()).into(),
            _ => Variant::String(text.to_string()),
        },
        Value::Content(None) => Content::none().into(),
        Value::Content(Some(uri)) => match kind {
            Some(VariantType::ContentId) => ContentId::from(uri.as_ref()).into(),
            _ => Content::from_uri(uri.as_ref()).into(),
        },
        Value::Bytes(bytes) => match kind {
            Some(VariantType::SharedString) => SharedString::new(bytes.to_vec()).into(),
            Some(VariantType::String) => String::from_utf8(bytes.to_vec()).ok()?.into(),
            _ => BinaryString::from(&bytes[..]).into(),
        },
        Value::PhysicalProperties(None) => PhysicalProperties::Default.into(),
        Value::PhysicalProperties(Some(of)) => {
            PhysicalProperties::Custom(CustomPhysicalProperties::new(
                of.density,
                of.friction,
                of.elasticity,
                of.friction_weight,
                of.elasticity_weight,
                of.acoustic_absorption,
            ))
            .into()
        }
        Value::CFrame(_) if kind == Some(VariantType::OptionalCFrame) => match to_variant(value)? {
            Variant::CFrame(frame) => Variant::OptionalCFrame(Some(frame)),
            other => other,
        },
        _ => to_variant(value)?,
    })
}
