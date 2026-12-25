//! The values an interface's scripts use besides vectors: `NumberSequence`,
//! `ColorSequence` and their keypoints, `NumberRange`, `Rect`, `Font` and `TweenInfo`,
//! with the arithmetic and methods of `UDim`, `UDim2` and `Color3`.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::easing::{EasingDirection, EasingStyle};
use placewright_core::tween::TweenInfo;
use placewright_core::value::vector::between;
use placewright_core::value::{ColorSequenceKeypoint, Font, FontStyle, NumberRange};
use placewright_core::value::{NumberSequenceKeypoint, Rect, UDim, UDim2};
use placewright_core::{EnumKey, Value};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::value_methods::{Call, Out};
use crate::values::{float, from_lua, library, script_type_name, to_lua};

/// The fewest and the most keypoints a sequence holds.
const KEYPOINTS: std::ops::RangeInclusive<usize> = 2..=20;

/// `Enum.FontWeight.Regular`, `SemiBold` and `Bold`.
const REGULAR: u16 = 400;
const SEMI_BOLD: u16 = 600;
const BOLD: u16 = 700;

// ----- Enum arguments -----

/// The number of an item of `enum_name` given as the item, its name or its number.
pub(crate) fn enum_number(shared: &Shared, value: &LuaValue, enum_name: &str) -> Option<u32> {
    let value = from_lua(value).ok()?;
    let model = shared.model.borrow();
    let classes = model.class_db();
    match value {
        Value::Enum(item) if &*item.enum_name == enum_name => Some(item.value),
        Value::String(name) => {
            let item = classes.enum_item(enum_name, EnumKey::Name(&name))?;
            Some(item.value)
        }
        Value::Number(n) if n >= 0.0 && n.fract() == 0.0 => {
            let item = classes.enum_item(enum_name, EnumKey::Number(n as u32))?;
            Some(item.value)
        }
        _ => None,
    }
}

/// An enum argument, or `default` for nil.
pub(crate) fn enum_arg(
    shared: &Shared,
    args: &Args,
    index: usize,
    enum_name: &str,
    default: u32,
) -> mlua::Result<u32> {
    if args.get(index).is_nil() {
        return Ok(default);
    }
    match enum_number(shared, args.get(index), enum_name) {
        Some(number) => Ok(number),
        None => args.bad(index, enum_name),
    }
}

/// An easing style argument. Tweens refuse the two newest styles.
pub(crate) fn style_arg(shared: &Shared, args: &Args, index: usize) -> mlua::Result<EasingStyle> {
    let default = EasingStyle::default().number();
    let number = enum_arg(shared, args, index, "EasingStyle", default)?;
    match EasingStyle::from_number(number) {
        Some(style) => Ok(style),
        None => fail(format!(
            "invalid argument #{}: the easing styles Bezier and Spring cannot be used here",
            index + 1
        )),
    }
}

/// An easing direction argument.
pub(crate) fn direction_arg(
    shared: &Shared,
    args: &Args,
    index: usize,
) -> mlua::Result<EasingDirection> {
    let default = EasingDirection::default().number();
    let number = enum_arg(shared, args, index, "EasingDirection", default)?;
    Ok(EasingDirection::from_number(number).unwrap_or_default())
}

// ----- Reading and writing fields -----

fn item(name: &str, number: u32) -> Value {
    Value::enum_item(name, number)
}

/// A field of one of these values, or `None` if it has no such field.
pub(crate) fn field(
    shared: &Shared,
    lua: &Lua,
    value: &Value,
    key: &str,
) -> mlua::Result<Option<LuaValue>> {
    let number = |n: f32| Value::Number(f64::from(n));
    let list = |points: Vec<Value>| {
        let table = lua.create_table_with_capacity(points.len(), 0)?;
        for point in &points {
            table.raw_push(to_lua(shared, lua, point)?)?;
        }
        Ok(Some(LuaValue::Table(table)))
    };
    let found = match (value, key) {
        (Value::NumberRange(r), "Min") => number(r.min),
        (Value::NumberRange(r), "Max") => number(r.max),
        (Value::Rect(r), "Min") => Value::Vector2(r.min),
        (Value::Rect(r), "Max") => Value::Vector2(r.max),
        (Value::Rect(r), "Width") => number(r.max[0] - r.min[0]),
        (Value::Rect(r), "Height") => number(r.max[1] - r.min[1]),
        (Value::NumberSequenceKeypoint(k), "Time") => number(k.time),
        (Value::NumberSequenceKeypoint(k), "Value") => number(k.value),
        (Value::NumberSequenceKeypoint(k), "Envelope") => number(k.envelope),
        (Value::ColorSequenceKeypoint(k), "Time") => number(k.time),
        (Value::ColorSequenceKeypoint(k), "Value") => Value::Color3(k.color),
        (Value::NumberSequence(points), "Keypoints") => {
            let points = points.iter().copied();
            return list(points.map(Value::NumberSequenceKeypoint).collect());
        }
        (Value::ColorSequence(points), "Keypoints") => {
            let points = points.iter().copied();
            return list(points.map(Value::ColorSequenceKeypoint).collect());
        }
        (Value::Font(font), "Family") => Value::String(font.family.clone()),
        (Value::Font(font), "Weight") => item("FontWeight", u32::from(font.weight)),
        (Value::Font(font), "Style") => item("FontStyle", style_number(font.style)),
        (Value::Font(font), "Bold") => Value::Bool(font.weight >= SEMI_BOLD),
        (Value::TweenInfo(info), "Time") => Value::Number(info.time),
        (Value::TweenInfo(info), "EasingStyle") => item("EasingStyle", info.style.number()),
        (Value::TweenInfo(info), "EasingDirection") => {
            item("EasingDirection", info.direction.number())
        }
        (Value::TweenInfo(info), "RepeatCount") => Value::Number(f64::from(info.repeat_count)),
        (Value::TweenInfo(info), "Reverses") => Value::Bool(info.reverses),
        (Value::TweenInfo(info), "DelayTime") => Value::Number(info.delay),
        _ => return Ok(None),
    };
    to_lua(shared, lua, &found).map(Some)
}

/// A value with one of its fields changed. Only the fields of a `Font`, of a curve's key
/// and of a control point can be set. `None` if the value has no such field to set.
fn with_field(
    shared: &Shared,
    value: &Value,
    key: &str,
    given: &LuaValue,
) -> mlua::Result<Option<Value>> {
    let Value::Font(font) = value else {
        return crate::values::records::with_field(shared, value, key, given);
    };
    let mut font = font.clone();
    let wrong = |expected: &str| {
        fail(format!(
            "invalid argument #3 ({expected} expected, got {})",
            script_type_name(given)
        ))
    };
    match key {
        "Family" => match from_lua(given) {
            Ok(Value::String(family)) => font.family = family,
            _ => return wrong("string"),
        },
        "Weight" => match enum_number(shared, given, "FontWeight") {
            Some(weight) => font.weight = weight as u16,
            None => return wrong("FontWeight"),
        },
        "Style" => match enum_number(shared, given, "FontStyle") {
            Some(style) => font.style = style_of(style),
            None => return wrong("FontStyle"),
        },
        "Bold" => {
            let bold = !matches!(given, LuaValue::Nil | LuaValue::Boolean(false));
            font.weight = if bold { BOLD } else { REGULAR };
        }
        _ => return Ok(None),
    }
    Ok(Some(Value::Font(font)))
}

/// Sets a field of a value in place, or says it cannot be set.
pub(crate) fn set_field(
    shared: &Shared,
    lua: &Lua,
    value: &Value,
    key: &str,
    given: &LuaValue,
) -> mlua::Result<Value> {
    if let Some(changed) = with_field(shared, value, key, given)? {
        return Ok(changed);
    }
    if crate::values::field(shared, lua, value, key)?.is_some() {
        return fail(format!("{key} cannot be assigned to"));
    }
    fail(format!(
        "{key} is not a valid member of {}",
        value.type_name()
    ))
}

fn style_number(style: FontStyle) -> u32 {
    match style {
        FontStyle::Normal => 0,
        FontStyle::Italic => 1,
    }
}

fn style_of(number: u32) -> FontStyle {
    if number == 1 {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    }
}

/// The name of an enum's item, or its number if the class data does not know it.
fn item_name(shared: Option<&Shared>, enum_name: &str, number: u32) -> String {
    let name = shared.and_then(|shared| {
        let model = shared.model.try_borrow().ok()?;
        let classes = model.class_db();
        let item = classes.enum_item(enum_name, EnumKey::Number(number))?;
        Some(item.name.to_string())
    });
    name.unwrap_or_else(|| number.to_string())
}

/// What `tostring` gives for one of these values.
pub(crate) fn text(shared: Option<&Shared>, value: &Value) -> Option<String> {
    let truth = |b: bool| if b { "True" } else { "False" };
    Some(match value {
        Value::NumberRange(r) => format!("{} {}", r.min, r.max),
        Value::Rect(r) => format!("{}, {}, {}, {}", r.min[0], r.min[1], r.max[0], r.max[1]),
        Value::NumberSequenceKeypoint(k) => number_point(k),
        Value::ColorSequenceKeypoint(k) => color_point(k),
        Value::NumberSequence(points) => points.iter().map(number_point).collect(),
        Value::ColorSequence(points) => points.iter().map(color_point).collect(),
        Value::Font(font) => format!(
            "Font {{ Family = {}, Weight = {}, Style = {} }}",
            font.family,
            item_name(shared, "FontWeight", u32::from(font.weight)),
            item_name(shared, "FontStyle", style_number(font.style)),
        ),
        Value::TweenInfo(info) => format!(
            "Time:{} DelayTime:{} RepeatCount:{} Reverses:{} EasingDirection:{} EasingStyle:{}",
            info.time,
            info.delay,
            info.repeat_count,
            truth(info.reverses),
            item_name(shared, "EasingDirection", info.direction.number()),
            item_name(shared, "EasingStyle", info.style.number()),
        ),
        _ => return None,
    })
}

/// A point's numbers, each with a space after it, so that a sequence is its points'
/// text one after another.
fn number_point(k: &NumberSequenceKeypoint) -> String {
    format!("{} {} {} ", k.time, k.value, k.envelope)
}

/// As [`number_point`]. A colour has no envelope; a zero stands in its place.
fn color_point(k: &ColorSequenceKeypoint) -> String {
    let [r, g, b] = k.color;
    format!("{} {r} {g} {b} 0 ", k.time)
}

// ----- Arithmetic and methods -----

/// `+`, `-` and unary minus of `UDim` and `UDim2`. `None` if the operands are not two
/// of one of these.
pub(crate) fn arithmetic(name: &str, left: &LuaValue, right: &LuaValue) -> Option<Value> {
    let left = from_lua(left).ok()?;
    let op: fn(UDim, UDim) -> UDim = match name {
        "add" => |a, b| UDim {
            scale: a.scale + b.scale,
            offset: a.offset.saturating_add(b.offset),
        },
        "sub" => |a, b| UDim {
            scale: a.scale - b.scale,
            offset: a.offset.saturating_sub(b.offset),
        },
        "unm" => |a, _| UDim {
            scale: -a.scale,
            offset: a.offset.saturating_neg(),
        },
        _ => return None,
    };
    let right = if name == "unm" {
        left.clone()
    } else {
        from_lua(right).ok()?
    };
    Some(match (left, right) {
        (Value::UDim(a), Value::UDim(b)) => Value::UDim(op(a, b)),
        (Value::UDim2(a), Value::UDim2(b)) => Value::UDim2(UDim2 {
            x: op(a.x, b.x),
            y: op(a.y, b.y),
        }),
        _ => return None,
    })
}

const COLOR_METHODS: [&str; 6] = [
    "Lerp",
    "ToHSV",
    "ToHex",
    "GetLuminance",
    "GetContrastRatio",
    "GetContrastingColor",
];

/// Whether one of these values has a method of that name.
pub(crate) fn has_method(value: &Value, name: &str) -> bool {
    match value {
        Value::UDim2(_) => name == "Lerp",
        Value::Color3(_) => COLOR_METHODS.contains(&name),
        _ => false,
    }
}

/// Calls a method of `UDim2` or `Color3`. `None` if the value has no such method.
pub(crate) fn call_method(call: &Call, value: &Value) -> mlua::Result<Option<Out>> {
    let argument = |index: usize| from_lua(call.args.get(index + 1));
    Ok(Some(match (value, call.name) {
        (Value::UDim2(from), "Lerp") => {
            let Ok(Value::UDim2(goal)) = argument(1) else {
                return call.wrong(1, "UDim2");
            };
            Out::Value(Value::UDim2(from.lerp(&goal, call.number(2)?)))
        }
        (Value::Color3(from), "Lerp") => {
            let Ok(Value::Color3(goal)) = argument(1) else {
                return call.wrong(1, "Color3");
            };
            let alpha = call.number(2)? as f32;
            Out::Value(Value::Color3(between(*from, goal, alpha)))
        }
        (Value::Color3(color), "ToHSV") => {
            Out::Numbers(to_hsv(*color).into_iter().map(f64::from).collect())
        }
        (Value::Color3(color), "GetLuminance") => Out::Number(luminance(*color)),
        (Value::Color3(color), "GetContrastRatio") => {
            let Ok(Value::Color3(other)) = argument(1) else {
                return call.wrong(1, "Color3");
            };
            Out::Number(contrast(*color, other))
        }
        (Value::Color3(color), "GetContrastingColor") => {
            let mut candidates = Vec::new();
            for index in 1..=call.count() {
                match argument(index) {
                    Ok(Value::Color3(candidate)) => candidates.push(candidate),
                    _ => return call.wrong(index, "Color3"),
                }
            }
            if candidates.is_empty() {
                candidates = vec![[0.0; 3], [1.0; 3]];
            }
            let mut best = candidates[0];
            for candidate in candidates {
                // The first of two as good is kept.
                if contrast(*color, candidate) > contrast(*color, best) {
                    best = candidate;
                }
            }
            Out::Value(Value::Color3(best))
        }
        (Value::Color3(color), "ToHex") => Out::Value(Value::string(to_hex(*color))),
        _ => return Ok(None),
    }))
}

// ----- Colours -----

/// The relative luminance of WCAG 2.1, 0 for black to 1 for white.
fn luminance(color: [f32; 3]) -> f64 {
    let [r, g, b] = color.map(|channel| {
        let channel = f64::from(channel.clamp(0.0, 1.0));
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The contrast ratio of WCAG 2.1, from 1 to 21.
fn contrast(a: [f32; 3], b: [f32; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Hue, saturation and value, each 0 to 1. A grey has a hue and a saturation of zero.
fn to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let high = r.max(g).max(b);
    let range = high - r.min(g).min(b);
    if range <= 0.0 || high <= 0.0 {
        return [0.0, 0.0, high];
    }
    let sixth = if high == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if high == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    [sixth / 6.0, range / high, high]
}

pub(crate) fn from_hsv([h, s, v]: [f32; 3]) -> [f32; 3] {
    let channel = |shift: f32| {
        let k = (shift + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [channel(5.0), channel(3.0), channel(1.0)]
}

/// Six lower-case digits, with no mark before them.
fn to_hex(color: [f32; 3]) -> String {
    let [r, g, b] = color.map(|n| (n.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("{r:02x}{g:02x}{b:02x}")
}

/// Three or six digits, with or without a `#` before them.
fn from_hex(text: &str) -> Option<[f32; 3]> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let digits: Vec<u32> = digits
        .chars()
        .map(|c| c.to_digit(16))
        .collect::<Option<_>>()?;
    let channel = |n: u32| n as f32 / 255.0;
    match digits[..] {
        [r, g, b] => Some([r, g, b].map(|n| channel(n * 17))),
        [r, r2, g, g2, b, b2] => Some([r * 16 + r2, g * 16 + g2, b * 16 + b2].map(channel)),
        _ => None,
    }
}

// ----- Constructors -----

fn number_at(args: &Args, index: usize) -> mlua::Result<f32> {
    Ok(args.number(index)? as f32)
}

fn color_at(args: &Args, index: usize) -> mlua::Result<[f32; 3]> {
    match from_lua(args.get(index)) {
        Ok(Value::Color3(color)) => Ok(color),
        _ => args.bad(index, "Color3"),
    }
}

fn new_number_range(args: &Args) -> mlua::Result<Value> {
    let min = number_at(args, 0)?;
    let max = args.number_or(1, f64::from(min))? as f32;
    // Written so that NaN is refused too.
    if min <= max {
        Ok(Value::NumberRange(NumberRange { min, max }))
    } else {
        fail("NumberRange: invalid range")
    }
}

fn new_rect(args: &Args) -> mlua::Result<Value> {
    let corners = match (from_lua(args.get(0)), from_lua(args.get(1))) {
        (Ok(Value::Vector2(a)), Ok(Value::Vector2(b))) => [a[0], a[1], b[0], b[1]],
        (Ok(Value::Vector2(_)), _) => return args.bad(1, "Vector2"),
        _ => [
            float(args, 0)?,
            float(args, 1)?,
            float(args, 2)?,
            float(args, 3)?,
        ],
    };
    let [ax, ay, bx, by] = corners;
    Ok(Value::Rect(Rect {
        min: [ax.min(bx), ay.min(by)],
        max: [ax.max(bx), ay.max(by)],
    }))
}

/// Checks what every sequence keeps to: enough points and not too many, in order,
/// from time 0 to time 1.
fn check_times(kind: &str, times: &[f32]) -> mlua::Result<()> {
    if times.len() < *KEYPOINTS.start() {
        return fail(format!("{kind}: requires at least 2 keypoints"));
    }
    if times.len() > *KEYPOINTS.end() {
        return fail(format!("{kind}: a maximum of 20 keypoints is allowed"));
    }
    if times.first() != Some(&0.0) {
        return fail(format!("{kind}: must start at time 0.0"));
    }
    if times.last() != Some(&1.0) {
        return fail(format!("{kind}: must end at time 1.0"));
    }
    if !times.is_sorted() {
        return fail(format!("{kind}: all keypoints must be ordered by time"));
    }
    Ok(())
}

/// The keypoints in a table, each taken out of its value by `take`.
fn keypoints<K>(kind: &str, table: &Table, take: fn(&Value) -> Option<K>) -> mlua::Result<Vec<K>> {
    let mut points = Vec::new();
    for index in 1..=table.raw_len() {
        let value: LuaValue = table.raw_get(index)?;
        match from_lua(&value).ok().as_ref().and_then(take) {
            Some(point) => points.push(point),
            None => return fail(format!("{kind}.new(): table of {kind}Keypoints expected.")),
        }
    }
    Ok(points)
}

fn new_number_sequence(args: &Args) -> mlua::Result<Value> {
    let points = if let LuaValue::Table(table) = args.get(0) {
        keypoints("NumberSequence", table, |value| match value {
            Value::NumberSequenceKeypoint(point) => Some(*point),
            _ => None,
        })?
    } else {
        let first = number_at(args, 0)?;
        let last = args.number_or(1, f64::from(first))? as f32;
        let point = |time, value| NumberSequenceKeypoint {
            time,
            value,
            envelope: 0.0,
        };
        vec![point(0.0, first), point(1.0, last)]
    };
    let times: Vec<f32> = points.iter().map(|point| point.time).collect();
    check_times("NumberSequence", &times)?;
    Ok(Value::NumberSequence(points.into()))
}

fn new_color_sequence(args: &Args) -> mlua::Result<Value> {
    let points = if let LuaValue::Table(table) = args.get(0) {
        keypoints("ColorSequence", table, |value| match value {
            Value::ColorSequenceKeypoint(point) => Some(*point),
            _ => None,
        })?
    } else {
        let first = color_at(args, 0)?;
        let last = if args.get(1).is_nil() {
            first
        } else {
            color_at(args, 1)?
        };
        let point = |time, color| ColorSequenceKeypoint { time, color };
        vec![point(0.0, first), point(1.0, last)]
    };
    let times: Vec<f32> = points.iter().map(|point| point.time).collect();
    check_times("ColorSequence", &times)?;
    Ok(Value::ColorSequence(points.into()))
}

fn font(shared: &Shared, args: &Args, family: String) -> mlua::Result<Value> {
    let weight = enum_arg(shared, args, 1, "FontWeight", u32::from(REGULAR))?;
    let style = enum_arg(shared, args, 2, "FontStyle", 0)?;
    Ok(Value::Font(Font {
        family: family.into(),
        weight: weight as u16,
        style: style_of(style),
    }))
}

fn font_from_enum(shared: &Shared, args: &Args) -> mlua::Result<Value> {
    let Some(number) = enum_number(shared, args.get(0), "Font") else {
        return args.bad(0, "Font");
    };
    match placewright_classdata::font_of_item(number) {
        Some(font) => Ok(Value::Font(font)),
        None => fail("Cannot create a font from Enum.Font.Unknown"),
    }
}

fn font_from_name(shared: &Shared, args: &Args) -> mlua::Result<Value> {
    let name = args.string(0)?;
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    if name.is_empty() || !name.chars().all(allowed) {
        return fail(
            "A font name can only contain letters, digits, underscores and hyphens, \
             and cannot be empty",
        );
    }
    font(shared, args, placewright_classdata::font_family(&name))
}

fn new_tween_info(shared: &Shared, args: &Args) -> mlua::Result<Value> {
    let default = TweenInfo::default();
    Ok(Value::TweenInfo(TweenInfo {
        time: args.number_or(0, default.time)?,
        style: style_arg(shared, args, 1)?,
        direction: direction_arg(shared, args, 2)?,
        repeat_count: args.number_or(3, 0.0)? as i32,
        reverses: !matches!(args.get(4), LuaValue::Nil | LuaValue::Boolean(false)),
        delay: args.number_or(5, default.delay)?,
    }))
}

fn udim(args: &Args, index: usize) -> mlua::Result<UDim> {
    Ok(UDim {
        scale: float(args, index)?,
        offset: args.number_or(index + 1, 0.0)? as i32,
    })
}

fn new_udim2(args: &Args) -> mlua::Result<Value> {
    if let Ok(Value::UDim(x)) = from_lua(args.get(0)) {
        return match from_lua(args.get(1)) {
            Ok(Value::UDim(y)) => Ok(Value::UDim2(UDim2 { x, y })),
            _ => args.bad(1, "UDim"),
        };
    }
    Ok(Value::UDim2(UDim2 {
        x: udim(args, 0)?,
        y: udim(args, 2)?,
    }))
}

/// Adds the constructors, and to the libraries of `Color3` the ones that are here.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, libraries: &Table) -> mlua::Result<()> {
    type Make = fn(&Shared, &Args) -> mlua::Result<Value>;
    let all: [(&'static str, &[(&'static str, Make)]); 11] = [
        ("NumberRange", &[("new", |_, args| new_number_range(args))]),
        ("Rect", &[("new", |_, args| new_rect(args))]),
        (
            "NumberSequence",
            &[("new", |_, args| new_number_sequence(args))],
        ),
        (
            "NumberSequenceKeypoint",
            &[("new", |_, args| {
                Ok(Value::NumberSequenceKeypoint(NumberSequenceKeypoint {
                    time: number_at(args, 0)?,
                    value: number_at(args, 1)?,
                    envelope: float(args, 2)?,
                }))
            })],
        ),
        (
            "ColorSequence",
            &[("new", |_, args| new_color_sequence(args))],
        ),
        (
            "ColorSequenceKeypoint",
            &[("new", |_, args| {
                Ok(Value::ColorSequenceKeypoint(ColorSequenceKeypoint {
                    time: number_at(args, 0)?,
                    color: color_at(args, 1)?,
                }))
            })],
        ),
        (
            "Font",
            &[
                ("new", |shared, args| font(shared, args, args.string(0)?)),
                ("fromEnum", font_from_enum),
                ("fromName", font_from_name),
                ("fromId", |shared, args| {
                    let id = args.number(0)?;
                    font(shared, args, format!("rbxassetid://{id}"))
                }),
            ],
        ),
        ("TweenInfo", &[("new", new_tween_info)]),
        (
            "UDim",
            &[("new", |_, args| Ok(Value::UDim(udim(args, 0)?)))],
        ),
        (
            "UDim2",
            &[
                ("new", |_, args| new_udim2(args)),
                ("fromScale", |_, args| {
                    let axis = |index| {
                        Ok::<UDim, mlua::Error>(UDim {
                            scale: float(args, index)?,
                            offset: 0,
                        })
                    };
                    Ok(Value::UDim2(UDim2 {
                        x: axis(0)?,
                        y: axis(1)?,
                    }))
                }),
                ("fromOffset", |_, args| {
                    let axis = |index| {
                        Ok::<UDim, mlua::Error>(UDim {
                            scale: 0.0,
                            offset: args.number_or(index, 0.0)? as i32,
                        })
                    };
                    Ok(Value::UDim2(UDim2 {
                        x: axis(0)?,
                        y: axis(1)?,
                    }))
                }),
            ],
        ),
        (
            "Color3",
            &[
                ("fromHSV", |_, args| {
                    let hsv = [float(args, 0)?, float(args, 1)?, float(args, 2)?];
                    Ok(Value::Color3(from_hsv(hsv)))
                }),
                ("fromHex", |_, args| match from_hex(&args.string(0)?) {
                    Some(color) => Ok(Value::Color3(color)),
                    None => fail("Unable to convert characters to hex value"),
                }),
            ],
        ),
    ];
    for (type_name, makers) in all {
        let table = match libraries.raw_get::<Option<Table>>(type_name)? {
            Some(table) => table,
            None => library(lua, Vec::new())?,
        };
        for &(name, make) in makers {
            let s = shared.clone();
            let function = guard(lua, name, move |lua, args| s.to_lua(lua, &make(&s, &args)?))?;
            table.raw_set(name, function)?;
        }
        libraries.raw_set(type_name, table)?;
    }
    // The older way to ask for a colour's hue.
    let color3: Table = libraries.raw_get("Color3")?;
    let to_hsv = guard(lua, "toHSV", |_, args| {
        let [h, s, v] = to_hsv(color_at(&args, 0)?).map(f64::from);
        Ok((h, s, v))
    })?;
    color3.raw_set("toHSV", to_hsv)
}
