//! Tree values as script values: conversion, constructors, fields, arithmetic, enums.

mod arithmetic;
pub(crate) mod brick_color;
pub(crate) mod date_time;
pub(crate) mod enums;
pub(crate) mod json;
mod locales;
pub(crate) mod random;
pub(crate) mod records;
pub(crate) mod region;
pub(crate) mod small_types;
pub(crate) mod value_methods;
pub(crate) mod value_types;

use std::rc::Rc;

use mlua::{AnyUserData, Function, Lua, Table, UserData, UserDataFields, UserDataMethods};
use mlua::{Value as LuaValue, Variadic};
use placewright_core::value::vector::length;
use placewright_core::value::{CFrame, OtherValue};
use placewright_core::{EnumKey, Value};

use crate::instance::InstanceRef;
use crate::runtime::call::{fail, guard, key_text, Args};
use crate::runtime::signal::{ConnectionRef, SignalRef};
use crate::runtime::Shared;

pub(crate) use arithmetic::{operand, Operand};
pub(crate) use enums::{enum_item, EnumRef};

/// A value that has no Luau type of its own, such as a `CFrame` or an enum item. A
/// `Vector3` is Luau's own vector and is never in one.
pub(crate) struct ValueData(pub(crate) Value);

/// Takes the named metamethods of a userdata type from the glue, and names the type
/// for Luau's own error messages.
pub(crate) fn glue_meta<T, F: UserDataFields<T>>(
    fields: &mut F,
    kind: &'static str,
    type_name: &'static str,
    names: &[&str],
) {
    fields.add_meta_field("__type", type_name);
    for name in names {
        let name = (*name).to_owned();
        fields.add_meta_field_with(name.clone(), move |lua| {
            let meta: Table = lua.named_registry_value(crate::META_KEY)?;
            meta.raw_get::<Table>(kind)?.raw_get::<LuaValue>(name)
        });
    }
}

fn shared_of(lua: &Lua) -> Option<Rc<Shared>> {
    lua.app_data_ref::<Rc<Shared>>()
        .map(|shared| shared.clone())
}

impl UserData for ValueData {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        let names = [
            "__index",
            "__newindex",
            "__add",
            "__sub",
            "__mul",
            "__div",
            "__idiv",
            "__unm",
        ];
        glue_meta(fields, "value", "userdata", &names);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_function("__eq", |_, (a, b): (AnyUserData, AnyUserData)| {
            Ok(match (a.borrow::<ValueData>(), b.borrow::<ValueData>()) {
                (Ok(a), Ok(b)) => a.0 == b.0,
                _ => false,
            })
        });
        methods.add_meta_method("__tostring", |lua, this, ()| {
            Ok(value_text(shared_of(lua).as_deref(), &this.0))
        });
    }
}

/// A tree value as a script value.
pub(crate) fn to_lua(shared: &Shared, lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
    Ok(match value {
        Value::Nil | Value::Instance(None) => LuaValue::Nil,
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Int(n) => LuaValue::Number(*n as f64),
        Value::Number(n) => LuaValue::Number(*n),
        Value::String(text) => LuaValue::String(lua.create_string(&**text)?),
        Value::Bytes(bytes) => LuaValue::String(lua.create_string(&**bytes)?),
        Value::Vector3([x, y, z]) => LuaValue::Vector(mlua::Vector::new(*x, *y, *z)),
        // A part with none of its own has nothing there.
        Value::PhysicalProperties(None) => LuaValue::Nil,
        Value::Instance(Some(id)) => shared.instance(lua, *id)?,
        Value::Enum(item) => LuaValue::UserData(enum_item(shared, lua, item)?),
        Value::Other(other) if other.payload::<Carried>().is_some() => {
            let carried = other.payload::<Carried>();
            carried.map_or(LuaValue::Nil, |Carried(value)| value.clone())
        }
        other => match crate::characters::describe::emote_table(lua, other)? {
            Some(table) => LuaValue::Table(table),
            None => LuaValue::UserData(lua.create_userdata(ValueData(other.clone()))?),
        },
    })
}

/// A script value as a tree value. Fails with the value's type name for a table,
/// function, thread or other value the tree cannot hold.
pub(crate) fn from_lua(value: &LuaValue) -> Result<Value, &'static str> {
    match value {
        LuaValue::Nil => Ok(Value::Nil),
        LuaValue::Boolean(b) => Ok(Value::Bool(*b)),
        LuaValue::Integer(n) => Ok(Value::Number(*n as f64)),
        LuaValue::Number(n) => Ok(Value::Number(*n)),
        LuaValue::String(text) => Ok(match text.to_str() {
            Ok(text) => Value::string(&*text),
            Err(_) => Value::Bytes(Rc::from(&*text.as_bytes())),
        }),
        LuaValue::Vector(v) => Ok(Value::Vector3([v.x(), v.y(), v.z()])),
        LuaValue::UserData(data) => {
            if let Ok(instance) = data.borrow::<InstanceRef>() {
                Ok(Value::Instance(Some(instance.id)))
            } else if let Ok(value) = data.borrow::<ValueData>() {
                Ok(value.0.clone())
            } else {
                Err("userdata")
            }
        }
        other => Err(other.type_name()),
    }
}

/// What `typeof` gives for a value.
pub(crate) fn script_type_name(value: &LuaValue) -> String {
    if let LuaValue::UserData(data) = value {
        if data.is::<InstanceRef>() {
            return "Instance".to_owned();
        }
        if let Ok(value) = data.borrow::<ValueData>() {
            return value.0.type_name().to_owned();
        }
        if let Some(name) = crate::world::params::type_name(data) {
            return name.to_owned();
        }
        if data.is::<SignalRef>() {
            return "RBXScriptSignal".to_owned();
        }
        if data.is::<ConnectionRef>() {
            return "RBXScriptConnection".to_owned();
        }
        if let Ok(node) = data.borrow::<EnumRef>() {
            return if node.0.is_some() { "Enum" } else { "Enums" }.to_owned();
        }
        if crate::instance::collections::is_collection(data) {
            return "Collection".to_owned();
        }
        if random::is_random(data) {
            return "Random".to_owned();
        }
    }
    match value {
        LuaValue::Integer(_) => "number".to_owned(),
        LuaValue::Vector(_) => "Vector3".to_owned(),
        other => other.type_name().to_owned(),
    }
}

pub(crate) fn join(numbers: &[f32]) -> String {
    let parts: Vec<String> = numbers.iter().map(|n| n.to_string()).collect();
    parts.join(", ")
}

/// What `tostring` gives for a value.
fn value_text(shared: Option<&Shared>, value: &Value) -> String {
    match value {
        Value::Vector2(v) => join(v),
        Value::Vector3(v) | Value::Color3(v) => join(v),
        Value::CFrame(frame) => {
            let mut numbers = frame.position.to_vec();
            numbers.extend(frame.rotation.iter().flatten());
            join(&numbers)
        }
        Value::UDim(u) => format!("{}, {}", u.scale, u.offset),
        Value::UDim2(u) => format!(
            "{{{}, {}}}, {{{}, {}}}",
            u.x.scale, u.x.offset, u.y.scale, u.y.offset
        ),
        Value::Enum(item) => {
            let name = shared.and_then(|shared| {
                let model = shared.model.try_borrow().ok()?;
                let item = model
                    .class_db()
                    .enum_item(&item.enum_name, EnumKey::Number(item.value))?;
                Some(item.name.to_string())
            });
            match name {
                Some(name) => format!("Enum.{}.{name}", item.enum_name),
                None => format!("Enum.{}.{}", item.enum_name, item.value),
            }
        }
        other => value_types::text(shared, other)
            .or_else(|| region::text(other))
            .or_else(|| small_types::text(other))
            .or_else(|| records::text(other))
            .or_else(|| crate::services::secret::text(other))
            .unwrap_or_else(|| other.type_name().to_owned()),
    }
}

fn number(n: f32) -> LuaValue {
    LuaValue::Number(f64::from(n))
}

/// The current name for an older, lower-case name of a field or a method, as the public
/// documentation lists them. Any other name is given back.
pub(crate) fn current_name<'a>(value: &Value, name: &'a str) -> &'a str {
    const VECTOR: &[(&str, &str)] = &[
        ("x", "X"),
        ("y", "Y"),
        ("z", "Z"),
        ("magnitude", "Magnitude"),
        ("unit", "Unit"),
        ("lerp", "Lerp"),
        ("dot", "Dot"),
        ("cross", "Cross"),
        ("isClose", "FuzzyEq"),
    ];
    const COLOR: &[(&str, &str)] = &[("r", "R"), ("g", "G"), ("b", "B"), ("lerp", "Lerp")];
    const FRAME: &[(&str, &str)] = &[
        ("p", "Position"),
        ("x", "X"),
        ("y", "Y"),
        ("z", "Z"),
        ("lookVector", "LookVector"),
        ("rightVector", "RightVector"),
        ("upVector", "UpVector"),
        ("lerp", "Lerp"),
        ("inverse", "Inverse"),
        ("toWorldSpace", "ToWorldSpace"),
        ("toObjectSpace", "ToObjectSpace"),
        ("pointToWorldSpace", "PointToWorldSpace"),
        ("pointToObjectSpace", "PointToObjectSpace"),
        ("vectorToWorldSpace", "VectorToWorldSpace"),
        ("vectorToObjectSpace", "VectorToObjectSpace"),
        ("components", "GetComponents"),
        ("toAxisAngle", "ToAxisAngle"),
        ("toEulerAngles", "ToEulerAngles"),
        ("toEulerAnglesXYZ", "ToEulerAnglesXYZ"),
        ("toEulerAnglesYXZ", "ToEulerAnglesYXZ"),
        ("toOrientation", "ToOrientation"),
    ];
    let names = match value {
        Value::Vector2(_) | Value::Vector3(_) => VECTOR,
        Value::Color3(_) => COLOR,
        Value::CFrame(_) => FRAME,
        Value::UDim2(_) => &[("lerp", "Lerp")],
        _ => &[],
    };
    let found = names.iter().find(|(older, _)| *older == name);
    found.map_or(name, |(_, current)| current)
}

/// A script's own value of any type, such as a table, carried through an event.
#[derive(PartialEq)]
struct Carried(LuaValue);

/// A value that is given to a listener as it is.
pub(crate) fn opaque_lua(value: LuaValue) -> Value {
    Value::Other(OtherValue::new("Variant", Carried(value)))
}

/// A field of a value, or `None` if the value has no such field.
pub(crate) fn field(
    shared: &Shared,
    lua: &Lua,
    value: &Value,
    key: &str,
) -> mlua::Result<Option<LuaValue>> {
    let key = current_name(value, key);
    let wrap = |value: Value| to_lua(shared, lua, &value).map(Some);
    Ok(match (value, key) {
        (Value::Vector3(v), "X") => Some(number(v[0])),
        (Value::Vector3(v), "Y") => Some(number(v[1])),
        (Value::Vector2(v), "X") => Some(number(v[0])),
        (Value::Vector2(v), "Y") => Some(number(v[1])),
        (Value::Vector3(v), "Z") => Some(number(v[2])),
        (Value::Vector3(v), "Magnitude") => Some(number(length(*v))),
        (Value::Vector2(v), "Magnitude") => Some(number(length(*v))),
        (Value::Vector3(v), "Unit") => {
            let size = length(*v);
            return wrap(Value::Vector3(v.map(|n| n / size)));
        }
        (Value::Vector2(v), "Unit") => {
            let size = length(*v);
            return wrap(Value::Vector2(v.map(|n| n / size)));
        }
        (Value::Color3(c), "R") => Some(number(c[0])),
        (Value::Color3(c), "G") => Some(number(c[1])),
        (Value::Color3(c), "B") => Some(number(c[2])),
        (Value::CFrame(frame), "Position") => return wrap(Value::Vector3(frame.position)),
        (Value::CFrame(frame), "Rotation") => {
            return wrap(Value::CFrame(frame.with_position([0.0; 3])))
        }
        (Value::CFrame(frame), "LookVector") => return wrap(Value::Vector3(frame.look_vector())),
        (Value::CFrame(frame), "RightVector" | "XVector") => {
            return wrap(Value::Vector3(frame.right_vector()))
        }
        (Value::CFrame(frame), "UpVector" | "YVector") => {
            return wrap(Value::Vector3(frame.up_vector()))
        }
        (Value::CFrame(frame), "ZVector") => return wrap(Value::Vector3(frame.back_vector())),
        (Value::CFrame(frame), "X") => Some(number(frame.position[0])),
        (Value::CFrame(frame), "Y") => Some(number(frame.position[1])),
        (Value::CFrame(frame), "Z") => Some(number(frame.position[2])),
        (Value::UDim(u), "Scale") => Some(number(u.scale)),
        (Value::UDim(u), "Offset") => Some(LuaValue::Number(f64::from(u.offset))),
        (Value::UDim2(u), "X") | (Value::UDim2(u), "Width") => return wrap(Value::UDim(u.x)),
        (Value::UDim2(u), "Y") | (Value::UDim2(u), "Height") => return wrap(Value::UDim(u.y)),
        (Value::Enum(item), "Value") => Some(LuaValue::Number(f64::from(item.value))),
        (Value::Enum(item), "Name") => {
            let model = shared.model.borrow();
            let found = model
                .class_db()
                .enum_item(&item.enum_name, EnumKey::Number(item.value));
            match found {
                Some(found) => Some(LuaValue::String(lua.create_string(&*found.name)?)),
                None => Some(LuaValue::String(lua.create_string("")?)),
            }
        }
        (Value::Enum(item), "EnumType") => Some(LuaValue::UserData(enums::enum_node(
            shared,
            lua,
            &item.enum_name,
        )?)),
        (Value::Other(_) | Value::Content(_) | Value::PhysicalProperties(_), _) => {
            let found = crate::solid::content_field(shared, value, key)
                .or_else(|| region::field(value, key))
                .or_else(|| small_types::field(value, key))
                .or_else(|| records::field(value, key));
            return found.map(|found| to_lua(shared, lua, &found)).transpose();
        }
        _ => return value_types::field(shared, lua, value, key),
    })
}

pub(crate) fn float(args: &Args, index: usize) -> mlua::Result<f32> {
    Ok(args.number_or(index, 0.0)? as f32)
}

pub(crate) fn library(lua: &Lua, entries: Vec<(&'static str, Function)>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (name, function) in entries {
        table.raw_set(name, function)?;
    }
    Ok(table)
}

/// Adds the value functions to the tables the glue wraps.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    let s = shared.clone();
    raw.raw_set(
        "value_index",
        guard(lua, "index", move |lua, args| {
            let Ok(value) = from_lua(args.get(0)) else {
                return fail("attempt to index a value that is not a datatype");
            };
            let key = key_text(args.get(1));
            match field(&s, lua, &value, &key)? {
                Some(found) => Ok((found, false)),
                // The glue makes the function for a method.
                None if value_methods::is_method(&value, &key) => Ok((LuaValue::Nil, true)),
                None => fail(format!(
                    "{key} is not a valid member of {}",
                    value.type_name()
                )),
            }
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "value_newindex",
        guard(lua, "newindex", move |lua, args| {
            let Ok(value) = from_lua(args.get(0)) else {
                return fail("attempt to index a value that is not a datatype");
            };
            let key = key_text(args.get(1));
            let changed = value_types::set_field(&s, lua, &value, &key, args.get(2))?;
            if let LuaValue::UserData(data) = args.get(0) {
                data.borrow_mut::<ValueData>()?.0 = changed;
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "arith",
        guard(lua, "arith", move |lua, args| {
            s.to_lua(lua, &arithmetic::arithmetic(&args)?)
        })?,
    )?;

    // What `tostring` gives for a vector.
    raw.raw_set(
        "vector_text",
        lua.create_function(|_, value: LuaValue| {
            Ok(from_lua(&value).map_or_else(|_| String::new(), |value| value_text(None, &value)))
        })?,
    )?;
    enums::register(lua, shared, raw)?;

    let original: Function = lua.globals().raw_get("typeof")?;
    raw.raw_set(
        "typeof",
        lua.create_function(
            move |lua, values: Variadic<LuaValue>| match values.first() {
                Some(value @ LuaValue::UserData(_)) => Ok(LuaValue::String(
                    lua.create_string(script_type_name(value))?,
                )),
                _ => original.call::<LuaValue>(values),
            },
        )?,
    )?;

    let value = |shared: &Rc<Shared>, name, make: fn(&Args) -> mlua::Result<Value>| {
        let s = shared.clone();
        guard(lua, name, move |lua, args| s.to_lua(lua, &make(&args)?))
    };
    let vector3 = library(
        lua,
        vec![
            (
                "new",
                value(shared, "new", |args| {
                    Ok(Value::Vector3([
                        float(args, 0)?,
                        float(args, 1)?,
                        float(args, 2)?,
                    ]))
                })?,
            ),
            (
                "max",
                value(shared, "max", |args| {
                    value_methods::vector3_extreme(args, f32::max)
                })?,
            ),
            (
                "min",
                value(shared, "min", |args| {
                    value_methods::vector3_extreme(args, f32::min)
                })?,
            ),
        ],
    )?;
    // The directions of the faces of a part and of the axes, by enum item.
    for (name, older, enum_name) in [
        ("FromNormalId", "fromNormalId", "NormalId"),
        ("FromAxis", "fromAxis", "Axis"),
    ] {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            let Some(number) = value_types::enum_number(&s, args.get(0), enum_name) else {
                return args.bad(0, enum_name);
            };
            let mut direction = [0.0; 3];
            // The last three faces are opposite the first three.
            direction[number as usize % 3] = if number < 3 { 1.0 } else { -1.0 };
            s.to_lua(lua, &Value::Vector3(direction))
        })?;
        vector3.raw_set(name, &function)?;
        vector3.raw_set(older, function)?;
    }
    let vector2 = library(
        lua,
        vec![
            (
                "new",
                value(shared, "new", |args| {
                    Ok(Value::Vector2([float(args, 0)?, float(args, 1)?]))
                })?,
            ),
            (
                "max",
                value(shared, "max", |args| {
                    value_methods::vector2_extreme(args, f32::max)
                })?,
            ),
            (
                "min",
                value(shared, "min", |args| {
                    value_methods::vector2_extreme(args, f32::min)
                })?,
            ),
        ],
    )?;
    let color3 = library(
        lua,
        vec![
            (
                "new",
                value(shared, "new", |args| {
                    Ok(Value::Color3([
                        float(args, 0)?,
                        float(args, 1)?,
                        float(args, 2)?,
                    ]))
                })?,
            ),
            (
                "fromRGB",
                value(shared, "fromRGB", |args| {
                    let channel = |index| Ok::<f32, mlua::Error>(float(args, index)? / 255.0);
                    Ok(Value::Color3([channel(0)?, channel(1)?, channel(2)?]))
                })?,
            ),
        ],
    )?;
    let cframe = value_methods::frame_library(lua, shared)?;
    libraries.raw_set("Vector3", vector3)?;
    libraries.raw_set("Vector2", vector2)?;
    libraries.raw_set("Color3", color3)?;
    libraries.raw_set("CFrame", cframe)
}

/// Adds the constants of the value libraries, once the glue has made their tables.
pub(crate) fn add_constants(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    let constant = |library: &str, name: &str, value: Value| {
        let table: Table = globals.raw_get(library)?;
        let value = match value {
            Value::Vector3([x, y, z]) => LuaValue::Vector(mlua::Vector::new(x, y, z)),
            other => LuaValue::UserData(lua.create_userdata(ValueData(other))?),
        };
        table.raw_set(name, value)
    };
    constant("Vector3", "zero", Value::Vector3([0.0; 3]))?;
    constant("Vector3", "one", Value::Vector3([1.0; 3]))?;
    constant("Vector3", "xAxis", Value::Vector3([1.0, 0.0, 0.0]))?;
    constant("Vector3", "yAxis", Value::Vector3([0.0, 1.0, 0.0]))?;
    constant("Vector3", "zAxis", Value::Vector3([0.0, 0.0, 1.0]))?;
    constant("Vector2", "zero", Value::Vector2([0.0; 2]))?;
    constant("Vector2", "one", Value::Vector2([1.0; 2]))?;
    constant("Vector2", "xAxis", Value::Vector2([1.0, 0.0]))?;
    constant("Vector2", "yAxis", Value::Vector2([0.0, 1.0]))?;
    constant("Content", "none", Value::Content(None))?;
    constant("CFrame", "identity", Value::CFrame(CFrame::IDENTITY))
}
