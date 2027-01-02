//! Values as a person types them: each in the form it is [shown](crate::properties::words)
//! in, with all of its digits.

use placewright_core::value::{
    CFrame, ColorSequenceKeypoint, CustomPhysicalProperties, Font, FontStyle, NumberRange,
    NumberSequenceKeypoint, Rect, UDim, UDim2,
};
use placewright_core::{ClassDb, Value, ValueType};
use rbx_types::{BrickColor, Variant};

/// A number with all of its digits and no more: the shortest that is read as the same.
pub fn number(n: f64) -> String {
    let short = n as f32;
    let whole = match f64::from(short) == n {
        true => short.to_string(),
        false => n.to_string(),
    };
    if whole == "-0" {
        "0".to_owned()
    } else {
        whole
    }
}

fn numbers(all: &[f32]) -> String {
    let all: Vec<String> = all.iter().map(|n| number(f64::from(*n))).collect();
    all.join(", ")
}

fn udim(u: UDim) -> String {
    format!("{{{}, {}}}", number(u.scale.into()), u.offset)
}

/// A value as it is typed: [`read`] makes the same one of it. `None` for a value that is not
/// typed.
pub fn typed(classes: &ClassDb, value: &Value) -> Option<String> {
    Some(match value {
        Value::Bool(on) => on.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Number(n) => number(*n),
        Value::String(text) => text.to_string(),
        Value::Vector2(v) => numbers(v),
        Value::Vector3(v) => numbers(v),
        Value::CFrame(at) => {
            let place = numbers(&at.position);
            match at.rotation == CFrame::IDENTITY.rotation {
                true => place,
                false => format!("{place}; {}", numbers(&at.to_orientation())),
            }
        }
        Value::Color3(c) => colour(*c),
        Value::Enum(item) => {
            let known = classes.enum_item(&item.enum_name, item.value);
            known.map_or_else(|| item.value.to_string(), |known| known.name.to_string())
        }
        Value::UDim(u) => udim(*u),
        Value::UDim2(u) => format!("{}, {}", udim(u.x), udim(u.y)),
        Value::NumberRange(range) => numbers(&[range.min, range.max]),
        Value::Rect(rect) => numbers(&[rect.min, rect.max].concat()),
        Value::NumberSequence(points) => {
            let plain = points.iter().all(|point| point.envelope == 0.0);
            match &points[..] {
                [a, b] if a.value == b.value && plain => number(a.value.into()),
                all => {
                    let point = |p: &NumberSequenceKeypoint| {
                        let of = format!("{}: {}", number(p.time.into()), number(p.value.into()));
                        match p.envelope == 0.0 {
                            true => of,
                            false => format!("{of} \u{b1} {}", number(p.envelope.into())),
                        }
                    };
                    all.iter().map(point).collect::<Vec<_>>().join("; ")
                }
            }
        }
        Value::ColorSequence(points) => match &points[..] {
            [a, b] if a.color == b.color => colour(a.color),
            all => {
                let point = |p: &ColorSequenceKeypoint| {
                    format!("{}: {}", number(p.time.into()), colour(p.color))
                };
                all.iter().map(point).collect::<Vec<_>>().join("; ")
            }
        },
        Value::Content(uri) => uri.as_deref().unwrap_or_default().to_owned(),
        Value::Font(font) => {
            let style = match font.style {
                FontStyle::Normal => "Normal",
                FontStyle::Italic => "Italic",
            };
            format!("{}, {}, {style}", font.family, font.weight)
        }
        Value::PhysicalProperties(None) => "Default".to_owned(),
        Value::PhysicalProperties(Some(p)) => numbers(&[
            p.density,
            p.friction,
            p.elasticity,
            p.friction_weight,
            p.elasticity_weight,
            p.acoustic_absorption,
        ]),
        other => placewright_classdata::brick_name(other)?,
    })
}

/// A colour as whole numbers to 255 where that is what it is, and else as its channels from
/// 0 to 1, each with a point.
fn colour(c: [f32; 3]) -> String {
    let bytes = c.map(|channel| (channel * 255.0).round());
    if bytes.map(|byte| byte / 255.0) == c {
        let [r, g, b] = bytes;
        return format!("{r}, {g}, {b}");
    }
    let channels = c.map(|channel| {
        let text = number(channel.into());
        match text.contains('.') {
            true => text,
            false => format!("{text}.0"),
        }
    });
    channels.join(", ")
}

/// How a value of a type is typed, for who typed something else.
fn form(of: &ValueType) -> &'static str {
    match of {
        ValueType::Bool => "`true` or `false`",
        ValueType::Int => "a whole number",
        ValueType::Number => "a number",
        ValueType::Vector2 | ValueType::NumberRange => "two numbers, as in `1, 2`",
        ValueType::Vector3 => "three numbers, as in `1, 2, 3`",
        ValueType::CFrame => {
            "a place, as in `1, 2, 3`, and if it is turned the degrees about X, Y and Z, as in \
             `1, 2, 3; 0, 90, 0`"
        }
        ValueType::Color3 => {
            "red, green and blue to 255, as in `255, 128, 0`, or `#` and its six digits"
        }
        ValueType::UDim => "a scale and an offset, as in `{0.5, 10}`",
        ValueType::UDim2 => "two scales and offsets, as in `{0.5, 10}, {1, 0}`",
        ValueType::Rect => "four numbers, as in `0, 0, 16, 16`",
        ValueType::NumberSequence => "a number, or times and numbers, as in `0: 1; 1: 0`",
        ValueType::ColorSequence => {
            "a colour, or times and colours, as in `0: 255, 0, 0; 1: 0, 0, 255`"
        }
        ValueType::Font => "a family, a weight and a style, as in `rbxasset://..., 400, Normal`",
        ValueType::PhysicalProperties => {
            "`Default`, or density, friction and elasticity, as in `0.7, 0.3, 0.5`"
        }
        ValueType::Other(name) if **name == *"BrickColor" => {
            "the name of a palette colour, as in `Bright red`"
        }
        _ => "another kind of value",
    }
}

/// A value of a type from what was typed, or how it is to be typed.
pub fn read(classes: &ClassDb, of: &ValueType, text: &str) -> Result<Value, String> {
    if let ValueType::Enum(name) = of {
        let item = classes.enum_item(name, text.trim());
        return item
            .map(|item| Value::enum_item(name.clone(), item.value))
            .ok_or_else(|| format!("{name} has no item called `{}`", text.trim()));
    }
    let value = read_plain(of, text);
    value.ok_or_else(|| format!("`{}` is to be {}", text.trim(), form(of)))
}

fn read_plain(of: &ValueType, typed: &str) -> Option<Value> {
    let text = typed.trim();
    Some(match of {
        ValueType::Bool => match &*text.to_lowercase() {
            "true" | "yes" | "on" => Value::Bool(true),
            "false" | "no" | "off" => Value::Bool(false),
            _ => return None,
        },
        ValueType::Int => Value::Int(text.parse().ok()?),
        ValueType::Number => Value::Number(one(text)?),
        // Text is taken as it was typed, spaces and all.
        ValueType::String => Value::string(typed),
        ValueType::Vector2 => Value::Vector2(floats(text)?),
        ValueType::Vector3 => Value::Vector3(floats(text)?),
        ValueType::CFrame => {
            let (place, turn) = match text.split_once(';') {
                Some((place, turn)) => (place, floats(turn)?),
                None => (text, [0.0; 3]),
            };
            let turned = match turn == [0.0; 3] {
                true => CFrame::IDENTITY,
                false => CFrame::from_orientation(turn),
            };
            Value::CFrame(turned.with_position(floats(place)?))
        }
        ValueType::Color3 => Value::Color3(read_colour(text)?),
        ValueType::UDim => Value::UDim(read_udim(text)?),
        ValueType::UDim2 => {
            let (x, y) = text.split_once('}')?;
            let y = y.trim_start().strip_prefix(',')?;
            Value::UDim2(UDim2 {
                x: read_udim(&format!("{x}}}"))?,
                y: read_udim(y)?,
            })
        }
        ValueType::NumberRange => {
            let all: Vec<f32> = list(text)?;
            let (min, max) = match all[..] {
                [one] => (one, one),
                [min, max] if min <= max => (min, max),
                _ => return None,
            };
            Value::NumberRange(NumberRange { min, max })
        }
        ValueType::Rect => {
            let [a, b, c, d] = floats(text)?;
            let (min, max) = ([a, b], [c, d]);
            Value::Rect(Rect { min, max })
        }
        ValueType::NumberSequence => {
            let point = |time: f32, text: &str| {
                let (value, envelope) = match text.split_once('\u{b1}') {
                    Some((value, envelope)) => (value, one(envelope.trim())? as f32),
                    None => (text, 0.0),
                };
                Some(NumberSequenceKeypoint {
                    time,
                    value: one(value.trim())? as f32,
                    envelope,
                })
            };
            Value::NumberSequence(sequence(text, point, |point| point.time)?.into())
        }
        ValueType::ColorSequence => {
            let point = |time: f32, text: &str| {
                let color = read_colour(text.trim())?;
                Some(ColorSequenceKeypoint { time, color })
            };
            Value::ColorSequence(sequence(text, point, |point| point.time)?.into())
        }
        ValueType::Content => Value::Content((!text.is_empty()).then(|| text.into())),
        ValueType::Font => {
            let mut parts = text.rsplitn(3, ',').map(str::trim);
            let style = match &*parts.next()?.to_lowercase() {
                "normal" => FontStyle::Normal,
                "italic" => FontStyle::Italic,
                _ => return None,
            };
            let weight: u16 = parts.next()?.parse().ok()?;
            let family = parts.next().filter(|family| !family.is_empty())?;
            if !weight.is_multiple_of(100) || !(100..=900).contains(&weight) {
                return None;
            }
            Value::Font(Font {
                family: family.into(),
                weight,
                style,
            })
        }
        ValueType::PhysicalProperties => {
            if text.is_empty() || text.eq_ignore_ascii_case("default") {
                return Some(Value::PhysicalProperties(None));
            }
            let all: Vec<f32> = list(text)?;
            let [density, friction, elasticity, ref more @ ..] = all[..] else {
                return None;
            };
            let more = |at: usize, usual: f32| more.get(at).copied().unwrap_or(usual);
            Value::PhysicalProperties(Some(CustomPhysicalProperties {
                density,
                friction,
                elasticity,
                friction_weight: more(0, 1.0),
                elasticity_weight: more(1, 1.0),
                acoustic_absorption: more(2, 1.0),
            }))
        }
        ValueType::Other(name) if **name == *"BrickColor" => {
            let same = |colour: &BrickColor| colour.to_string().eq_ignore_ascii_case(text);
            let mut all = (1..=1032).filter_map(BrickColor::from_number);
            placewright_classdata::opaque(&Variant::BrickColor(all.find(same)?))
        }
        _ => return None,
    })
}

fn one(text: &str) -> Option<f64> {
    let whole = text.trim().strip_suffix('\u{b0}').unwrap_or(text.trim());
    whole.parse().ok().filter(|n: &f64| n.is_finite())
}

/// Numbers with commas or spaces between them.
fn list(text: &str) -> Option<Vec<f32>> {
    let parts: Vec<&str> = match text.contains(',') {
        true => text.split(',').collect(),
        false => text.split_whitespace().collect(),
    };
    parts
        .into_iter()
        .map(|part| one(part).map(|n| n as f32).filter(|n| n.is_finite()))
        .collect()
}

fn floats<const N: usize>(text: &str) -> Option<[f32; N]> {
    list(text)?.try_into().ok()
}

fn read_colour(text: &str) -> Option<[f32; 3]> {
    if let Some(hex) = text.strip_prefix('#') {
        let all = u32::from_str_radix(hex, 16)
            .ok()
            .filter(|_| hex.len() == 6)?;
        let [_, r, g, b] = all.to_be_bytes();
        return Some([r, g, b].map(|byte| f32::from(byte) / 255.0));
    }
    let all: [f32; 3] = floats(text)?;
    // `1.0, 0.5, 0.0` is not `1, 0, 0`: with a point they are shares.
    let shares = text.contains('.') && all.iter().all(|n| *n <= 1.0);
    let most = if shares { 1.0 } else { 255.0 };
    let fits = all.iter().all(|n| (0.0..=most).contains(n));
    fits.then(|| all.map(|n| n / most))
}

fn read_udim(text: &str) -> Option<UDim> {
    let text = text.trim();
    let inner = text.strip_prefix('{').unwrap_or(text);
    let (scale, offset) = inner.strip_suffix('}').unwrap_or(inner).split_once(',')?;
    Some(UDim {
        scale: one(scale)? as f32,
        offset: offset.trim().parse().ok()?,
    })
}

/// The points of a sequence, from 0 to 1. One value alone is that all the way.
fn sequence<T>(
    text: &str,
    point: impl Fn(f32, &str) -> Option<T>,
    time: impl Fn(&T) -> f32,
) -> Option<Vec<T>> {
    if !text.contains(':') {
        return Some(vec![point(0.0, text)?, point(1.0, text)?]);
    }
    let parts = text.split(';').map(|part| {
        let (time, value) = part.split_once(':')?;
        point(one(time)? as f32, value)
    });
    let all: Vec<T> = parts.collect::<Option<_>>()?;
    let in_order = all.windows(2).all(|pair| time(&pair[0]) <= time(&pair[1]));
    let (first, last) = (all.first()?, all.last()?);
    (in_order && time(first) == 0.0 && time(last) == 1.0).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn again(of: ValueType, text: &str) -> String {
        let classes = placewright_classdata::class_db();
        let value = read(&classes, &of, text).unwrap();
        let typed = typed(&classes, &value).unwrap();
        assert_eq!(read(&classes, &of, &typed), Ok(value), "{typed}");
        typed
    }

    #[test]
    fn what_is_typed_is_read_and_is_typed_the_same_again() {
        let other = |name: &str| ValueType::Other(name.into());
        for (of, text, wanted) in [
            (ValueType::Bool, "Yes", "true"),
            (ValueType::Int, " 12 ", "12"),
            (ValueType::Number, "0.1", "0.1"),
            (ValueType::Number, "1e-7", "0.0000001"),
            (ValueType::String, " as it is ", " as it is "),
            (ValueType::Vector2, "1 2", "1, 2"),
            (ValueType::Vector3, "1,2.123456, -3", "1, 2.123456, -3"),
            (ValueType::CFrame, "1, 2, 3", "1, 2, 3"),
            (ValueType::CFrame, "1, 2, 3; 0, 90, 0", "1, 2, 3; 0, 90, 0"),
            (ValueType::Color3, "255, 128, 0", "255, 128, 0"),
            (ValueType::Color3, "#ff8000", "255, 128, 0"),
            (ValueType::Color3, "0.123, 1.0, 0", "0.123, 1.0, 0.0"),
            (ValueType::Enum("Material".into()), "Wood", "Wood"),
            (ValueType::UDim, "0.5, 10", "{0.5, 10}"),
            (ValueType::UDim2, "{0, 100},{1, -5}", "{0, 100}, {1, -5}"),
            (ValueType::NumberRange, "3", "3, 3"),
            (ValueType::Rect, "0, 0, 16, 8", "0, 0, 16, 8"),
            (ValueType::NumberSequence, "0.5", "0.5"),
            (
                ValueType::NumberSequence,
                "0: 1; 0.5: 2 \u{b1} 0.25; 1: 0",
                "0: 1; 0.5: 2 \u{b1} 0.25; 1: 0",
            ),
            (ValueType::ColorSequence, "#ffffff", "255, 255, 255"),
            (
                ValueType::ColorSequence,
                "0: 255, 0, 0; 1: 0, 0, 255",
                "0: 255, 0, 0; 1: 0, 0, 255",
            ),
            (ValueType::Content, "rbxassetid://12", "rbxassetid://12"),
            (
                ValueType::Font,
                "a://b, c, 400, italic",
                "a://b, c, 400, Italic",
            ),
            (ValueType::PhysicalProperties, "", "Default"),
            (
                ValueType::PhysicalProperties,
                "0.7, 0.3, 0.5",
                "0.7, 0.3, 0.5, 1, 1, 1",
            ),
            (other("BrickColor"), "bright red", "Bright red"),
        ] {
            assert_eq!(again(of, text), wanted);
        }
    }

    #[test]
    fn what_cannot_be_read_is_told_how_to_type() {
        let classes = placewright_classdata::class_db();
        for (of, text, wanted) in [
            (ValueType::Number, "fast", "a number"),
            (ValueType::Number, "inf", "a number"),
            (ValueType::Vector3, "1, 2", "three numbers"),
            (ValueType::Color3, "300, 0, 0", "red, green and blue"),
            (ValueType::NumberRange, "3, 1", "two numbers"),
            (
                ValueType::NumberSequence,
                "0: 1; 0.5: 2",
                "times and numbers",
            ),
            (
                ValueType::Enum("Material".into()),
                "Cheese",
                "Material has no item",
            ),
        ] {
            let wrong = read(&classes, &of, text).unwrap_err();
            assert!(wrong.contains(wanted), "{wrong}");
        }
    }
}
