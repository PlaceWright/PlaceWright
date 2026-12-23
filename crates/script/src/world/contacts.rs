//! `BasePart:BindToCollisionSummaries`: a call after each step with every contact a
//! part had in it.

use std::rc::Rc;

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::value::vector::scale;
use placewright_core::world::PartContact;
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{add_methods, fail, missing, Args, Method};
use crate::runtime::signal::ConnectionRef;
use crate::runtime::Shared;

const CLASS: &str = "BasePart";
const LIST: [(&str, Method); 1] = [("BindToCollisionSummaries", bind)];

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    LIST.iter().map(|(name, _)| (*name, CLASS))
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, CLASS, &LIST)
}

/// One function that is told of the contacts of one part.
pub(crate) struct Bound {
    id: u64,
    part: InstanceId,
    function: Function,
}

fn bind(lua: &Lua, s: &Shared, part: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let function = args.function(1)?;
    {
        let model = s.model.borrow();
        let workspace = model.service("Workspace");
        if !workspace.is_some_and(|all| model.is_descendant_of(part, all) == Ok(true)) {
            return fail("BindToCollisionSummaries: the part must be a descendant of Workspace");
        }
    }
    let id = s.world.last_bound.get() + 1;
    s.world.last_bound.set(id);
    s.world
        .bound
        .borrow_mut()
        .push(Bound { id, part, function });
    if let Some(world) = s.world.host() {
        world.watch(part, true);
    }
    lua.create_userdata(ConnectionRef::Contacts(id))?
        .into_lua_multi(lua)
}

/// Whether one that `BindToCollisionSummaries` gave is still connected.
pub(crate) fn is_bound(s: &Shared, id: u64) -> bool {
    s.world.bound.borrow().iter().any(|bound| bound.id == id)
}

pub(crate) fn unbind(s: &Shared, id: u64) {
    let mut bound = s.world.bound.borrow_mut();
    let Some(at) = bound.iter().position(|bound| bound.id == id) else {
        return;
    };
    let part = bound.remove(at).part;
    if !bound.iter().any(|bound| bound.part == part) {
        if let Some(world) = s.world.host() {
            world.watch(part, false);
        }
    }
}

/// Tells of the contacts of the step just made, which began `began` seconds into the
/// game.
pub(crate) fn step(s: &Shared, lua: &Lua, began: f64) {
    if s.world.bound.borrow().is_empty() {
        return;
    }
    let gone: Vec<u64> = {
        let model = s.model.borrow();
        let bound = s.world.bound.borrow();
        let gone = bound.iter().filter(|bound| !model.contains(bound.part));
        gone.map(|bound| bound.id).collect()
    };
    for id in gone {
        unbind(s, id);
    }
    let Some(world) = s.world.host() else {
        return;
    };
    let contacts = world.contacts();
    let calls: Vec<(Function, Vec<PartContact>)> = {
        let bound = s.world.bound.borrow();
        let own = |part: InstanceId| {
            contacts
                .iter()
                .filter(move |contact| contact.parts.contains(&part))
                .map(move |contact| seen_from(part, contact))
                .collect::<Vec<_>>()
        };
        bound
            .iter()
            .map(|bound| (bound.function.clone(), own(bound.part)))
            .filter(|(_, contacts)| !contacts.is_empty())
            .collect()
    };
    for (function, contacts) in calls {
        let started = (|| {
            let list = lua.create_table_with_capacity(contacts.len(), 0)?;
            for contact in &contacts {
                list.raw_push(summary(lua, s, contact, began)?)?;
            }
            Ok((lua.create_thread(function)?, LuaValue::Table(list)))
        })();
        match started {
            Ok((thread, list)) => {
                s.resume(&thread, vec![list]);
            }
            Err(error) => s.report(&error),
        }
    }
}

/// A contact with a part as the first of the two.
fn seen_from(part: InstanceId, contact: &PartContact) -> PartContact {
    if contact.parts[0] == part {
        return *contact;
    }
    let [one, two] = contact.parts;
    PartContact {
        parts: [two, one],
        normal: scale(contact.normal, -1.0),
        velocity: scale(contact.velocity, -1.0),
        ..*contact
    }
}

fn summary(lua: &Lua, s: &Shared, contact: &PartContact, began: f64) -> mlua::Result<Table> {
    let vector = |v: [f32; 3]| s.to_lua(lua, &Value::Vector3(v));
    let table = lua.create_table()?;
    table.raw_set("Time", began + contact.time)?;
    table.raw_set("Part0", s.instance(lua, contact.parts[0])?)?;
    table.raw_set("Part1", s.instance(lua, contact.parts[1])?)?;
    table.raw_set("Point", vector(contact.point)?)?;
    table.raw_set("Normal", vector(contact.normal)?)?;
    table.raw_set("RelativeVelocity", vector(contact.velocity)?)?;
    table.raw_set("Area", f64::from(contact.area))?;
    table.set_readonly(true);
    Ok(table)
}
