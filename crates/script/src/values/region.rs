//! `Region3`, `Region3int16` and `Vector3int16`: the values the terrain's methods take.
//!
//! The core has no variant for them, so they are `Value::Other` holding the
//! `rbx_types` value, as the place loader keeps a value of a type the core lacks.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_classdata::opaque;
use placewright_core::value::CFrame;
use placewright_core::Value;
use rbx_types::{Region3, Region3int16, Variant, Vector3, Vector3int16};

use crate::runtime::call::{cannot_cast, fail, guard, missing, not_its_method, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, library};

/// The `rbx_types` value a `Value::Other` holds, if it holds one.
pub(crate) fn variant(value: &Value) -> Option<&Variant> {
    match value {
        Value::Other(other) => placewright_classdata::other_variant(other),
        _ => None,
    }
}

pub(crate) fn region3(min: [f32; 3], max: [f32; 3]) -> Value {
    let v = |a: [f32; 3]| Vector3::new(a[0], a[1], a[2]);
    opaque(&Variant::Region3(Region3::new(v(min), v(max))))
}

pub(crate) fn vector3int16(v: [i16; 3]) -> Value {
    opaque(&Variant::Vector3int16(Vector3int16::new(v[0], v[1], v[2])))
}

pub(crate) fn region3int16(min: [i16; 3], max: [i16; 3]) -> Value {
    let v = |a: [i16; 3]| Vector3int16::new(a[0], a[1], a[2]);
    opaque(&Variant::Region3int16(Region3int16::new(v(min), v(max))))
}

/// The corners of a `Region3`.
pub(crate) fn region3_of(value: &Value) -> Option<([f32; 3], [f32; 3])> {
    match variant(value)? {
        Variant::Region3(r) => Some(([r.min.x, r.min.y, r.min.z], [r.max.x, r.max.y, r.max.z])),
        _ => None,
    }
}

/// A field of one of these values, or `None` if it has no such field.
pub(crate) fn field(value: &Value, key: &str) -> Option<Value> {
    let int = |n: i16| Value::Number(f64::from(n));
    let v16 = |v: &Vector3int16| vector3int16([v.x, v.y, v.z]);
    match (variant(value)?, key) {
        (Variant::Vector3int16(v), "X" | "x") => Some(int(v.x)),
        (Variant::Vector3int16(v), "Y" | "y") => Some(int(v.y)),
        (Variant::Vector3int16(v), "Z" | "z") => Some(int(v.z)),
        (Variant::Region3int16(r), "Min") => Some(v16(&r.min)),
        (Variant::Region3int16(r), "Max") => Some(v16(&r.max)),
        (Variant::Region3(r), "CFrame") => {
            let centre = [
                (r.min.x + r.max.x) / 2.0,
                (r.min.y + r.max.y) / 2.0,
                (r.min.z + r.max.z) / 2.0,
            ];
            Some(Value::CFrame(CFrame::from_position(centre)))
        }
        (Variant::Region3(r), "Size") => Some(Value::Vector3([
            r.max.x - r.min.x,
            r.max.y - r.min.y,
            r.max.z - r.min.z,
        ])),
        (Variant::BrickColor(color), _) => crate::values::brick_color::field(*color, key),
        _ => None,
    }
}

/// What `tostring` gives for one of these values.
pub(crate) fn text(value: &Value) -> Option<String> {
    let v16 = |v: &Vector3int16| format!("{}, {}, {}", v.x, v.y, v.z);
    let v3 = |v: &Vector3| format!("{}, {}, {}", v.x, v.y, v.z);
    Some(match variant(value)? {
        Variant::Vector3int16(v) => v16(v),
        Variant::BrickColor(color) => color.to_string(),
        Variant::Region3int16(r) => format!("{}; {}", v16(&r.min), v16(&r.max)),
        // The centre as a frame's twelve numbers, then the size.
        Variant::Region3(r) => {
            let centre = Vector3::new(
                (r.min.x + r.max.x) / 2.0,
                (r.min.y + r.max.y) / 2.0,
                (r.min.z + r.max.z) / 2.0,
            );
            let size = Vector3::new(r.max.x - r.min.x, r.max.y - r.min.y, r.max.z - r.min.z);
            format!("{}, 1, 0, 0, 0, 1, 0, 0, 0, 1; {}", v3(&centre), v3(&size))
        }
        _ => return None,
    })
}

/// Whether a value of this kind has a method of that name.
pub(crate) fn has_method(value: &Value, name: &str) -> bool {
    matches!(variant(value), Some(Variant::Region3(_))) && name == "ExpandToGrid"
}

/// Whether a script value has a method of that name.
pub(crate) fn is_method(value: &LuaValue, name: &str) -> bool {
    from_lua(value).is_ok_and(|value| has_method(&value, name))
}

/// Calls a method: `Region3:ExpandToGrid(resolution)`, the region grown outwards to
/// the nearest multiples of the resolution.
pub(crate) fn call(name: &str, this: &LuaValue, resolution: &LuaValue) -> mlua::Result<Value> {
    let Some((min, max)) = from_lua(this).ok().as_ref().and_then(region3_of) else {
        return not_its_method(name);
    };
    let step = match resolution {
        LuaValue::Integer(n) => *n as f32,
        LuaValue::Number(n) => *n as f32,
        LuaValue::Nil => return missing(2),
        other => return cannot_cast(other, "float"),
    };
    if step.is_nan() || step <= 0.0 {
        return fail("Resolution has to be a positive number");
    }
    Ok(region3(
        min.map(|n| (n / step).floor() * step),
        max.map(|n| (n / step).ceil() * step),
    ))
}

fn vector3_or_zero(args: &Args, index: usize) -> [f32; 3] {
    match from_lua(args.get(index)) {
        Ok(Value::Vector3(v)) => v,
        _ => [0.0; 3],
    }
}

fn vector3int16_or_zero(args: &Args, index: usize) -> [i16; 3] {
    match from_lua(args.get(index)).ok().as_ref().and_then(variant) {
        Some(Variant::Vector3int16(v)) => [v.x, v.y, v.z],
        _ => [0; 3],
    }
}

/// Adds the constructors of `Region3` and `Region3int16`.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, libraries: &Table) -> mlua::Result<()> {
    let value = |name, make: fn(&Args) -> mlua::Result<Value>| {
        let s = shared.clone();
        guard(lua, name, move |lua, args| s.to_lua(lua, &make(&args)?))
    };
    let region = library(
        lua,
        vec![(
            "new",
            value("new", |args| {
                Ok(region3(vector3_or_zero(args, 0), vector3_or_zero(args, 1)))
            })?,
        )],
    )?;
    let region16 = library(
        lua,
        vec![(
            "new",
            value("new", |args| {
                Ok(region3int16(
                    vector3int16_or_zero(args, 0),
                    vector3int16_or_zero(args, 1),
                ))
            })?,
        )],
    )?;
    libraries.raw_set("Region3", region)?;
    libraries.raw_set("Region3int16", region16)
}
