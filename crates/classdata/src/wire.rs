//! The bytes of a value the core does not decode, for sending it from a game server
//! to a client. Each side's tree holds such a value as the `rbx_types` value inside a
//! `Value::Other`; see [`opaque`](crate::opaque).
//!
//! The type name crosses beside the bytes, so the bytes hold the fields alone,
//! little-endian. [`ENCODED`] lists the types written; any other is turned down.

use placewright_core::tags::Tags;
use placewright_core::value::{OtherValue, UDim, UDim2};
use placewright_core::Value;
use rbx_types::{
    AssetContentMap, Attributes, Axes, BinaryString, BrickColor, CFrame, Enum, Faces,
    MaterialColors, Matrix3, Ray, Region3, Region3int16, SecurityCapabilities, SharedString,
    UniqueId, Variant, Vector2int16, Vector3, Vector3int16,
};

use crate::convert::{opaque, other_variant, tag_bytes, tags_in, v3};
use crate::records::Record;

/// The type names [`encode_other`] writes and [`decode_other`] reads.
pub const ENCODED: [&str; 24] = [
    "AssetContentMap",
    "Attributes",
    "Axes",
    "BinaryString",
    "Bool",
    "BrickColor",
    "Enum",
    "Faces",
    "Float32",
    "Float64",
    "Int32",
    "Int64",
    "MaterialColors",
    "OptionalCFrame",
    "Ray",
    "Region3",
    "Region3int16",
    "SecurityCapabilities",
    "SharedString",
    "String",
    "Tags",
    "UniqueId",
    "Vector2int16",
    "Vector3int16",
];

pub(crate) fn floats(out: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

/// The bytes of a `UDim`.
pub(crate) fn udim(out: &mut Vec<u8>, side: UDim) {
    floats(out, &[side.scale]);
    out.extend(side.offset.to_le_bytes());
}

/// The bytes of a `UDim2`.
pub(crate) fn udim2(out: &mut Vec<u8>, area: UDim2) {
    udim(out, area.x);
    udim(out, area.y);
}

/// The bytes of a `Path2DControlPoint`, which [`Fields::point`] reads.
pub(crate) fn point(out: &mut Vec<u8>, areas: &[UDim2; 3]) {
    for area in areas {
        udim2(out, *area);
    }
}

fn shorts(out: &mut Vec<u8>, values: &[i16]) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

/// The bytes of a value the core does not decode, or `None` for one that is neither a
/// [`Record`], nor [`Tags`], nor an `rbx_types` value of a type in [`ENCODED`].
pub fn encode_other(value: &OtherValue) -> Option<Vec<u8>> {
    if let Some(record) = value.payload::<Record>() {
        return record.encode();
    }
    if let Some(tags) = value.payload::<Tags>() {
        return Some(tag_bytes(tags));
    }
    let mut out = Vec::new();
    match other_variant(value)? {
        Variant::AssetContentMap(map) => {
            match map.bundle_asset_id() {
                Some(id) => {
                    out.push(1);
                    out.extend(id.to_le_bytes());
                }
                None => out.push(0),
            }
            out.extend(u32::try_from(map.len()).ok()?.to_le_bytes());
            for (key, bytes) in map.iter() {
                for part in [key.as_bytes(), bytes.as_ref()] {
                    out.extend(u32::try_from(part.len()).ok()?.to_le_bytes());
                    out.extend_from_slice(part);
                }
            }
        }
        Variant::Attributes(attributes) => attributes.to_writer(&mut out).ok()?,
        Variant::Axes(axes) => out.push(axes.bits()),
        Variant::BinaryString(bytes) => out.extend_from_slice(bytes.as_ref()),
        Variant::Bool(flag) => out.push(u8::from(*flag)),
        Variant::BrickColor(colour) => out.extend((*colour as u16).to_le_bytes()),
        Variant::Enum(item) => out.extend(item.to_u32().to_le_bytes()),
        Variant::Faces(faces) => out.push(faces.bits()),
        Variant::Float32(number) => out.extend(number.to_le_bytes()),
        Variant::Float64(number) => out.extend(number.to_le_bytes()),
        Variant::Int32(number) => out.extend(number.to_le_bytes()),
        Variant::Int64(number) => out.extend(number.to_le_bytes()),
        Variant::MaterialColors(colours) => out = colours.encode(),
        Variant::OptionalCFrame(cframe) => {
            if let Some(cframe) = cframe {
                floats(&mut out, &v3(cframe.position));
                for row in [
                    cframe.orientation.x,
                    cframe.orientation.y,
                    cframe.orientation.z,
                ] {
                    floats(&mut out, &v3(row));
                }
            }
        }
        Variant::Ray(ray) => {
            floats(&mut out, &v3(ray.origin));
            floats(&mut out, &v3(ray.direction));
        }
        Variant::Region3(region) => {
            floats(&mut out, &v3(region.min));
            floats(&mut out, &v3(region.max));
        }
        Variant::Region3int16(region) => {
            let (min, max) = (region.min, region.max);
            shorts(&mut out, &[min.x, min.y, min.z, max.x, max.y, max.z]);
        }
        Variant::SecurityCapabilities(capabilities) => {
            out.extend(capabilities.bits().to_le_bytes());
        }
        Variant::SharedString(shared) => out.extend_from_slice(shared.data()),
        Variant::String(text) => out.extend_from_slice(text.as_bytes()),
        Variant::UniqueId(id) => {
            out.extend(id.index().to_le_bytes());
            out.extend(id.time().to_le_bytes());
            out.extend(id.random().to_le_bytes());
        }
        Variant::Vector2int16(vector) => shorts(&mut out, &[vector.x, vector.y]),
        Variant::Vector3int16(vector) => shorts(&mut out, &[vector.x, vector.y, vector.z]),
        _ => return None,
    }
    Some(out)
}

/// Reads fixed-size fields off the front of the bytes.
pub(crate) struct Fields<'a>(pub(crate) &'a [u8]);

impl Fields<'_> {
    pub(crate) fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    pub(crate) fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for value in &mut out {
            *value = self.f32()?;
        }
        Some(out)
    }

    fn udim(&mut self) -> Option<UDim> {
        let [scale] = self.floats()?;
        let offset = i32::from_le_bytes(self.take()?);
        Some(UDim { scale, offset })
    }

    /// A `Path2DControlPoint`: its position and its two tangents.
    pub(crate) fn point(&mut self) -> Option<[UDim2; 3]> {
        let mut areas = [UDim2::default(); 3];
        for side in areas.iter_mut().flat_map(|area| [&mut area.x, &mut area.y]) {
            *side = self.udim()?;
        }
        Some(areas)
    }

    /// Bytes with their length, a `u32`, before them.
    fn bytes(&mut self) -> Option<&[u8]> {
        let len = u32::from_le_bytes(self.take()?) as usize;
        let (head, rest) = (self.0.get(..len)?, self.0.get(len..)?);
        self.0 = rest;
        Some(head)
    }

    fn f32(&mut self) -> Option<f32> {
        self.take().map(f32::from_le_bytes)
    }

    pub(crate) fn i16(&mut self) -> Option<i16> {
        self.take().map(i16::from_le_bytes)
    }

    fn v3(&mut self) -> Option<Vector3> {
        Some(Vector3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn v3i16(&mut self) -> Option<Vector3int16> {
        Some(Vector3int16::new(self.i16()?, self.i16()?, self.i16()?))
    }
}

/// An asset content map as [`encode_other`] writes it: whether it has a bundle and
/// its id, then a count of entries, each a key and its bytes, each with its length.
fn asset_content_map(fields: &mut Fields<'_>) -> Option<AssetContentMap> {
    let mut map = AssetContentMap::new();
    if fields.take::<1>()?[0] != 0 {
        map.set_bundle_asset_id(Some(i64::from_le_bytes(fields.take()?)));
    }
    let count = u32::from_le_bytes(fields.take()?);
    for _ in 0..count {
        let key = String::from_utf8(fields.bytes()?.to_vec()).ok()?;
        let bytes = fields.bytes()?;
        map.insert(key, BinaryString::from(bytes));
    }
    fields.0.is_empty().then_some(map)
}

/// The value of that type name from the bytes [`encode_other`] wrote: a
/// `Value::Other` holding the same `rbx_types` value or [`Record`]. `None` for any
/// other type or for bytes that do not fit it.
pub fn decode_other(type_name: &str, bytes: &[u8]) -> Option<Value> {
    if let Some(record) = Record::decode(type_name, bytes) {
        return Some(record.into());
    }
    let mut fields = Fields(bytes);
    let variant = match type_name {
        "AssetContentMap" => Variant::AssetContentMap(asset_content_map(&mut fields)?),
        "Attributes" => Variant::Attributes(Attributes::from_reader(bytes).ok()?),
        "Axes" => Variant::Axes(Axes::from_bits(fields.take::<1>()?[0])?),
        "BinaryString" => Variant::BinaryString(BinaryString::from(bytes)),
        "Bool" => Variant::Bool(fields.take::<1>()?[0] != 0),
        "BrickColor" => {
            Variant::BrickColor(BrickColor::from_number(u16::from_le_bytes(fields.take()?))?)
        }
        "Enum" => Variant::Enum(Enum::from_u32(u32::from_le_bytes(fields.take()?))),
        "Faces" => Variant::Faces(Faces::from_bits(fields.take::<1>()?[0])?),
        "Float32" => Variant::Float32(fields.f32()?),
        "Float64" => Variant::Float64(f64::from_le_bytes(fields.take()?)),
        "Int32" => Variant::Int32(i32::from_le_bytes(fields.take()?)),
        "Int64" => Variant::Int64(i64::from_le_bytes(fields.take()?)),
        "MaterialColors" => Variant::MaterialColors(MaterialColors::decode(bytes).ok()?),
        "OptionalCFrame" => Variant::OptionalCFrame(if bytes.is_empty() {
            None
        } else {
            let position = fields.v3()?;
            let orientation = Matrix3::new(fields.v3()?, fields.v3()?, fields.v3()?);
            Some(CFrame::new(position, orientation))
        }),
        "Ray" => Variant::Ray(Ray::new(fields.v3()?, fields.v3()?)),
        "Region3" => Variant::Region3(Region3::new(fields.v3()?, fields.v3()?)),
        "Region3int16" => {
            Variant::Region3int16(Region3int16::new(fields.v3i16()?, fields.v3i16()?))
        }
        "SecurityCapabilities" => Variant::SecurityCapabilities(SecurityCapabilities::from_bits(
            u64::from_le_bytes(fields.take()?),
        )),
        "SharedString" => Variant::SharedString(SharedString::new(bytes.to_vec())),
        "String" => Variant::String(String::from_utf8(bytes.to_vec()).ok()?),
        "Tags" => return Some(tags_in(bytes)),
        "UniqueId" => Variant::UniqueId(UniqueId::new(
            u32::from_le_bytes(fields.take()?),
            u32::from_le_bytes(fields.take()?),
            i64::from_le_bytes(fields.take()?),
        )),
        "Vector2int16" => Variant::Vector2int16(Vector2int16::new(fields.i16()?, fields.i16()?)),
        "Vector3int16" => Variant::Vector3int16(fields.v3i16()?),
        _ => return None,
    };
    Some(opaque(&variant))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_asset_content_map_crosses_whole() {
        let mut map = AssetContentMap::new();
        let empty = opaque(&Variant::AssetContentMap(map.clone()));
        map.set_bundle_asset_id(Some(12));
        map.insert("voxels".to_owned(), BinaryString::from(vec![1u8, 2, 3]));
        map.insert("more".to_owned(), BinaryString::from(Vec::new()));
        let full = opaque(&Variant::AssetContentMap(map));
        for value in [empty, full] {
            let Value::Other(other) = &value else {
                unreachable!()
            };
            let bytes = encode_other(other).unwrap();
            let back = decode_other("AssetContentMap", &bytes).unwrap();
            let Value::Other(back) = back else {
                unreachable!()
            };
            assert_eq!(other_variant(&back), other_variant(other));
            assert!(decode_other("AssetContentMap", &bytes[..bytes.len() - 1]).is_none());
        }
    }
}
