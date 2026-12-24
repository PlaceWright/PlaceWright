//! The methods of `EditableImage`: what they take, and what goes wrong. The drawing
//! itself is beside this file.

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::picture::{Area, Canvas};
use placewright_core::Value;
use placewright_mesh::Mesh;

use super::draw::{self, Placed, Source};
use super::paint::{Paint, Rgba, ALPHA_BLEND, DEFAULT, OVERWRITE};
use super::project::{self, Projector};
use super::{canvas, canvas_given};
use crate::runtime::call::{cannot_cast, fail, instance_of, missing, or_fail, Args, Method};
use crate::runtime::Shared;
use crate::solid::{editable, item, number, table};
use crate::values::from_lua;

const COMBINE: &str = "ImageCombineType";
const ALPHA: &str = "ImageAlphaType";

/// `ResamplerMode.Pixelated`.
const PIXELATED: u32 = 1;

pub(super) const METHODS: &[(&str, Method)] = &[
    ("DrawCircle", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let (middle, radius) = (pair(args, 1)?, args.cast_number(2)?.trunc() as f32);
        let color = color(args, 3, 4)?;
        let paint = paint(s, args.get(5), args.get(7), OVERWRITE)?;
        draw::circle(&canvas, middle, radius, color, is_soft(s, args, 6)?, paint);
        none(lua)
    }),
    ("DrawLine", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let (from, to) = (pair(args, 1)?, pair(args, 2)?);
        let color = color(args, 3, 4)?;
        let paint = paint(s, args.get(5), args.get(7), OVERWRITE)?;
        draw::line(&canvas, from, to, color, is_soft(s, args, 6)?, paint);
        none(lua)
    }),
    ("DrawRectangle", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let (at, size) = (whole(pair(args, 1)?), whole(pair(args, 2)?));
        let color = color(args, 3, 4)?;
        let paint = paint(s, args.get(5), args.get(6), OVERWRITE)?;
        let is_in = |axis: usize| (0..i64::from(canvas.size()[axis])).contains(&at[axis]);
        if !is_in(0) || !is_in(1) {
            return fail("the position of the rectangle is outside the image");
        }
        draw::rectangle(&canvas, at, size, paint, |_, _| color);
        none(lua)
    }),
    ("DrawImage", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let at = whole(pair(args, 1)?);
        let source = Source::of(&*canvas_given(s, args.get(2), 2)?);
        let paint = paint(s, args.get(3), args.get(4), ALPHA_BLEND)?;
        draw::image(&canvas, at, &source, paint);
        none(lua)
    }),
    ("DrawImageTransformed", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let (position, scale) = (pair(args, 1)?, pair(args, 2)?);
        let rotation = args.cast_number(3)? as f32;
        let source = Source::of(&*canvas_given(s, args.get(4), 4)?);
        let mut placed = Placed {
            position,
            scale,
            rotation,
            pivot: source.size.map(|side| side as f32 / 2.0),
            is_nearest: false,
        };
        let mut paint = Paint {
            combine: ALPHA_BLEND,
            alpha: DEFAULT,
        };
        if let Some(options) = table(args.get(5))? {
            paint = brush(s, options, "CombineType")?;
            let mode = options.raw_get("SamplingMode")?;
            placed.is_nearest = numbered(s, &mode, "ResamplerMode", 0)? == PIXELATED;
            match options.raw_get("PivotPoint")? {
                LuaValue::Nil => {}
                given => placed.pivot = pair_of(&given)?,
            }
        }
        draw::transformed(&canvas, &source, &placed, paint);
        none(lua)
    }),
    ("DrawImageProjected", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let mesh = projected_on(s, args.get(1))?;
        let projector = projector(needed(args, 2)?)?;
        let brush_given = needed(args, 3)?;
        let decal = Source::of(&*canvas_given(s, &brush_given.raw_get("Decal")?, 3)?);
        let fade = number(brush_given, "FadeAngle")?.unwrap_or(90.0) as f32;
        let strength = number(brush_given, "BlendIntensity")?.unwrap_or(1.0) as f32;
        let shows = (fade.clamp(0.0, 90.0), strength.clamp(0.0, 1.0));
        let paint = brush(s, brush_given, "ColorBlendType")?;
        project::draw(&canvas, &mesh, &projector, &decal, shows, paint);
        none(lua)
    }),
    ("SampleImageProjected", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let mesh = projected_on(s, args.get(1))?;
        let texture = Source::of(&*canvas_given(s, args.get(2), 2)?);
        let projector = projector(needed(args, 3)?)?;
        let brush_given = needed(args, 4)?;
        let fade = number(brush_given, "FadeAngle")?.unwrap_or(180.0) as f32;
        let paint = brush(s, brush_given, "ColorBlendType")?;
        project::sample(&canvas, &mesh, &projector, &texture, fade.max(0.0), paint);
        none(lua)
    }),
    ("ReadPixelsBuffer", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let area = region(&canvas, args)?;
        let mut bytes = Vec::with_capacity(area.pixels() as usize * 4);
        let rgba = canvas.rgba();
        for row in rows(&canvas, area) {
            bytes.extend_from_slice(&rgba[row]);
        }
        lua.create_buffer(bytes)?.into_lua_multi(lua)
    }),
    ("WritePixelsBuffer", |lua, s, this, args| {
        let canvas = canvas(s, this)?;
        let area = region(&canvas, args)?;
        let given = match args.get(3) {
            LuaValue::Nil => return missing(3),
            LuaValue::Buffer(given) => given.to_vec(),
            other => return cannot_cast(other, "buffer"),
        };
        let wanted = area.pixels() as usize * 4;
        if given.len() != wanted {
            return fail(format!(
                "the buffer has {} bytes, and pixels of this size take {wanted}",
                given.len()
            ));
        }
        canvas.change(&[area], |rgba| {
            let wide = area.size[0] as usize * 4;
            for (row, from) in rows(&canvas, area).zip(given.chunks_exact(wide)) {
                rgba[row].copy_from_slice(from);
            }
        });
        none(lua)
    }),
];

fn none(lua: &Lua) -> mlua::Result<MultiValue> {
    ().into_lua_multi(lua)
}

pub(in crate::solid) fn pair_of(given: &LuaValue) -> mlua::Result<[f32; 2]> {
    match from_lua(given) {
        Ok(Value::Vector2(pair)) => Ok(pair),
        _ => cannot_cast(given, "Vector2"),
    }
}

fn pair(args: &Args, n: usize) -> mlua::Result<[f32; 2]> {
    match args.get(n) {
        LuaValue::Nil => missing(n),
        given => pair_of(given),
    }
}

/// The pixel a point is in.
fn whole(at: [f32; 2]) -> [i64; 2] {
    at.map(|n| n.floor() as i64)
}

/// The colour an argument is, with the transparency of another, 0 if it is not given.
fn color(args: &Args, n: usize, transparency: usize) -> mlua::Result<Rgba> {
    let [red, green, blue] = match from_lua(args.get(n)) {
        Ok(Value::Color3(color)) => color,
        Ok(Value::Nil) => return missing(n),
        _ => return cannot_cast(args.get(n), "Color3"),
    };
    let clear = match args.get(transparency) {
        LuaValue::Nil => 0.0,
        _ => args.cast_number(transparency)? as f32,
    };
    Ok([red, green, blue, 1.0 - clear.clamp(0.0, 1.0)])
}

/// The number of the item an argument is of an enum.
fn numbered(s: &Shared, given: &LuaValue, of: &str, otherwise: u32) -> mlua::Result<u32> {
    Ok(match item(s, given, of)? {
        Some(Value::Enum(item)) => item.value,
        _ => otherwise,
    })
}

fn paint(s: &Shared, combine: &LuaValue, alpha: &LuaValue, otherwise: u32) -> mlua::Result<Paint> {
    Ok(Paint {
        combine: numbered(s, combine, COMBINE, otherwise)?,
        alpha: numbered(s, alpha, ALPHA, DEFAULT)?,
    })
}

/// What a table of options says of how to combine, the colour's under `name`.
fn brush(s: &Shared, options: &Table, name: &str) -> mlua::Result<Paint> {
    let (combine, alpha) = (options.raw_get(name)?, options.raw_get("AlphaBlendType")?);
    paint(s, &combine, &alpha, ALPHA_BLEND)
}

/// Whether edges are soft, as they are unless `AntiAliasing.Disabled` is given.
fn is_soft(s: &Shared, args: &Args, n: usize) -> mlua::Result<bool> {
    Ok(numbered(s, args.get(n), "AntiAliasing", 1)? == 1)
}

fn needed(args: &Args, n: usize) -> mlua::Result<&Table> {
    match table(args.get(n))? {
        Some(table) => Ok(table),
        None => missing(n),
    }
}

/// The mesh an image is thrown onto.
fn projected_on(s: &Shared, given: &LuaValue) -> mlua::Result<Mesh> {
    let Some(id) = instance_of(given) else {
        return cannot_cast(given, "Object");
    };
    if s.model.borrow().is_a(id, "WrapTextureTransfer") == Ok(true) {
        return fail("the WrapTextureTransfer has no projection data prepared");
    }
    editable::copy_of(s, id).map(|mesh| mesh.to_mesh())
}

fn projector(given: &Table) -> mlua::Result<Projector> {
    let vector = |name: &str| {
        let value: LuaValue = given.raw_get(name)?;
        match from_lua(&value) {
            Ok(Value::Vector3(v)) => Ok(v),
            Ok(Value::Nil) => fail(format!("the projection has no {name}")),
            _ => cannot_cast(&value, "Vector3"),
        }
    };
    let (direction, position) = (vector("Direction")?, vector("Position")?);
    let (size, up) = (vector("Size")?, vector("Up")?);
    or_fail(Projector::new(direction, position, size, up))
}

/// The rectangle of pixels the first two arguments are, all of it in the image.
fn region(canvas: &Canvas, args: &Args) -> mlua::Result<Area> {
    let (at, size) = (whole(pair(args, 1)?), whole(pair(args, 2)?));
    let fits = |axis: usize| {
        let most = i64::from(canvas.size()[axis]);
        let is_in = (0..=most).contains(&at[axis]) && (1..=most).contains(&size[axis]);
        is_in && at[axis] + size[axis] <= most
    };
    if !fits(0) || !fits(1) {
        let [width, height] = canvas.size();
        return fail(format!(
            "the region is not inside the image, which is {width} by {height}"
        ));
    }
    Ok(Area {
        at: at.map(|n| n as u32),
        size: size.map(|n| n as u32),
    })
}

/// Where the bytes of each row of a rectangle are.
fn rows(canvas: &Canvas, area: Area) -> impl Iterator<Item = std::ops::Range<usize>> {
    let wide = canvas.size()[0] as usize * 4;
    let [left, right] = [area.at[0], area.end()[0]].map(|x| x as usize * 4);
    (area.at[1]..area.end()[1]).map(move |y| {
        let row = y as usize * wide;
        row + left..row + right
    })
}
