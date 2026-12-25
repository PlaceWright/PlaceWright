//! The named values some properties keep as bytes: the attributes of an instance, the
//! values and the transitions of a `StyleRule` and the conditions of a `StyleQuery`.
//!
//! Each is a count, then for each value its name, a byte for its type and its bytes, all
//! little-endian. The types and their bytes are those of attributes, which are publicly
//! described, and two more: the point of a `Path2D`, and a `TweenInfo`. The layout was
//! seen in what Studio saves: see the design's `gui.md`.

use std::rc::Rc;

use placewright_core::easing::{EasingDirection, EasingStyle};
use placewright_core::tween::TweenInfo;
use placewright_core::value::{CFrame, FontStyle, UDim, UDim2};
use placewright_core::Value;
use rbx_types::{Attributes, Variant};

use crate::wire::Fields;
use crate::{attributes_of, opaque, Record};

/// The property that holds the attributes `rbx_types` has no type for, laid out as the
/// file has them.
pub const MORE_ATTRIBUTES: &str = "AttributesMore";

/// The type byte of a `Path2DControlPoint`, and the bytes after it.
const POINT: u8 = 0x23;
const POINT_BYTES: usize = 48;

/// The type byte of a `TweenInfo`, and the bytes after it.
const TWEEN: u8 = 0x24;
const TWEEN_BYTES: usize = 21;

/// What a transitions blob starts with.
const TRANSITIONS_VERSION: u16 = 2;

/// How many bytes a value of a type takes. None for a type not known.
pub(crate) fn length(kind: u8, rest: &[u8]) -> Option<usize> {
    let word = |at: usize| {
        let bytes = rest.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    };
    let text = |at: usize| word(at)?.checked_add(4);
    Some(match kind {
        0x02 => text(0)?,
        0x03 => 1,
        0x04 | 0x05 | 0x0E => 4,
        0x06 | 0x09 | 0x10 | 0x1B => 8,
        0x0A | 0x1C => 16,
        0x0F | 0x11 => 12,
        0x14 if *rest.get(12)? == 0 => 49,
        0x14 => 13,
        0x15 => text(0)?.checked_add(4)?,
        0x17 => word(0)?.checked_mul(12)?.checked_add(4)?,
        0x19 => word(0)?.checked_mul(20)?.checked_add(4)?,
        0x21 => {
            let family = text(3)?.checked_add(3)?;
            text(family)?.checked_add(family)?
        }
        POINT => POINT_BYTES,
        TWEEN => TWEEN_BYTES,
        _ => return None,
    })
}

/// One value as it stands in the bytes: its name, its type and its bytes.
type Entry<'a> = (&'a str, u8, &'a [u8]);

/// The values after a count. None if anything in them is not known or the bytes do not
/// end where the last does.
fn entries(bytes: &[u8]) -> Option<Vec<Entry<'_>>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let (count, mut rest) = bytes.split_first_chunk::<4>()?;
    let mut found = Vec::new();
    for _ in 0..u32::from_le_bytes(*count) {
        let (long, after) = rest.split_first_chunk::<4>()?;
        let (name, after) = after.split_at_checked(u32::from_le_bytes(*long) as usize)?;
        let (kind, after) = after.split_first()?;
        let (value, after) = after.split_at_checked(length(*kind, after)?)?;
        found.push((std::str::from_utf8(name).ok()?, *kind, value));
        rest = after;
    }
    rest.is_empty().then_some(found)
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    out.extend((text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn put_entry(out: &mut Vec<u8>, (name, kind, value): Entry<'_>) {
    put_text(out, name);
    out.push(kind);
    out.extend_from_slice(value);
}

fn gather(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut out = (entries.len() as u32).to_le_bytes().to_vec();
    for entry in entries {
        put_entry(&mut out, *entry);
    }
    out
}

fn is_new(entry: &Entry<'_>) -> bool {
    matches!(entry.1, POINT | TWEEN)
}

/// The point of a `Path2D` or the `TweenInfo` that is these bytes.
fn new_value(kind: u8, bytes: &[u8]) -> Option<Value> {
    let mut fields = Fields(bytes);
    if kind == POINT {
        return Some(read_point(bytes)?.into());
    }
    let [time, delay] = fields.floats()?;
    let mut word = || Some(u32::from_le_bytes(fields.take()?));
    let (repeats, style, direction) = (word()?, word()?, word()?);
    Some(Value::TweenInfo(TweenInfo {
        time: f64::from(time),
        delay: f64::from(delay),
        repeat_count: repeats as i32,
        style: EasingStyle::from_number(style)?,
        direction: EasingDirection::from_number(direction)?,
        reverses: fields.take::<1>()?[0] != 0,
    }))
}

fn read_point(bytes: &[u8]) -> Option<Record> {
    let mut fields = Fields(bytes);
    let mut points = [UDim2::default(); 3];
    for axis in points.iter_mut().flat_map(|p| [&mut p.x, &mut p.y]) {
        let [scale] = fields.floats()?;
        let offset = i32::from_le_bytes(fields.take()?);
        *axis = UDim { scale, offset };
    }
    Some(Record::Path2DControlPoint(points))
}

pub(crate) fn put_floats(out: &mut Vec<u8>, values: &[f32]) {
    out.extend(values.iter().flat_map(|value| value.to_le_bytes()));
}

fn put_udim(out: &mut Vec<u8>, side: UDim) {
    put_floats(out, &[side.scale]);
    out.extend(side.offset.to_le_bytes());
}

/// A value's type byte and its bytes. None for a value none of these properties hold.
pub(crate) fn write_value(value: &Value) -> Option<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let kind = match value {
        Value::String(text) => {
            put_text(&mut out, text);
            0x02
        }
        Value::Bytes(bytes) => {
            out.extend((bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(bytes);
            0x02
        }
        Value::Bool(flag) => {
            out.push(u8::from(*flag));
            0x03
        }
        Value::Int(number) => {
            out.extend((*number as f64).to_le_bytes());
            0x06
        }
        Value::Number(number) => {
            out.extend(number.to_le_bytes());
            0x06
        }
        Value::UDim(side) => {
            put_udim(&mut out, *side);
            0x09
        }
        Value::UDim2(area) => {
            put_udim(&mut out, area.x);
            put_udim(&mut out, area.y);
            0x0A
        }
        Value::Color3(colour) => {
            put_floats(&mut out, colour);
            0x0F
        }
        Value::Vector2(pair) => {
            put_floats(&mut out, pair);
            0x10
        }
        Value::Vector3(three) => {
            put_floats(&mut out, three);
            0x11
        }
        Value::CFrame(frame) => {
            put_floats(&mut out, &frame.position);
            // The number of a turn that needs no matrix; 2 is no turn.
            if frame.rotation == CFrame::IDENTITY.rotation {
                out.push(2);
            } else {
                out.push(0);
                put_floats(&mut out, frame.rotation.as_flattened());
            }
            0x14
        }
        Value::Enum(item) => {
            put_text(&mut out, &item.enum_name);
            out.extend(item.value.to_le_bytes());
            0x15
        }
        Value::NumberSequence(points) => {
            out.extend((points.len() as u32).to_le_bytes());
            for point in points.iter() {
                put_floats(&mut out, &[point.envelope, point.time, point.value]);
            }
            0x17
        }
        Value::ColorSequence(points) => {
            out.extend((points.len() as u32).to_le_bytes());
            for point in points.iter() {
                put_floats(&mut out, &[0.0, point.time]);
                put_floats(&mut out, &point.color);
            }
            0x19
        }
        Value::NumberRange(range) => {
            put_floats(&mut out, &[range.min, range.max]);
            0x1B
        }
        Value::Rect(rect) => {
            put_floats(&mut out, &rect.min);
            put_floats(&mut out, &rect.max);
            0x1C
        }
        Value::Font(font) => {
            out.extend(font.weight.to_le_bytes());
            out.push(u8::from(font.style == FontStyle::Italic));
            put_text(&mut out, &font.family);
            put_text(&mut out, "");
            0x21
        }
        Value::TweenInfo(info) => {
            put_floats(&mut out, &[info.time as f32, info.delay as f32]);
            out.extend(info.repeat_count.to_le_bytes());
            out.extend(info.style.number().to_le_bytes());
            out.extend(info.direction.number().to_le_bytes());
            out.push(u8::from(info.reverses));
            TWEEN
        }
        value => match Record::of(value)? {
            Record::Path2DControlPoint(points) => {
                for area in points {
                    put_udim(&mut out, area.x);
                    put_udim(&mut out, area.y);
                }
                POINT
            }
            _ => return None,
        },
    };
    Some((kind, out))
}

/// The value of one of these types that is these bytes.
pub(crate) fn read_leaf(kind: u8, bytes: &[u8]) -> Option<Value> {
    match kind {
        POINT | TWEEN => new_value(kind, bytes),
        0x0E => crate::serialized::brick_color(bytes),
        _ => {
            let one = Attributes::from_reader(gather(&[("v", kind, bytes)]).as_slice()).ok()?;
            let mut held = attributes_of(&opaque(&Variant::Attributes(one)));
            held.pop().map(|(_, value)| value)
        }
    }
}

/// The named values in the bytes of `StyleQuery.ConditionsSerialize`, or of attributes.
/// None if the bytes hold anything not known.
pub fn read_kept(bytes: &[u8]) -> Option<Vec<(Rc<str>, Value)>> {
    let mut found = Vec::new();
    for entry in entries(bytes)? {
        let (name, kind, value) = entry;
        if is_new(&entry) {
            found.push((name.into(), new_value(kind, value)?));
        } else {
            let one = Attributes::from_reader(gather(&[entry]).as_slice()).ok()?;
            found.extend(attributes_of(&opaque(&Variant::Attributes(one))));
        }
    }
    Some(found)
}

/// The bytes [`read_kept`] reads. A value of a kind none of these properties hold is left
/// out.
pub fn write_kept(values: &[(Rc<str>, Value)]) -> Vec<u8> {
    let written: Vec<(&str, u8, Vec<u8>)> = values
        .iter()
        .filter_map(|(name, value)| write_value(value).map(|(kind, bytes)| (&**name, kind, bytes)))
        .collect();
    let entries: Vec<Entry<'_>> = written
        .iter()
        .map(|(name, kind, bytes)| (*name, *kind, bytes.as_slice()))
        .collect();
    gather(&entries)
}

/// The transitions in the bytes of `StyleRule.PropertyTransitionsSerialize`: for each
/// property's name, `*` for the default, a `TweenInfo` or the token that names one.
pub fn read_transitions(bytes: &[u8]) -> Option<Vec<(Rc<str>, Value)>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let (version, rest) = bytes.split_first_chunk::<2>()?;
    (u16::from_le_bytes(*version) == TRANSITIONS_VERSION).then(|| read_kept(rest))?
}

/// The bytes [`read_transitions`] reads.
pub fn write_transitions(values: &[(Rc<str>, Value)]) -> Vec<u8> {
    let mut out = TRANSITIONS_VERSION.to_le_bytes().to_vec();
    out.extend(write_kept(values));
    out
}

/// The points in the bytes of `Path2D.PropertiesSerialize`: a count, then for each the
/// type byte and the bytes of a `Path2DControlPoint`, with no name.
pub fn read_points(bytes: &[u8]) -> Option<Vec<[UDim2; 3]>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    let count = u32::from_le_bytes(*count) as usize;
    if Some(rest.len()) != count.checked_mul(POINT_BYTES + 1) {
        return None;
    }
    rest.chunks_exact(POINT_BYTES + 1)
        .map(|point| match (point[0], read_point(&point[1..])?) {
            (POINT, Record::Path2DControlPoint(points)) => Some(points),
            _ => None,
        })
        .collect()
}

/// The bytes [`read_points`] reads.
pub fn write_points(points: &[[UDim2; 3]]) -> Vec<u8> {
    let mut out = (points.len() as u32).to_le_bytes().to_vec();
    for point in points {
        out.push(POINT);
        for area in point {
            put_udim(&mut out, area.x);
            put_udim(&mut out, area.y);
        }
    }
    out
}

/// The attributes `rbx_types` could not read as a whole, in two: those it can, and the
/// bytes of the others, for [`MORE_ATTRIBUTES`]. None if the bytes hold anything neither
/// knows.
pub fn split_attributes(bytes: &[u8]) -> Option<(Value, Vec<u8>)> {
    let (new, old): (Vec<_>, Vec<_>) = entries(bytes)?.into_iter().partition(is_new);
    let old = Attributes::from_reader(gather(&old).as_slice()).ok()?;
    Some((opaque(&Variant::Attributes(old)), gather(&new)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_core::value::{EnumValue, Font, NumberRange, Rect};

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u32> = hex.chars().filter_map(|c| c.to_digit(16)).collect();
        digits.chunks(2).map(|p| (p[0] * 16 + p[1]) as u8).collect()
    }

    fn area(xs: f32, xo: i32, ys: f32, yo: i32) -> UDim2 {
        let side = |scale, offset| UDim { scale, offset };
        UDim2 {
            x: side(xs, xo),
            y: side(ys, yo),
        }
    }

    // The bytes in these tests are what Studio saves for the calls beside them.

    #[test]
    fn the_points_of_a_path_are_as_studio_saves_them() {
        // Path2DControlPoint.new(UDim2.new(1, 2, 3, 4), UDim2.new(5, 6, 7, 8),
        // UDim2.new(9, 10, 11, 12)), Path2DControlPoint.new(UDim2.new(0.5, -2, 0.25, -4))
        let saved = bytes(
            "02000000 23 0000803f02000000 0000404004000000 0000a04006000000 0000e04008000000
             000010410a000000 000030410c000000 23 0000003ffeffffff 0000803efcffffff
             0000000000000000 0000000000000000 0000000000000000 0000000000000000",
        );
        let points = [
            [
                area(1.0, 2, 3.0, 4),
                area(5.0, 6, 7.0, 8),
                area(9.0, 10, 11.0, 12),
            ],
            [area(0.5, -2, 0.25, -4), UDim2::default(), UDim2::default()],
        ];
        assert_eq!(read_points(&saved).unwrap(), points);
        assert_eq!(write_points(&points), saved);
        assert!(read_points(&saved[..saved.len() - 1]).is_none());
        assert_eq!(read_points(&bytes("00000000")).unwrap().len(), 0);
    }

    #[test]
    fn a_condition_is_as_studio_saves_it() {
        // SetCondition("PreferredInput", Enum.PreferredInput.Touch)
        let saved = bytes(
            "01000000 0e000000 507265666572726564496e707574 15
             0e000000 507265666572726564496e707574 02000000",
        );
        let held = [(
            "PreferredInput".into(),
            Value::enum_item("PreferredInput", 2),
        )];
        assert_eq!(read_kept(&saved).unwrap(), held);
        assert_eq!(write_kept(&held), saved);
        // SetCondition("AspectRatioRange", NumberRange.new(1, 2))
        let saved =
            bytes("01000000 10000000 417370656374526174696f52616e6765 1b 0000803f 00000040");
        let range = NumberRange { min: 1.0, max: 2.0 };
        let held = [("AspectRatioRange".into(), Value::NumberRange(range))];
        assert_eq!(read_kept(&saved).unwrap(), held);
        assert_eq!(write_kept(&held), saved);
    }

    #[test]
    fn transitions_are_as_studio_saves_them() {
        assert_eq!(read_transitions(&bytes("0200 00000000")).unwrap(), []);
        assert_eq!(write_transitions(&[]), bytes("0200 00000000"));
        // SetDefaultPropertyTransition(TweenInfo.new(5)), and SetPropertyTransition("Ab",
        // TweenInfo.new(2, Bounce, InOut, 3, true, 4))
        let saved = bytes(
            "0200 02000000 01000000 2a 24 0000a040 00000000 00000000 03000000 01000000 00
             02000000 4162 24 00000040 00008040 03000000 06000000 02000000 01",
        );
        let plain = TweenInfo {
            time: 5.0,
            ..TweenInfo::default()
        };
        let full = TweenInfo {
            time: 2.0,
            style: EasingStyle::Bounce,
            direction: EasingDirection::InOut,
            repeat_count: 3,
            reverses: true,
            delay: 4.0,
        };
        let held = [
            ("*".into(), Value::TweenInfo(plain)),
            ("Ab".into(), Value::TweenInfo(full)),
        ];
        assert_eq!(read_transitions(&saved).unwrap(), held);
        assert_eq!(write_transitions(&held), saved);
        let token = [("Size".into(), Value::string("$Quick"))];
        assert_eq!(read_transitions(&write_transitions(&token)).unwrap(), token);
    }

    #[test]
    fn every_kind_of_value_crosses_and_damage_is_refused() {
        let turned = CFrame::from_orientation([10.0, 20.0, 30.0]);
        let font = Font {
            family: "rbxasset://fonts/families/Ubuntu.json".into(),
            weight: 700,
            style: FontStyle::Italic,
        };
        let item = EnumValue {
            enum_name: "Font".into(),
            value: 3,
        };
        let rect = Rect {
            min: [1.0, 2.0],
            max: [3.0, 4.0],
        };
        let values = [
            Value::string("text"),
            Value::Bool(true),
            Value::Number(1.5),
            Value::UDim(UDim {
                scale: 1.0,
                offset: 2,
            }),
            Value::UDim2(area(1.0, 2, 3.0, 4)),
            Value::Color3([1.0, 0.5, 0.25]),
            Value::Vector2([1.0, 2.0]),
            Value::Vector3([1.0, 2.0, 3.0]),
            Value::CFrame(CFrame::from_position([1.0, 2.0, 3.0])),
            Value::CFrame(turned),
            Value::Enum(item),
            Value::Rect(rect),
            Value::Font(font),
            Value::TweenInfo(TweenInfo::default()),
            Record::Path2DControlPoint([area(1.0, 2, 3.0, 4); 3]).into(),
        ];
        let held: Vec<(Rc<str>, Value)> = values
            .into_iter()
            .enumerate()
            .map(|(at, value)| (format!("{at:02}").into(), value))
            .collect();
        let written = write_kept(&held);
        assert_eq!(read_kept(&written).unwrap(), held);
        for end in 1..written.len() {
            assert!(read_kept(&written[..end]).is_none());
        }
        let (known, more) = split_attributes(&written).unwrap();
        assert_eq!(attributes_of(&known).len(), held.len() - 2);
        assert_eq!(read_kept(&more).unwrap(), held[held.len() - 2..]);
    }
}
