//! The input pins of an `AnimationNodeDefinition`: their names, in order.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_rig::graph::{read_pins, write_pins, NodeKind, NODE_CLASS, PINS_PROPERTY};

use super::{add, array, nothing};
use crate::instance::set_any;
use crate::runtime::call::cannot_cast;
use crate::runtime::signal::fire;
use crate::runtime::Shared;

pub(super) const CHANGED: &str = "InputPinsChanged";

fn set(s: &Shared, node: InstanceId, pins: &[String]) -> mlua::Result<()> {
    let bytes = Value::Bytes(write_pins(pins).into());
    set_any(&mut s.model.borrow_mut(), node, PINS_PROPERTY, bytes)?;
    fire(s, node, CHANGED, &[]);
    Ok(())
}

/// A script set a property: a node of another kind starts again with the pins that
/// kind has.
pub(crate) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    if property != "NodeType" {
        return;
    }
    let kind = {
        let model = shared.model.borrow();
        let of = model.read(id);
        of.is(NODE_CLASS)
            .then(|| NodeKind::from_number(of.item(property, 0)))
    };
    if let Some(kind) = kind {
        let pins: Vec<String> = kind.pins().iter().map(|pin| (*pin).to_owned()).collect();
        // Fails only for an instance already gone, which needs nothing more.
        let _ = set(shared, id, &pins);
    }
}

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add(
        lua,
        shared,
        raw,
        &[
            ("GetOrderedInputPinNames", |lua, s, node, _| {
                let pins = read_pins(&s.model.borrow(), node);
                let names = pins.iter().map(|pin| lua.create_string(pin));
                let names = names.collect::<mlua::Result<Vec<_>>>()?;
                array(lua, names.into_iter().map(LuaValue::String))
            }),
            ("AddInputPin", |_, s, node, args| {
                let pin = args.cast_string(1)?;
                let mut pins = read_pins(&s.model.borrow(), node);
                pins.push(pin);
                set(s, node, &pins)?;
                nothing()
            }),
            ("RemoveInputPin", |_, s, node, args| {
                let pin = args.cast_string(1)?;
                let mut pins = read_pins(&s.model.borrow(), node);
                if let Some(first) = pins.iter().position(|own| *own == pin) {
                    pins.remove(first);
                    set(s, node, &pins)?;
                }
                nothing()
            }),
            ("SetOrderedInputPinNames", |_, s, node, args| {
                let LuaValue::Table(table) = args.get(1) else {
                    return cannot_cast(args.get(1), "Array");
                };
                let names = table.sequence_values::<String>();
                set(s, node, &names.collect::<mlua::Result<Vec<_>>>()?)?;
                nothing()
            }),
        ],
    )
}
