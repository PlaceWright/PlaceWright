//! The interface, and what a player plays with: keys, the pointer, fingers and gamepads.

pub(crate) mod actions;
pub(crate) mod ads;
mod answer;
pub(crate) mod bindings;
mod buttons;
pub(crate) mod core_gui;
pub(crate) mod cursor;
pub(crate) mod devices;
pub(crate) mod drags;
pub(crate) mod gui;
pub(crate) mod handles;
pub(crate) mod haptics;
pub(crate) mod input;
mod key_names;
pub(crate) mod layouts;
pub(crate) mod mouse;
pub(crate) mod navigation;
mod paths;
pub(crate) mod reaching;
mod report;
pub(crate) mod styles;
pub(crate) mod touch;
pub(crate) mod videos;

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::adorn::HANDLE_SIGNALS;
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{add_methods, cannot_cast, missing, Args, Method};
use crate::runtime::Shared;
use crate::values::from_lua;

/// The methods of one class: each with what it does.
type Methods = (&'static str, &'static [(&'static str, Method)]);

const METHODS: &[Methods] = &[
    devices::METHODS,
    report::METHODS,
    actions::METHODS,
    bindings::ACTION_METHODS,
    bindings::BINDING_METHODS,
    mouse::METHODS,
    navigation::METHODS,
    haptics::SERVICE_METHODS,
    haptics::EFFECT_METHODS,
    core_gui::METHODS,
    cursor::METHODS,
    core_gui::PLAYER_METHODS,
    drags::METHODS,
    layouts::METHODS,
    layouts::SCROLL_METHODS,
    paths::METHODS,
    styles::RULE_METHODS,
    styles::BASE_METHODS,
    styles::SHEET_METHODS,
    styles::QUERY_METHODS,
    styles::INSTANCE_METHODS,
];

/// The signals here, by class.
pub(crate) const SIGNALS: &[(&str, &[&str])] = &[
    ("UserInputService", devices::SIGNALS),
    ("UserInputService", touch::SIGNALS),
    ("GuiObject", touch::OBJECT_SIGNALS),
    ("GuiObject", navigation::OBJECT_SIGNALS),
    ("GuiBase2d", navigation::BASE_SIGNALS),
    ("GuiService", navigation::SIGNALS),
    ("ContextActionService", actions::SIGNALS),
    ("InputAction", bindings::SIGNALS),
    ("Mouse", mouse::SIGNALS),
    ("HapticEffect", haptics::SIGNALS),
    ("PlayerGui", core_gui::PLAYER_SIGNALS),
    ("Path2D", paths::SIGNALS),
    ("StyleBase", styles::BASE_SIGNALS),
    ("Instance", styles::INSTANCE_SIGNALS),
    videos::SIGNALS,
    HANDLE_SIGNALS[0],
    HANDLE_SIGNALS[1],
    HANDLE_SIGNALS[2],
];

/// Each method only some classes have, with the class.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let listed = METHODS.iter();
    listed.flat_map(|(class, list)| list.iter().map(|(name, _)| (*name, *class)))
}

/// Adds every method here to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    for (class, list) in METHODS {
        add_methods(lua, shared, raw, class, list)?;
    }
    shared.actions.prepare(lua)
}

/// A property that is worked out when it is read, and not kept in the tree.
pub(crate) fn worked_out(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> Option<Value> {
    devices::worked_out(shared, model, id, key)
        .or_else(|| mouse::worked_out(shared, model, id, key))
        .or_else(|| navigation::worked_out(shared, model, id, key))
        .or_else(|| bindings::worked_out(shared, model, id, key))
        .or_else(|| core_gui::worked_out(model, id, key))
}

/// A script set a property: what follows from it does at once.
pub(crate) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    navigation::was_set(shared, id, property);
    bindings::was_set(shared, id, property);
    videos::was_set(shared, id, property);
}

/// A frame of `seconds` begins, before its input is delivered.
pub(crate) fn begin_frame(shared: &Shared, seconds: f64) {
    mouse::begin_frame(shared);
    core_gui::begin_frame(shared);
    bindings::begin_frame(shared, seconds);
}

/// The input of a frame is delivered: what goes on without any does so.
pub(crate) fn end_input(shared: &Shared, seconds: f64) {
    bindings::end_input(shared);
    touch::advance(shared, seconds);
    navigation::advance(shared, seconds);
    cursor::advance(shared, seconds);
    haptics::advance(shared, seconds);
    handles::look_again(shared);
    mouse::frame(shared);
    devices::idle(shared, seconds);
}

/// The result of a method that gives nothing.
fn nothing() -> mlua::Result<MultiValue> {
    Ok(MultiValue::new())
}

/// The result of a method that gives one value.
fn one(lua: &Lua, shared: &Shared, value: &Value) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_iter([shared.to_lua(lua, value)?]))
}

/// A list of values as a script gets it.
fn list(lua: &Lua, shared: &Shared, values: &[Value]) -> mlua::Result<LuaValue> {
    let table = lua.create_table_with_capacity(values.len(), 0)?;
    for value in values {
        table.raw_push(shared.to_lua(lua, value)?)?;
    }
    Ok(LuaValue::Table(table))
}

/// The number of an item of `enum_name` given as an argument.
fn item(args: &Args, n: usize, enum_name: &str) -> mlua::Result<u32> {
    match from_lua(args.get(n)) {
        Ok(Value::Nil) => missing(n),
        Ok(Value::Enum(item)) if &*item.enum_name == enum_name => Ok(item.value),
        _ => cannot_cast(args.get(n), enum_name),
    }
}
