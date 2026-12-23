//! `BrickColor`: the older palette of named colours. A value is `Value::Other` holding
//! the `rbx_types` colour, as the place loader keeps one.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_classdata::{brick_color_rgb, nearest_brick_color, opaque, palette_brick_color};
use placewright_core::Value;
use rbx_types::{BrickColor, Variant};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::{float, from_lua, library, random};

/// What a name or a number nobody knows gives.
const DEFAULT: BrickColor = BrickColor::MediumStoneGrey;

/// How many colours the palette has.
const PALETTE_SIZE: u64 = 128;

/// A field of a colour, or `None` if it has no such field.
pub(crate) fn field(color: BrickColor, key: &str) -> Option<Value> {
    let rgb = brick_color_rgb(color);
    let number = |n: f32| Value::Number(f64::from(n));
    Some(match key {
        "Name" | "name" => Value::string(color.to_string()),
        "Number" | "number" => Value::Number(f64::from(color as u16)),
        "Color" => Value::Color3(rgb),
        "r" => number(rgb[0]),
        "g" => number(rgb[1]),
        "b" => number(rgb[2]),
        _ => return None,
    })
}

/// `BrickColor.new` in each of its forms: a name, a number, a colour, or its three
/// channels.
fn new(args: &Args) -> mlua::Result<BrickColor> {
    if args.all().len() >= 3 {
        return Ok(nearest_brick_color([
            float(args, 0)?,
            float(args, 1)?,
            float(args, 2)?,
        ]));
    }
    match from_lua(args.get(0)) {
        Ok(Value::Color3(color)) => Ok(nearest_brick_color(color)),
        Ok(Value::Number(n)) => {
            let whole = n.fract() == 0.0 && (0.0..=f64::from(u16::MAX)).contains(&n);
            let found = whole.then(|| BrickColor::from_number(n as u16));
            Ok(found.flatten().unwrap_or(DEFAULT))
        }
        Ok(Value::String(name)) => Ok(BrickColor::from_name(&name).unwrap_or(DEFAULT)),
        _ => args.bad(0, "string"),
    }
}

/// Adds the constructors.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, libraries: &Table) -> mlua::Result<()> {
    let table = library(lua, Vec::new())?;
    let made = |shared: &Shared, lua: &Lua, color| -> mlua::Result<LuaValue> {
        shared.to_lua(lua, &opaque(&Variant::BrickColor(color)))
    };
    for name in ["new", "New"] {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| made(&s, lua, new(&args)?))?;
        table.raw_set(name, function)?;
    }
    for name in ["random", "Random"] {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, _| {
            let index = random::below(&s, PALETTE_SIZE) as usize;
            made(&s, lua, palette_brick_color(index).unwrap_or(DEFAULT))
        })?;
        table.raw_set(name, function)?;
    }
    let s = shared.clone();
    let palette = guard(lua, "palette", move |lua, args| {
        let index = args.number(0)?;
        let known = (index >= 0.0).then(|| palette_brick_color(index as usize));
        match known.flatten() {
            Some(color) => made(&s, lua, color),
            None => fail("BrickColor.palette: the index must be from 0 to 127"),
        }
    })?;
    table.raw_set("palette", palette)?;
    let named: [(&'static str, &str); 8] = [
        ("White", "White"),
        ("Gray", "Medium stone grey"),
        ("DarkGray", "Dark stone grey"),
        ("Black", "Black"),
        ("Red", "Bright red"),
        ("Yellow", "Bright yellow"),
        ("Green", "Dark green"),
        ("Blue", "Bright blue"),
    ];
    for (name, color) in named {
        let (s, color) = (shared.clone(), BrickColor::from_name(color));
        let function = guard(lua, name, move |lua, _| {
            made(&s, lua, color.unwrap_or(DEFAULT))
        })?;
        table.raw_set(name, function)?;
    }
    libraries.raw_set("BrickColor", table)
}
