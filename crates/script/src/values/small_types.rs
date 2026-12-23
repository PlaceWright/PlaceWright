//! The small older types: `Axes`, `Faces`, `Ray`, `Vector2int16`, `Vector3int16` and
//! `SecurityCapabilities`. The core has no variant for them, so each is a `Value::Other`
//! that holds the `rbx_types` value, as the place loader keeps one.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_classdata::opaque;
use placewright_core::value::vector::{along, dot, length, sub};
use placewright_core::Value;
use rbx_types::{Axes, Faces, Ray, SecurityCapabilities, Variant, Vector2int16, Vector3};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::region::{variant, vector3int16};
use crate::values::value_methods::{Call, Out};
use crate::values::value_types::enum_number;
use crate::values::{float, from_lua, library, operand, Operand};

/// The faces by the number of their `Enum.NormalId` item, with the axis each is on.
const FACES: [(&str, Faces, Axes); 6] = [
    ("Right", Faces::RIGHT, Axes::X),
    ("Top", Faces::TOP, Axes::Y),
    ("Back", Faces::BACK, Axes::Z),
    ("Left", Faces::LEFT, Axes::X),
    ("Bottom", Faces::BOTTOM, Axes::Y),
    ("Front", Faces::FRONT, Axes::Z),
];
/// The axes by the number of their `Enum.Axis` item.
const AXES: [(&str, Axes); 3] = [("X", Axes::X), ("Y", Axes::Y), ("Z", Axes::Z)];

fn wide(v: &Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

pub(crate) fn ray(origin: [f32; 3], direction: [f32; 3]) -> Value {
    let v = |a: [f32; 3]| Vector3::new(a[0], a[1], a[2]);
    opaque(&Variant::Ray(Ray::new(v(origin), v(direction))))
}

fn vector2int16([x, y]: [i16; 2]) -> Value {
    opaque(&Variant::Vector2int16(Vector2int16::new(x, y)))
}

/// A number as a 16-bit integer: rounded down, and carried round past either end.
pub(crate) fn int16(n: f64) -> i16 {
    n.floor() as i64 as i16
}

/// A field of one of these values, or `None` if it has no such field.
pub(crate) fn field(value: &Value, key: &str) -> Option<Value> {
    Some(match variant(value)? {
        Variant::Axes(axes) => {
            let faces = FACES.iter().map(|(name, _, axis)| (*name, *axis));
            let (_, axis) = AXES.into_iter().chain(faces).find(|(n, _)| *n == key)?;
            Value::Bool(axes.contains(axis))
        }
        Variant::Faces(faces) => {
            let (_, face, _) = FACES.iter().find(|(name, ..)| *name == key)?;
            Value::Bool(faces.contains(*face))
        }
        Variant::Ray(found) => match key {
            "Origin" => Value::Vector3(wide(&found.origin)),
            "Direction" => Value::Vector3(wide(&found.direction)),
            "Unit" | "unit" => {
                let direction = wide(&found.direction);
                let size = length(direction);
                ray(wide(&found.origin), direction.map(|n| n / size))
            }
            _ => return None,
        },
        Variant::Vector2int16(v) => match key {
            "X" | "x" => Value::Number(f64::from(v.x)),
            "Y" | "y" => Value::Number(f64::from(v.y)),
            _ => return None,
        },
        _ => return None,
    })
}

/// What `tostring` gives for one of these values.
pub(crate) fn text(value: &Value) -> Option<String> {
    let three = |v: &Vector3| format!("{{{}, {}, {}}}", v.x, v.y, v.z);
    Some(match variant(value)? {
        Variant::Axes(axes) => {
            let on = AXES.iter().filter(|(_, axis)| axes.contains(*axis));
            on.map(|(name, _)| *name).collect::<Vec<_>>().join(", ")
        }
        Variant::Faces(faces) => {
            let on = FACES.iter().filter(|(_, face, _)| faces.contains(*face));
            on.map(|(name, ..)| *name).collect::<Vec<_>>().join(", ")
        }
        Variant::Ray(ray) => format!("{}, {}", three(&ray.origin), three(&ray.direction)),
        Variant::Vector2int16(v) => format!("{}, {}", v.x, v.y),
        Variant::SecurityCapabilities(held) => format!("{:#x}", held.bits()),
        _ => return None,
    })
}

/// Whether one of these values has a method of that name.
pub(crate) fn has_method(value: &Value, name: &str) -> bool {
    match variant(value) {
        Some(Variant::Ray(_)) => matches!(name, "ClosestPoint" | "Distance"),
        Some(Variant::SecurityCapabilities(_)) => matches!(name, "Add" | "Remove" | "Contains"),
        _ => false,
    }
}

/// Calls a method. `None` if the value has no such method.
pub(crate) fn call(shared: &Shared, call: &Call, value: &Value) -> mlua::Result<Option<Out>> {
    if !has_method(value, call.name) {
        return Ok(None);
    }
    Ok(match variant(value) {
        Some(Variant::Ray(ray)) => {
            let (origin, direction) = (wide(&ray.origin), wide(&ray.direction));
            let point = call.vector3(1)?;
            // Nothing behind the origin is on the ray.
            let share = dot(sub(point, origin), direction).max(0.0);
            let nearest = along(origin, direction, share);
            Some(if call.name == "Distance" {
                Out::Number(f64::from(length(sub(point, nearest))))
            } else {
                Out::Value(Value::Vector3(nearest))
            })
        }
        Some(Variant::SecurityCapabilities(held)) => {
            let given = capabilities(shared, call.args, 2)?;
            let bits = match call.name {
                "Contains" => return Ok(Some(Out::Bool(held.bits() & given == given))),
                "Add" => held.bits() | given,
                _ => held.bits() & !given,
            };
            Some(Out::Value(of_bits(bits)))
        }
        _ => None,
    })
}

fn of_bits(bits: u64) -> Value {
    opaque(&Variant::SecurityCapabilities(
        SecurityCapabilities::from_bits(bits),
    ))
}

/// The capabilities named from an argument on, as bits: items, or whole sets.
fn capabilities(shared: &Shared, args: &Args, first: usize) -> mlua::Result<u64> {
    let mut bits = 0;
    for index in first..args.all().len() {
        let given = from_lua(args.get(index)).ok();
        bits |= match given.as_ref().and_then(variant) {
            Some(Variant::SecurityCapabilities(held)) => held.bits(),
            _ => match enum_number(shared, args.get(index), "SecurityCapability") {
                Some(number) if number < u64::BITS => 1 << number,
                _ => return args.bad(index, "SecurityCapability"),
            },
        };
    }
    Ok(bits)
}

/// `+`, `-`, `*` and `/` of `Vector2int16` and `Vector3int16`: between two of a kind, and
/// `*` and `/` by a number. `None` if the operands are neither.
pub(crate) fn arithmetic(
    name: &str,
    left: &LuaValue,
    right: &LuaValue,
) -> mlua::Result<Option<Value>> {
    let parts = |value: &LuaValue| -> Option<Vec<i16>> {
        match variant(&from_lua(value).ok()?)? {
            Variant::Vector2int16(v) => Some(vec![v.x, v.y]),
            Variant::Vector3int16(v) => Some(vec![v.x, v.y, v.z]),
            _ => None,
        }
    };
    let Some(a) = parts(left) else {
        return Ok(None);
    };
    let scales = matches!(name, "mul" | "div");
    let b: Vec<f64> = match (parts(right), operand(right)) {
        (Some(b), _) if b.len() == a.len() => b.into_iter().map(f64::from).collect(),
        (None, Operand::Number(n)) if scales => vec![f64::from(n); a.len()],
        _ => return Ok(None),
    };
    let mut out = Vec::with_capacity(a.len());
    for (&a, b) in a.iter().zip(b) {
        let a = f64::from(a);
        out.push(match name {
            "add" => int16(a + b),
            "sub" => int16(a - b),
            "mul" => int16(a * b),
            "div" if b == 0.0 => return fail("attempt to divide by zero"),
            // Whole division drops the fraction.
            "div" => (a / b).trunc() as i64 as i16,
            _ => return Ok(None),
        });
    }
    Ok(Some(match out[..] {
        [x, y] => vector2int16([x, y]),
        [x, y, z] => vector3int16([x, y, z]),
        _ => return Ok(None),
    }))
}

fn new_axes(shared: &Shared, args: &Args) -> mlua::Result<Value> {
    let mut axes = Axes::empty();
    for (index, given) in args.all().iter().enumerate() {
        let axis = enum_item(shared, given, "Axis").and_then(|n| AXES.get(n).map(|(_, a)| *a));
        let face = enum_item(shared, given, "NormalId").and_then(|n| FACES.get(n).map(|f| f.2));
        match axis.or(face) {
            Some(axis) => axes = axes.union(axis),
            None => return args.bad(index, "Axis"),
        }
    }
    Ok(opaque(&Variant::Axes(axes)))
}

fn new_faces(shared: &Shared, args: &Args) -> Value {
    let given = args.all().iter();
    let faces = given
        .filter_map(|given| FACES.get(enum_item(shared, given, "NormalId")?))
        .fold(Faces::empty(), |faces, (_, face, _)| faces.union(*face));
    opaque(&Variant::Faces(faces))
}

/// The number of an item given as the item itself, and not as a name or a number.
pub(crate) fn enum_item(shared: &Shared, value: &LuaValue, enum_name: &str) -> Option<usize> {
    value.is_userdata().then_some(())?;
    Some(enum_number(shared, value, enum_name)? as usize)
}

fn vector_or_zero(args: &Args, index: usize) -> mlua::Result<[f32; 3]> {
    match operand(args.get(index)) {
        Operand::Vector3(v) => Ok(v),
        _ if args.get(index).is_nil() => Ok([0.0; 3]),
        _ => args.bad(index, "Vector3"),
    }
}

/// Adds the constructors to the libraries.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, libraries: &Table) -> mlua::Result<()> {
    type Make = fn(&Shared, &Args) -> mlua::Result<Value>;
    let all: [(&'static str, &'static str, Make); 7] = [
        ("Axes", "new", new_axes),
        ("Faces", "new", |shared, args| Ok(new_faces(shared, args))),
        ("Ray", "new", |_, args| {
            Ok(ray(vector_or_zero(args, 0)?, vector_or_zero(args, 1)?))
        }),
        ("Vector2int16", "new", |_, args| {
            let part = |index| Ok::<_, mlua::Error>(int16(f64::from(float(args, index)?)));
            Ok(vector2int16([part(0)?, part(1)?]))
        }),
        ("Vector3int16", "new", |_, args| {
            let part = |index| Ok::<_, mlua::Error>(int16(f64::from(float(args, index)?)));
            Ok(vector3int16([part(0)?, part(1)?, part(2)?]))
        }),
        ("SecurityCapabilities", "new", |shared, args| {
            Ok(of_bits(capabilities(shared, args, 0)?))
        }),
        // No script here is in a sandbox, so each has every capability there is.
        ("SecurityCapabilities", "fromCurrent", |shared, _| {
            let model = shared.model.borrow();
            let all = model.class_db().enum_info("SecurityCapability");
            let items = all.into_iter().flat_map(|all| all.items());
            let numbers = items.map(|item| item.value).filter(|n| *n < u64::BITS);
            Ok(of_bits(numbers.fold(0, |bits, number| bits | 1 << number)))
        }),
    ];
    for (type_name, name, make) in all {
        let table = match libraries.raw_get::<Option<Table>>(type_name)? {
            Some(table) => table,
            None => library(lua, Vec::new())?,
        };
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| s.to_lua(lua, &make(&s, &args)?))?;
        table.raw_set(name, function)?;
        libraries.raw_set(type_name, table)?;
    }
    Ok(())
}
