//! The methods of a `WireframeHandleAdornment`, which draw lines and labels into it.

use std::cell::{Ref, RefCell};
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::adorn::{WireMark, WireShape, Wires, WIREFRAME};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{add_methods, cannot_cast, missing, Args, Method};
use crate::runtime::Shared;
use crate::values::from_lua;

const METHODS: [(&str, Method); 5] = [
    ("AddLine", add_line),
    ("AddLines", add_lines),
    ("AddPath", add_path),
    ("AddText", add_text),
    ("Clear", clear),
];

/// How high a label is unless told, in pixels.
const TEXT_SIZE: f64 = 12.0;

/// What has been drawn into each.
#[derive(Default)]
pub(crate) struct WireState(RefCell<Wires>);

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    METHODS.iter().map(|(name, _)| (*name, WIREFRAME))
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, WIREFRAME, &METHODS)
}

/// What is drawn into each that is still there.
pub(crate) fn wires(shared: &Shared) -> Ref<'_, Wires> {
    if !shared.wires.0.borrow().is_empty() {
        let model = shared.model.borrow();
        let mut wires = shared.wires.0.borrow_mut();
        wires.retain(|id, _| model.contains(*id));
    }
    shared.wires.0.borrow()
}

/// Adds shapes as the adornment's properties are now.
fn add(s: &Shared, id: InstanceId, shapes: impl IntoIterator<Item = WireShape>) -> Done {
    let model = s.model.borrow();
    let of = model.read(id);
    let color = of.color("Color3", [1.0; 3]);
    let transparency = of.number_or_infinite("Transparency", 0.0);
    let thickness = of.number("Thickness", 1.0);
    let marks = shapes.into_iter().map(|shape| WireMark {
        shape,
        color,
        transparency,
        thickness,
    });
    let mut wires = s.wires.0.borrow_mut();
    wires.entry(id).or_default().extend(marks);
    Ok(MultiValue::new())
}

type Done = mlua::Result<MultiValue>;

/// The `Vector3`s of the array that is argument `n`.
fn points(args: &Args, n: usize) -> mlua::Result<Vec<[f32; 3]>> {
    let table = match args.get(n) {
        LuaValue::Table(table) => table,
        LuaValue::Nil => return missing(n),
        other => return cannot_cast(other, "Array"),
    };
    let point = |value: mlua::Result<LuaValue>| {
        let value = value?;
        match from_lua(&value) {
            Ok(Value::Vector3(at)) => Ok(at),
            _ => cannot_cast(&value, "Vector3"),
        }
    };
    table.sequence_values().map(point).collect()
}

fn line(from: [f32; 3], to: [f32; 3]) -> WireShape {
    WireShape::Line { from, to }
}

fn add_line(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> Done {
    let shape = line(args.cast_vector3(1)?, args.cast_vector3(2)?);
    add(s, id, [shape])
}

/// A last point with no other to go with is left out.
fn add_lines(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> Done {
    let points = points(args, 1)?;
    add(
        s,
        id,
        points.chunks_exact(2).map(|ends| line(ends[0], ends[1])),
    )
}

fn add_path(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> Done {
    let points = points(args, 1)?;
    let looped = !matches!(args.get(2), LuaValue::Nil | LuaValue::Boolean(false));
    let back = match points[..] {
        [first, _, .., last] if looped => Some(line(last, first)),
        _ => None,
    };
    let along = points.windows(2).map(|ends| line(ends[0], ends[1]));
    add(s, id, along.chain(back))
}

fn add_text(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> Done {
    let at = args.cast_vector3(1)?;
    let text = args.cast_string(2)?.into();
    let size = args.number_or(3, TEXT_SIZE)?.trunc() as f32;
    add(s, id, [WireShape::Text { at, text, size }])
}

fn clear(_: &Lua, s: &Shared, id: InstanceId, _: &Args) -> Done {
    s.wires.0.borrow_mut().remove(&id);
    Ok(MultiValue::new())
}
