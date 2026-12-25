//! The bytes `SerializationService:SerializeValue` makes of a value, laid out as Studio's
//! were seen to be: a byte for the type, then the value, all little-endian. The types are
//! those of attributes, see [`crate::kept`], and some more. Tables are the caller's, since
//! only the script runtime has them; [`LIST`] and [`MAP`] are what each starts with.

use placewright_core::value::{
    ColorSequenceKeypoint, CustomPhysicalProperties, NumberSequenceKeypoint,
};
use placewright_core::Value;
use rbx_types::{
    Axes, BrickColor, Faces, Ray, Region3, Region3int16, SecurityCapabilities, Variant,
    Vector2int16, Vector3, Vector3int16,
};

use crate::kept::{length, put_floats, read_leaf, write_value};
use crate::wire::Fields;
use crate::{opaque, other_variant};

/// The type byte of nothing, of a text, of a table that is a list and of one with keys, and
/// of a `buffer`. After a text's and a buffer's comes the length, and after a table's how
/// many it holds, each a `u32`; a key is a length and a text.
pub const NIL: u8 = 0x01;
/// See [`NIL`].
pub const TEXT: u8 = 0x02;
/// See [`NIL`].
pub const LIST: u8 = 0x07;
/// See [`NIL`].
pub const MAP: u8 = 0x08;
/// See [`NIL`].
pub const BUFFER: u8 = 0x28;

const RAY: u8 = 0x0B;
const FACES: u8 = 0x0C;
const AXES: u8 = 0x0D;
const BRICK_COLOR: u8 = 0x0E;
const VECTOR2INT16: u8 = 0x12;
const VECTOR3INT16: u8 = 0x13;
const NUMBER_POINT: u8 = 0x18;
const COLOR_POINT: u8 = 0x1A;
const PHYSICAL: u8 = 0x1D;
const REGION3: u8 = 0x1F;
const REGION3INT16: u8 = 0x20;
const CAPABILITIES: u8 = 0x22;

/// Why bytes are no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// They end too soon.
    Short,
    /// They hold something no value is.
    Unknown,
}

/// How many bytes a value of one of the types [`crate::kept`] does not know takes.
fn own_length(kind: u8, rest: &[u8]) -> Option<usize> {
    Some(match kind {
        RAY | REGION3 => 24,
        FACES | AXES | VECTOR2INT16 => 4,
        VECTOR3INT16 => 6,
        NUMBER_POINT | REGION3INT16 => 12,
        COLOR_POINT => 20,
        PHYSICAL if *rest.first()? == 0 => 1,
        PHYSICAL => 25,
        CAPABILITIES => 8,
        _ => return None,
    })
}

/// Whether a type byte is one of a value that is no table, no text and no buffer.
fn is_known(kind: u8) -> bool {
    matches!(
        kind,
        0x03..=0x06 | 0x09..=0x15 | 0x17..=0x1D | 0x1F..=0x24
    )
}

fn vector(v: &Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn whole(v: &Vector3int16) -> [i16; 3] {
    [v.x, v.y, v.z]
}

/// The type byte and the bytes of a value. None for one that cannot be kept.
pub fn write(value: &Value) -> Option<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let kind = match value {
        Value::NumberSequenceKeypoint(point) => {
            put_floats(&mut out, &[point.envelope, point.time, point.value]);
            NUMBER_POINT
        }
        Value::ColorSequenceKeypoint(point) => {
            put_floats(&mut out, &[0.0, point.time]);
            put_floats(&mut out, &point.color);
            COLOR_POINT
        }
        Value::PhysicalProperties(Some(custom)) => {
            out.push(1);
            put_floats(
                &mut out,
                &[
                    custom.density,
                    custom.friction,
                    custom.elasticity,
                    custom.friction_weight,
                    custom.elasticity_weight,
                    custom.acoustic_absorption,
                ],
            );
            PHYSICAL
        }
        Value::Other(other) => match other_variant(other) {
            Some(variant) => write_variant(&mut out, variant)?,
            None => return write_value(value),
        },
        _ => return write_value(value),
    };
    Some((kind, out))
}

fn write_variant(out: &mut Vec<u8>, variant: &Variant) -> Option<u8> {
    let mut shorts = |parts: &[i16]| out.extend(parts.iter().flat_map(|n| n.to_le_bytes()));
    Some(match variant {
        Variant::Vector2int16(v) => {
            shorts(&[v.x, v.y]);
            VECTOR2INT16
        }
        Variant::Vector3int16(v) => {
            shorts(&whole(v));
            VECTOR3INT16
        }
        Variant::Region3int16(region) => {
            shorts(&whole(&region.min));
            shorts(&whole(&region.max));
            REGION3INT16
        }
        Variant::Ray(ray) => {
            put_floats(out, &vector(&ray.origin));
            put_floats(out, &vector(&ray.direction));
            RAY
        }
        Variant::Region3(region) => {
            put_floats(out, &vector(&region.min));
            put_floats(out, &vector(&region.max));
            REGION3
        }
        Variant::Axes(axes) => {
            out.extend(u32::from(axes.bits()).to_le_bytes());
            AXES
        }
        Variant::Faces(faces) => {
            out.extend(u32::from(faces.bits()).to_le_bytes());
            FACES
        }
        Variant::BrickColor(color) => {
            out.extend((*color as u32).to_le_bytes());
            BRICK_COLOR
        }
        Variant::SecurityCapabilities(held) => {
            out.extend(held.bits().to_le_bytes());
            CAPABILITIES
        }
        _ => return None,
    })
}

/// The value after its type byte, and what comes after it.
pub fn read(kind: u8, bytes: &[u8]) -> Result<(Value, &[u8]), Fault> {
    if !is_known(kind) {
        return Err(Fault::Unknown);
    }
    let own = own_length(kind, bytes);
    let long = own.or_else(|| length(kind, bytes)).ok_or(Fault::Short)?;
    let (value, rest) = bytes.split_at_checked(long).ok_or(Fault::Short)?;
    let value = match own {
        Some(_) => read_own(kind, value),
        None => read_leaf(kind, value),
    };
    Ok((value.ok_or(Fault::Unknown)?, rest))
}

fn read_own(kind: u8, bytes: &[u8]) -> Option<Value> {
    let mut fields = Fields(bytes);
    let mut whole = || {
        Some(Vector3int16::new(
            fields.i16()?,
            fields.i16()?,
            fields.i16()?,
        ))
    };
    let variant = match kind {
        VECTOR3INT16 => Variant::Vector3int16(whole()?),
        REGION3INT16 => Variant::Region3int16(Region3int16::new(whole()?, whole()?)),
        VECTOR2INT16 => Variant::Vector2int16(Vector2int16::new(fields.i16()?, fields.i16()?)),
        RAY | REGION3 => {
            let mut corner = || fields.floats().map(|[x, y, z]| Vector3::new(x, y, z));
            let (first, second) = (corner()?, corner()?);
            match kind {
                RAY => Variant::Ray(Ray::new(first, second)),
                _ => Variant::Region3(Region3::new(first, second)),
            }
        }
        AXES => Variant::Axes(Axes::from_bits(fields.take::<4>()?[0])?),
        FACES => Variant::Faces(Faces::from_bits(fields.take::<4>()?[0])?),
        CAPABILITIES => Variant::SecurityCapabilities(SecurityCapabilities::from_bits(
            u64::from_le_bytes(fields.take()?),
        )),
        NUMBER_POINT => {
            let [envelope, time, value] = fields.floats()?;
            return Some(Value::NumberSequenceKeypoint(NumberSequenceKeypoint {
                time,
                value,
                envelope,
            }));
        }
        COLOR_POINT => {
            let [_, time, r, g, b] = fields.floats()?;
            return Some(Value::ColorSequenceKeypoint(ColorSequenceKeypoint {
                time,
                color: [r, g, b],
            }));
        }
        PHYSICAL => {
            if fields.take::<1>()? == [0] {
                return Some(Value::PhysicalProperties(None));
            }
            let [density, friction, elasticity, friction_weight, elasticity_weight, acoustic_absorption] =
                fields.floats()?;
            return Some(Value::PhysicalProperties(Some(CustomPhysicalProperties {
                density,
                friction,
                elasticity,
                friction_weight,
                elasticity_weight,
                acoustic_absorption,
            })));
        }
        _ => return None,
    };
    Some(opaque(&variant))
}

/// The value of a `BrickColor`'s number.
pub(crate) fn brick_color(bytes: &[u8]) -> Option<Value> {
    let number = u32::from_le_bytes(Fields(bytes).take()?);
    let color = BrickColor::from_number(u16::try_from(number).ok()?)?;
    Some(opaque(&Variant::BrickColor(color)))
}
