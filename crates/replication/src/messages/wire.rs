//! The wire form of a [`Value`].
//!
//! Every value is one tag byte and then its fields, little-endian. An instance
//! reference crosses as a [`NetId`], because an `InstanceId` means something inside one
//! `DataModel` only. A value of a type the core does not decode crosses as its type
//! name and the bytes the host's coder made of it; with no coder, or one that turns
//! the value down, it cannot cross.

use std::rc::Rc;

use placewright_core::value::{
    CFrame, ColorSequenceKeypoint, CustomPhysicalProperties, EnumValue, Font, FontStyle,
    NumberRange, NumberSequenceKeypoint, OtherValue, Rect, UDim, UDim2,
};
use placewright_core::{made, Value};
use placewright_transport::{FrameError, Reader, Writer};

/// Names one instance on the wire. The game server gives them out; a client keeps the
/// instance it made for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetId(pub u64);

/// A value as it crosses.
#[derive(Clone, Debug, PartialEq)]
pub enum WireValue {
    /// Any value but an instance reference or one the core does not decode.
    Plain(Value),
    /// A reference to an instance, or to none.
    Instance(Option<NetId>),
    /// A value the core does not decode, as the host's coder wrote it.
    Other {
        /// The value's type name.
        type_name: Rc<str>,
        /// The coder's bytes.
        bytes: Rc<[u8]>,
    },
}

/// Turns a value the core does not decode into bytes, or turns it down. The host
/// gives one to the sending end; whoever made the value knows what is in it.
pub type EncodeOther = fn(&OtherValue) -> Option<Vec<u8>>;

/// Makes the value of that type name from the bytes an [`EncodeOther`] wrote, or
/// turns them down. The host gives one to the receiving end.
pub type DecodeOther = fn(&str, &[u8]) -> Option<Value>;

const NIL: u8 = 0;
const BOOL: u8 = 1;
const INT: u8 = 2;
const NUMBER: u8 = 3;
const STRING: u8 = 4;
const BYTES: u8 = 5;
const VECTOR2: u8 = 6;
const VECTOR3: u8 = 7;
const CFRAME: u8 = 8;
const COLOR3: u8 = 9;
const ENUM: u8 = 10;
const INSTANCE: u8 = 11;
const UDIM: u8 = 12;
const UDIM2: u8 = 13;
const NUMBER_RANGE: u8 = 14;
const RECT: u8 = 15;
const NUMBER_SEQUENCE: u8 = 16;
const COLOR_SEQUENCE: u8 = 17;
const CONTENT: u8 = 18;
const FONT: u8 = 19;
const PHYSICAL_PROPERTIES: u8 = 20;
const OTHER: u8 = 21;
const NUMBER_KEYPOINT: u8 = 22;
const COLOR_KEYPOINT: u8 = 23;

/// The most keypoints a sequence may claim, so a damaged count allocates little.
const MAX_KEYPOINTS: usize = 4096;

impl WireValue {
    /// The wire form of a value. `net` gives the wire name of an instance, or `None`
    /// for one the other end does not have, which then crosses as a reference to
    /// none. `other` writes a value the core does not decode. Gives `None` for a
    /// value that cannot cross.
    pub fn from_value(
        value: &Value,
        net: impl FnOnce(placewright_core::InstanceId) -> Option<NetId>,
        other: Option<EncodeOther>,
    ) -> Option<WireValue> {
        match value {
            Value::Other(opaque) => Some(WireValue::Other {
                type_name: opaque.type_name().clone(),
                bytes: other?(opaque)?.into(),
            }),
            Value::Instance(target) => Some(WireValue::Instance(target.and_then(net))),
            // No property holds one, and a remote passes none.
            Value::TweenInfo(_) => None,
            // A mesh or an image a script works on stays where it is, as on Roblox.
            Value::Content(Some(name)) if made::is_object(name) => {
                Some(WireValue::Plain(Value::Content(None)))
            }
            plain => Some(WireValue::Plain(plain.clone())),
        }
    }

    /// The value for a tree. `local` gives the instance a wire name stands for; a
    /// name it does not know becomes a reference to none. `other` reads a value the
    /// core does not decode. Gives `None` for one that nothing here can read.
    pub fn into_value(
        self,
        local: impl FnOnce(NetId) -> Option<placewright_core::InstanceId>,
        other: Option<DecodeOther>,
    ) -> Option<Value> {
        match self {
            WireValue::Plain(value) => Some(value),
            WireValue::Instance(target) => Some(Value::Instance(target.and_then(local))),
            WireValue::Other { type_name, bytes } => other?(&type_name, &bytes),
        }
    }
}

pub(crate) fn floats<const N: usize>(out: &mut Writer, values: &[f32; N]) {
    for value in values {
        out.f32(*value);
    }
}

pub(crate) fn read_floats<const N: usize>(
    payload: &mut Reader<'_>,
) -> Result<[f32; N], FrameError> {
    let mut values = [0.0; N];
    for value in &mut values {
        *value = payload.f32()?;
    }
    Ok(values)
}

/// Writes a frame: its position, then its rotation row by row.
pub fn write_cframe(out: &mut Writer, cframe: &CFrame) {
    floats(out, &cframe.position);
    for row in &cframe.rotation {
        floats(out, row);
    }
}

/// Reads a frame written by [`write_cframe`].
pub fn read_cframe(payload: &mut Reader<'_>) -> Result<CFrame, FrameError> {
    Ok(CFrame {
        position: read_floats(payload)?,
        rotation: [
            read_floats(payload)?,
            read_floats(payload)?,
            read_floats(payload)?,
        ],
    })
}

fn write_udim(out: &mut Writer, udim: &UDim) {
    out.f32(udim.scale);
    out.u32(udim.offset as u32);
}

fn read_udim(payload: &mut Reader<'_>) -> Result<UDim, FrameError> {
    Ok(UDim {
        scale: payload.f32()?,
        offset: payload.u32()? as i32,
    })
}

/// How many items a list in a message holds, refused above `most`.
pub(crate) fn count(
    payload: &mut Reader<'_>,
    most: usize,
    what: &str,
) -> Result<usize, FrameError> {
    let count = payload.u32()? as usize;
    if count > most {
        return Err(FrameError::Payload(format!("{count} {what} in a message")));
    }
    Ok(count)
}

/// Writes a value. An [`WireValue::Plain`] holding a value that cannot cross is
/// written as nil; [`WireValue::from_value`] never makes one.
pub fn write_value(out: &mut Writer, value: &WireValue) {
    let plain = match value {
        WireValue::Instance(target) => {
            out.u8(INSTANCE);
            out.u8(u8::from(target.is_some()));
            if let Some(id) = target {
                out.u64(id.0);
            }
            return;
        }
        WireValue::Other { type_name, bytes } => {
            out.u8(OTHER);
            out.str(type_name);
            out.bytes(bytes);
            return;
        }
        WireValue::Plain(plain) => plain,
    };
    match plain {
        Value::Nil | Value::Instance(_) | Value::TweenInfo(_) | Value::Other(_) => out.u8(NIL),
        Value::NumberSequenceKeypoint(point) => {
            out.u8(NUMBER_KEYPOINT);
            floats(out, &[point.time, point.value, point.envelope]);
        }
        Value::ColorSequenceKeypoint(point) => {
            out.u8(COLOR_KEYPOINT);
            out.f32(point.time);
            floats(out, &point.color);
        }
        Value::Bool(flag) => {
            out.u8(BOOL);
            out.u8(u8::from(*flag));
        }
        Value::Int(number) => {
            out.u8(INT);
            out.u64(*number as u64);
        }
        Value::Number(number) => {
            out.u8(NUMBER);
            out.f64(*number);
        }
        Value::String(text) => {
            out.u8(STRING);
            out.str(text);
        }
        Value::Bytes(bytes) => {
            out.u8(BYTES);
            out.bytes(bytes);
        }
        Value::Vector2(vector) => {
            out.u8(VECTOR2);
            floats(out, vector);
        }
        Value::Vector3(vector) => {
            out.u8(VECTOR3);
            floats(out, vector);
        }
        Value::CFrame(cframe) => {
            out.u8(CFRAME);
            write_cframe(out, cframe);
        }
        Value::Color3(colour) => {
            out.u8(COLOR3);
            floats(out, colour);
        }
        Value::Enum(item) => {
            out.u8(ENUM);
            out.str(&item.enum_name);
            out.u32(item.value);
        }
        Value::UDim(udim) => {
            out.u8(UDIM);
            write_udim(out, udim);
        }
        Value::UDim2(udim) => {
            out.u8(UDIM2);
            write_udim(out, &udim.x);
            write_udim(out, &udim.y);
        }
        Value::NumberRange(range) => {
            out.u8(NUMBER_RANGE);
            floats(out, &[range.min, range.max]);
        }
        Value::Rect(rect) => {
            out.u8(RECT);
            floats(out, &rect.min);
            floats(out, &rect.max);
        }
        Value::NumberSequence(points) => {
            out.u8(NUMBER_SEQUENCE);
            out.u32(points.len() as u32);
            for point in points.iter() {
                floats(out, &[point.time, point.value, point.envelope]);
            }
        }
        Value::ColorSequence(points) => {
            out.u8(COLOR_SEQUENCE);
            out.u32(points.len() as u32);
            for point in points.iter() {
                out.f32(point.time);
                floats(out, &point.color);
            }
        }
        Value::Content(uri) => {
            out.u8(CONTENT);
            out.u8(u8::from(uri.is_some()));
            if let Some(uri) = uri {
                out.str(uri);
            }
        }
        Value::Font(font) => {
            out.u8(FONT);
            out.str(&font.family);
            out.u32(u32::from(font.weight));
            out.u8(match font.style {
                FontStyle::Normal => 0,
                FontStyle::Italic => 1,
            });
        }
        Value::PhysicalProperties(custom) => {
            out.u8(PHYSICAL_PROPERTIES);
            out.u8(u8::from(custom.is_some()));
            if let Some(custom) = custom {
                floats(
                    out,
                    &[
                        custom.density,
                        custom.friction,
                        custom.elasticity,
                        custom.friction_weight,
                        custom.elasticity_weight,
                        custom.acoustic_absorption,
                    ],
                );
            }
        }
    }
}

fn flag(payload: &mut Reader<'_>) -> Result<bool, FrameError> {
    match payload.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(FrameError::Payload(format!("a flag of {other}"))),
    }
}

/// Reads a value written by [`write_value`].
pub fn read_value(payload: &mut Reader<'_>) -> Result<WireValue, FrameError> {
    let plain = match payload.u8()? {
        INSTANCE => {
            let target = if flag(payload)? {
                Some(NetId(payload.u64()?))
            } else {
                None
            };
            return Ok(WireValue::Instance(target));
        }
        OTHER => {
            return Ok(WireValue::Other {
                type_name: Rc::from(payload.str()?),
                bytes: Rc::from(payload.bytes()?),
            });
        }
        NIL => Value::Nil,
        BOOL => Value::Bool(flag(payload)?),
        NUMBER_KEYPOINT => {
            let [time, value, envelope] = read_floats(payload)?;
            Value::NumberSequenceKeypoint(NumberSequenceKeypoint {
                time,
                value,
                envelope,
            })
        }
        COLOR_KEYPOINT => Value::ColorSequenceKeypoint(ColorSequenceKeypoint {
            time: payload.f32()?,
            color: read_floats(payload)?,
        }),
        INT => Value::Int(payload.u64()? as i64),
        NUMBER => Value::Number(payload.f64()?),
        STRING => Value::String(Rc::from(payload.str()?)),
        BYTES => Value::Bytes(Rc::from(payload.bytes()?)),
        VECTOR2 => Value::Vector2(read_floats(payload)?),
        VECTOR3 => Value::Vector3(read_floats(payload)?),
        CFRAME => Value::CFrame(read_cframe(payload)?),
        COLOR3 => Value::Color3(read_floats(payload)?),
        ENUM => Value::Enum(EnumValue {
            enum_name: Rc::from(payload.str()?),
            value: payload.u32()?,
        }),
        UDIM => Value::UDim(read_udim(payload)?),
        UDIM2 => Value::UDim2(UDim2 {
            x: read_udim(payload)?,
            y: read_udim(payload)?,
        }),
        NUMBER_RANGE => {
            let [min, max] = read_floats(payload)?;
            Value::NumberRange(NumberRange { min, max })
        }
        RECT => Value::Rect(Rect {
            min: read_floats(payload)?,
            max: read_floats(payload)?,
        }),
        NUMBER_SEQUENCE => {
            let mut points = Vec::new();
            for _ in 0..count(payload, MAX_KEYPOINTS, "keypoints")? {
                let [time, value, envelope] = read_floats(payload)?;
                points.push(NumberSequenceKeypoint {
                    time,
                    value,
                    envelope,
                });
            }
            Value::NumberSequence(Rc::from(points))
        }
        COLOR_SEQUENCE => {
            let mut points = Vec::new();
            for _ in 0..count(payload, MAX_KEYPOINTS, "keypoints")? {
                points.push(ColorSequenceKeypoint {
                    time: payload.f32()?,
                    color: read_floats(payload)?,
                });
            }
            Value::ColorSequence(Rc::from(points))
        }
        CONTENT => Value::Content(if flag(payload)? {
            Some(Rc::from(payload.str()?))
        } else {
            None
        }),
        FONT => Value::Font(Font {
            family: Rc::from(payload.str()?),
            weight: u16::try_from(payload.u32()?)
                .map_err(|_| FrameError::Payload("a font weight out of range".into()))?,
            style: match payload.u8()? {
                0 => FontStyle::Normal,
                1 => FontStyle::Italic,
                other => return Err(FrameError::Payload(format!("a font style of {other}"))),
            },
        }),
        PHYSICAL_PROPERTIES => Value::PhysicalProperties(if flag(payload)? {
            let [density, friction, elasticity, friction_weight, elasticity_weight, absorption] =
                read_floats(payload)?;
            Some(CustomPhysicalProperties {
                density,
                friction,
                elasticity,
                friction_weight,
                elasticity_weight,
                acoustic_absorption: absorption,
            })
        } else {
            None
        }),
        other => return Err(FrameError::Payload(format!("a value of type {other}"))),
    };
    Ok(WireValue::Plain(plain))
}
