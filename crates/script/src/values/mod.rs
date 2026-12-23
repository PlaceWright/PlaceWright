//! Tree values as script values: conversion, constructors, fields, arithmetic, enums.

pub(crate) mod brick_color;
pub(crate) mod region;
pub(crate) mod value_methods;
pub(crate) mod value_types;

use std::rc::Rc;

use mlua::{AnyUserData, Function, Lua, Table, UserData, UserDataFields, UserDataMethods};
use mlua::{Value as LuaValue, Variadic};
use placewright_core::value::vector::length;
use placewright_core::value::{CFrame, EnumValue};
use placewright_core::{EnumKey, Value};

use crate::instance::InstanceRef;
use crate::runtime::call::{fail, guard, key_text, Args};
use crate::runtime::signal::{ConnectionRef, SignalRef};
use crate::runtime::Shared;

/// A value that has no Luau type of its own, such as a `Vector3` or an enum item.
pub(crate) struct ValueData(pub(crate) Value);

/// `Enum` itself (`None`), or one enum such as `Enum.Material`.
pub(crate) struct EnumRef(pub(crate) Option<Rc<str>>);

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
                (Ok(a), Ok(b)) => crate::values::region::equal(&a.0, &b.0),
                _ => false,
            })
        });
        methods.add_meta_method("__tostring", |lua, this, ()| {
            Ok(value_text(shared_of(lua).as_deref(), &this.0))
        });
    }
}

impl UserData for EnumRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "enum", "Enum", &["__index"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_function("__eq", |_, (a, b): (AnyUserData, AnyUserData)| {
            Ok(match (a.borrow::<EnumRef>(), b.borrow::<EnumRef>()) {
                (Ok(a), Ok(b)) => a.0 == b.0,
                _ => false,
            })
        });
        methods.add_meta_method("__tostring", |_, this, ()| {
            Ok(this.0.as_deref().unwrap_or("Enums").to_owned())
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
        Value::Content(uri) => LuaValue::String(lua.create_string(uri.as_deref().unwrap_or(""))?),
        Value::Instance(Some(id)) => shared.instance(lua, *id)?,
        Value::Enum(item) => LuaValue::UserData(enum_item(shared, lua, item)?),
        other => match crate::characters::describe::emote_table(lua, other)? {
            Some(table) => LuaValue::Table(table),
            None => LuaValue::UserData(lua.create_userdata(ValueData(other.clone()))?),
        },
    })
}

/// An enum's item as scripts hold it: the same object each time, so that a table can be
/// keyed by it.
fn enum_item(shared: &Shared, lua: &Lua, item: &EnumValue) -> mlua::Result<AnyUserData> {
    let of_enum = match shared.enum_cache.raw_get(&*item.enum_name)? {
        LuaValue::Table(of_enum) => of_enum,
        _ => {
            let of_enum = lua.create_table()?;
            shared.enum_cache.raw_set(&*item.enum_name, &of_enum)?;
            of_enum
        }
    };
    if let LuaValue::UserData(held) = of_enum.raw_get(item.value)? {
        return Ok(held);
    }
    let made = lua.create_userdata(ValueData(Value::Enum(item.clone())))?;
    of_enum.raw_set(item.value, &made)?;
    Ok(made)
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
    }
    match value {
        LuaValue::Integer(_) => "number".to_owned(),
        other => other.type_name().to_owned(),
    }
}

fn join(numbers: &[f32]) -> String {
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
        other => crate::values::value_types::text(shared, other)
            .or_else(|| crate::values::region::text(other))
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
        (Value::Enum(item), "EnumType") => Some(LuaValue::UserData(
            lua.create_userdata(EnumRef(Some(item.enum_name.clone())))?,
        )),
        (Value::Other(_), _) => match crate::values::region::field(value, key)
            .or_else(|| crate::playback::animation::key_field(value, key))
        {
            Some(found) => return wrap(found),
            None => None,
        },
        _ => return crate::values::value_types::field(shared, lua, value, key),
    })
}

pub(crate) enum Operand {
    Number(f32),
    Vector2([f32; 2]),
    Vector3([f32; 3]),
    CFrame(CFrame),
    Other,
}

pub(crate) fn operand(value: &LuaValue) -> Operand {
    match value {
        LuaValue::Integer(n) => Operand::Number(*n as f32),
        LuaValue::Number(n) => Operand::Number(*n as f32),
        LuaValue::UserData(data) => match data.borrow::<ValueData>().as_deref() {
            Ok(ValueData(Value::Vector2(v))) => Operand::Vector2(*v),
            Ok(ValueData(Value::Vector3(v))) => Operand::Vector3(*v),
            Ok(ValueData(Value::CFrame(frame))) => Operand::CFrame(*frame),
            _ => Operand::Other,
        },
        _ => Operand::Other,
    }
}

fn zip<const N: usize>(a: [f32; N], b: [f32; N], op: fn(f32, f32) -> f32) -> [f32; N] {
    let mut out = a;
    for (x, y) in out.iter_mut().zip(b) {
        *x = op(*x, y);
    }
    out
}

/// Arithmetic on a frame: `*` with a frame or a vector, `+` and `-` with a vector.
fn frame_arithmetic(name: &str, frame: &CFrame, args: &Args) -> mlua::Result<Value> {
    let right = operand(args.get(2));
    Ok(match (name, right) {
        ("mul", Operand::CFrame(other)) => Value::CFrame(frame.times(&other)),
        ("mul", Operand::Vector3(point)) => Value::Vector3(frame.point_to_world(point)),
        ("add", Operand::Vector3(by)) => {
            Value::CFrame(frame.with_position(zip(frame.position, by, |a, b| a + b)))
        }
        ("sub", Operand::Vector3(by)) => {
            Value::CFrame(frame.with_position(zip(frame.position, by, |a, b| a - b)))
        }
        ("mul" | "add" | "sub", _) => {
            return fail(format!(
                "invalid argument #2 (Vector3 expected, got {})",
                script_type_name(args.get(2))
            ))
        }
        _ => return fail(format!("attempt to perform arithmetic ({name}) on CFrame")),
    })
}

/// Arithmetic on vectors: `+` and `-` between two of a kind, `*`, `/` and `//` between
/// two of a kind or with a number, and unary minus. A frame on the left goes its own
/// way; see [`frame_arithmetic`].
fn arithmetic(args: &Args) -> mlua::Result<Value> {
    let name = args.string(0)?;
    let op: fn(f32, f32) -> f32 = match name.as_str() {
        "add" => |a, b| a + b,
        "sub" | "unm" => |a, b| a - b,
        "mul" => |a, b| a * b,
        "idiv" => |a, b| (a / b).floor(),
        _ => |a, b| a / b,
    };
    if let Some(sum) = crate::values::value_types::arithmetic(&name, args.get(1), args.get(2)) {
        return Ok(sum);
    }
    let scales = matches!(name.as_str(), "mul" | "div" | "idiv");
    let (left, right) = (operand(args.get(1)), operand(args.get(2)));
    if let Operand::CFrame(frame) = &left {
        return frame_arithmetic(&name, frame, args);
    }
    if matches!(right, Operand::CFrame(_)) {
        return fail(format!(
            "invalid argument #1 (CFrame expected, got {})",
            script_type_name(args.get(1))
        ));
    }
    Ok(match (left, right) {
        (Operand::Vector3(a), _) if name == "unm" => Value::Vector3(zip([0.0; 3], a, op)),
        (Operand::Vector2(a), _) if name == "unm" => Value::Vector2(zip([0.0; 2], a, op)),
        (Operand::Vector3(a), Operand::Vector3(b)) => Value::Vector3(zip(a, b, op)),
        (Operand::Vector2(a), Operand::Vector2(b)) => Value::Vector2(zip(a, b, op)),
        (Operand::Vector3(a), Operand::Number(n)) if scales => Value::Vector3(zip(a, [n; 3], op)),
        (Operand::Number(n), Operand::Vector3(b)) if scales => Value::Vector3(zip([n; 3], b, op)),
        (Operand::Vector2(a), Operand::Number(n)) if scales => Value::Vector2(zip(a, [n; 2], op)),
        (Operand::Number(n), Operand::Vector2(b)) if scales => Value::Vector2(zip([n; 2], b, op)),
        _ if name == "unm" => {
            return fail(format!(
                "attempt to perform arithmetic (unm) on {}",
                script_type_name(args.get(1))
            ))
        }
        _ => {
            return fail(format!(
                "attempt to perform arithmetic ({name}) on {} and {}",
                script_type_name(args.get(1)),
                script_type_name(args.get(2))
            ))
        }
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
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value that is not a datatype");
            };
            let value = data.borrow::<ValueData>()?.0.clone();
            let key = key_text(args.get(1));
            match field(&s, lua, &value, &key)? {
                Some(found) => Ok((found, false)),
                // The glue makes the function for a method.
                None if crate::values::value_methods::is_method(&value, &key) => {
                    Ok((LuaValue::Nil, true))
                }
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
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value that is not a datatype");
            };
            let value = data.borrow::<ValueData>()?.0.clone();
            let key = key_text(args.get(1));
            let changed =
                crate::values::value_types::set_field(&s, lua, &value, &key, args.get(2))?;
            data.borrow_mut::<ValueData>()?.0 = changed;
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "arith",
        guard(lua, "arith", move |lua, args| {
            s.to_lua(lua, &arithmetic(&args)?)
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "enum_index",
        guard(lua, "index", move |lua, args| {
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value that is not an enum");
            };
            let node = data.borrow::<EnumRef>()?.0.clone();
            let key = key_text(args.get(1));
            let model = s.model.borrow();
            let classes = model.class_db();
            match node {
                None => match classes.enum_info(&key) {
                    Some(info) => lua.create_userdata(EnumRef(Some(info.name().clone()))),
                    None => fail(format!("{key} is not a valid member of \"Enum\"")),
                },
                Some(name) => match classes.enum_item(&name, EnumKey::Name(&key)) {
                    Some(item) => {
                        let item = EnumValue {
                            enum_name: name,
                            value: item.value,
                        };
                        enum_item(&s, lua, &item)
                    }
                    None => fail(format!("{key} is not a valid member of \"Enum.{name}\"")),
                },
            }
        })?,
    )?;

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
        vec![(
            "new",
            value(shared, "new", |args| {
                Ok(Value::Vector3([
                    float(args, 0)?,
                    float(args, 1)?,
                    float(args, 2)?,
                ]))
            })?,
        )],
    )?;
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
                    crate::values::value_methods::vector2_extreme(args, f32::max)
                })?,
            ),
            (
                "min",
                value(shared, "min", |args| {
                    crate::values::value_methods::vector2_extreme(args, f32::min)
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
    let cframe = crate::values::value_methods::frame_library(lua, shared)?;
    libraries.raw_set("Vector3", vector3)?;
    libraries.raw_set("Vector2", vector2)?;
    libraries.raw_set("Color3", color3)?;
    libraries.raw_set("CFrame", cframe)
}

/// Adds the constants of the value libraries, once the glue has made their tables.
pub(crate) fn add_constants(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    let constant = |library: &str, name: &str, value: Value| {
        let table: Table = globals.raw_get(library)?;
        table.raw_set(name, lua.create_userdata(ValueData(value))?)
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
    constant("CFrame", "identity", Value::CFrame(CFrame::IDENTITY))
}
