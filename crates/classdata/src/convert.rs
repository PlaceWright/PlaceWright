//! Converts `rbx_types` values and types to the core's.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::value::{
    CFrame, ColorSequenceKeypoint, CustomPhysicalProperties, Font, FontStyle, NumberRange,
    NumberSequenceKeypoint, OtherValue, Rect, UDim, UDim2,
};
use placewright_core::{InstanceId, Value, ValueType};
use rbx_reflection::DataType;
use rbx_types::{ContentType, PhysicalProperties, Ref, Variant, VariantType};

/// The core type for a property the database gives this type.
///
/// Byte colours are `Color3`. A content id is a `String`, because that is what a script
/// reads from such a property; only the newer `Content` type is `Content`. A type the
/// core has no variant for is `Other`, named as the database names it.
pub fn value_type(data_type: &DataType<'_>) -> ValueType {
    match data_type {
        DataType::Enum(name) => ValueType::Enum(Rc::from(*name)),
        DataType::Value(ty) => variant_type(*ty),
        _ => ValueType::Other("Unknown".into()),
    }
}

/// The core type for a file value type. See [`value_type`].
pub fn variant_type(ty: VariantType) -> ValueType {
    match ty {
        VariantType::Bool => ValueType::Bool,
        VariantType::Int32 | VariantType::Int64 => ValueType::Int,
        VariantType::Float32 | VariantType::Float64 => ValueType::Number,
        VariantType::String | VariantType::ContentId => ValueType::String,
        VariantType::BinaryString | VariantType::SharedString => ValueType::Bytes,
        VariantType::Vector2 => ValueType::Vector2,
        VariantType::Vector3 => ValueType::Vector3,
        VariantType::CFrame => ValueType::CFrame,
        VariantType::Color3 | VariantType::Color3uint8 => ValueType::Color3,
        VariantType::Ref => ValueType::Instance,
        VariantType::UDim => ValueType::UDim,
        VariantType::UDim2 => ValueType::UDim2,
        VariantType::NumberRange => ValueType::NumberRange,
        VariantType::Rect => ValueType::Rect,
        VariantType::NumberSequence => ValueType::NumberSequence,
        VariantType::ColorSequence => ValueType::ColorSequence,
        VariantType::Content => ValueType::Content,
        VariantType::Font => ValueType::Font,
        VariantType::PhysicalProperties => ValueType::PhysicalProperties,
        other => ValueType::Other(type_name(other).into()),
    }
}

/// The name the database gives a value type, used as the type name of `Value::Other`.
fn type_name(ty: VariantType) -> String {
    format!("{ty:?}")
}

/// Keeps a file value whole and undecoded, as `Value::Other` named after its file type.
/// [`convert`] does this for every type the core has no variant for; the place loader
/// does it for every property the database does not know.
///
/// Two such values are equal only if they are one: every `BrickColor` of one colour is,
/// so that a team's colour can be compared with a player's.
pub fn opaque(variant: &Variant) -> Value {
    thread_local! {
        static BRICKS: RefCell<BTreeMap<u16, OtherValue>> = const { RefCell::new(BTreeMap::new()) };
    }
    if let Variant::BrickColor(color) = variant {
        return BRICKS.with_borrow_mut(|bricks| {
            let brick = bricks.entry(*color as u16).or_insert_with(|| OtherValue {
                type_name: type_name(variant.ty()).into(),
                payload: Rc::new(variant.clone()),
            });
            Value::Other(brick.clone())
        });
    }
    Value::Other(OtherValue {
        type_name: type_name(variant.ty()).into(),
        payload: Rc::new(variant.clone()),
    })
}

/// The `rbx_types` value kept inside a `Value::Other` made by [`convert`].
pub fn other_variant(value: &OtherValue) -> Option<&Variant> {
    value.payload.downcast_ref::<Variant>()
}

pub(crate) fn v3(v: rbx_types::Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn color(c: rbx_types::Color3) -> [f32; 3] {
    [c.r, c.g, c.b]
}

fn udim(u: rbx_types::UDim) -> UDim {
    UDim {
        scale: u.scale,
        offset: u.offset,
    }
}

/// Converts a file value to a core value.
///
/// - `expected` is the property's type, if the class data knows the property. Files
///   hold an enum as a bare number, so the enum's name comes from here; without it the
///   value stays `Other`. Where the stored type differs from the expected one in a way
///   a property set would accept (an integer for a number, say), it is converted.
/// - `resolve` maps a file reference to an instance. A reference it does not know, and
///   the null reference, become `Instance(None)`. Pass `&|_| None` where there are no
///   instances, as for class defaults.
///
/// 32-bit floats are widened exactly, so 0.8 reads as 0.800000011920929, as it does to
/// a script. Byte colours become floats, each channel divided by 255. A custom physical
/// material loses its acoustic absorption, which the core does not hold. Every type the
/// core has no variant for is kept whole as `Other`; see [`other_variant`].
pub fn convert(
    variant: &Variant,
    expected: Option<&ValueType>,
    resolve: &dyn Fn(Ref) -> Option<InstanceId>,
) -> Value {
    let value = match variant {
        Variant::Bool(b) => Value::Bool(*b),
        Variant::Int32(n) => Value::Int(i64::from(*n)),
        Variant::Int64(n) => Value::Int(*n),
        Variant::Float32(n) => Value::Number(f64::from(*n)),
        Variant::Float64(n) => Value::Number(*n),
        Variant::String(s) => Value::String(s.as_str().into()),
        Variant::ContentId(id) => Value::String(id.as_str().into()),
        Variant::BinaryString(bytes) => {
            let bytes: &[u8] = bytes.as_ref();
            Value::Bytes(bytes.into())
        }
        Variant::SharedString(shared) => Value::Bytes(shared.data().into()),
        Variant::Vector2(v) => Value::Vector2([v.x, v.y]),
        Variant::Vector3(v) => Value::Vector3(v3(*v)),
        Variant::CFrame(cf) => Value::CFrame(CFrame {
            position: v3(cf.position),
            rotation: [
                v3(cf.orientation.x),
                v3(cf.orientation.y),
                v3(cf.orientation.z),
            ],
        }),
        Variant::Color3(c) => Value::Color3(color(*c)),
        Variant::Color3uint8(c) => Value::Color3(color((*c).into())),
        Variant::Enum(item) => match expected {
            Some(ValueType::Enum(name)) => Value::enum_item(name.clone(), item.to_u32()),
            _ => opaque(variant),
        },
        Variant::EnumItem(item) => Value::enum_item(item.ty.as_str(), item.value),
        Variant::Ref(r) => Value::Instance(if r.is_some() { resolve(*r) } else { None }),
        Variant::UDim(u) => Value::UDim(udim(*u)),
        Variant::UDim2(u) => Value::UDim2(UDim2 {
            x: udim(u.x),
            y: udim(u.y),
        }),
        Variant::NumberRange(r) => Value::NumberRange(NumberRange {
            min: r.min,
            max: r.max,
        }),
        Variant::Rect(r) => Value::Rect(Rect {
            min: [r.min.x, r.min.y],
            max: [r.max.x, r.max.y],
        }),
        Variant::NumberSequence(seq) => Value::NumberSequence(
            seq.keypoints
                .iter()
                .map(|k| NumberSequenceKeypoint {
                    time: k.time,
                    value: k.value,
                    envelope: k.envelope,
                })
                .collect(),
        ),
        Variant::ColorSequence(seq) => Value::ColorSequence(
            seq.keypoints
                .iter()
                .map(|k| ColorSequenceKeypoint {
                    time: k.time,
                    color: color(k.color),
                })
                .collect(),
        ),
        Variant::Content(content) => match content.value() {
            ContentType::None => Value::Content(None),
            ContentType::Uri(uri) => Value::Content(Some(uri.as_str().into())),
            // Content that is an object in the file; the core's Content is a URI only.
            _ => opaque(variant),
        },
        Variant::Font(font) => Value::Font(Font {
            family: font.family.as_str().into(),
            weight: font.weight.as_u16(),
            style: match font.style {
                rbx_types::FontStyle::Italic => FontStyle::Italic,
                _ => FontStyle::Normal,
            },
        }),
        Variant::PhysicalProperties(properties) => Value::PhysicalProperties(match properties {
            PhysicalProperties::Default => None,
            PhysicalProperties::Custom(custom) => Some(CustomPhysicalProperties {
                density: custom.density(),
                friction: custom.friction(),
                elasticity: custom.elasticity(),
                friction_weight: custom.friction_weight(),
                elasticity_weight: custom.elasticity_weight(),
            }),
        }),
        _ => opaque(variant),
    };
    match expected {
        Some(ty) => ty.coerce(value).unwrap_or_else(|unchanged| unchanged),
        None => value,
    }
}
