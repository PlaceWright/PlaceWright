//! Collision groups: `PhysicsService`, and the same calls on `Workspace` and a
//! `WorldModel`.
//!
//! The groups are kept in the world root itself, as a place file has them, so they
//! load with the place and cross to clients like any other property.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use placewright_core::collision::{group_of, CollisionGroups, DEFAULT, MOST};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{add_methods, cannot_cast, fail, missing, or_fail, Args, Method};
use crate::runtime::Shared;

const SERVICE: &str = "PhysicsService";
const ROOT: &str = "WorldRoot";

/// The longest name a group may have.
const LONGEST: usize = 100;

const SHARED: [(&str, Method); 8] = [
    ("RegisterCollisionGroup", register_group),
    ("UnregisterCollisionGroup", unregister_group),
    ("RenameCollisionGroup", rename_group),
    ("CollisionGroupSetCollidable", set_collidable),
    ("CollisionGroupsAreCollidable", are_collidable),
    ("IsCollisionGroupRegistered", is_registered),
    ("GetRegisteredCollisionGroups", registered),
    ("GetMaxCollisionGroups", most),
];

/// The calls by number, which only the service has.
const OLDER: [(&str, Method); 7] = [
    ("CreateCollisionGroup", create_group),
    ("RemoveCollisionGroup", unregister_group),
    ("GetCollisionGroupId", number_of),
    ("GetCollisionGroupName", name_of),
    ("GetCollisionGroups", numbered),
    ("SetPartCollisionGroup", set_part),
    ("CollisionGroupContainsPart", contains_part),
];

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let both = SHARED
        .iter()
        .flat_map(|(name, _)| [(*name, SERVICE), (*name, ROOT)]);
    both.chain(OLDER.iter().map(|(name, _)| (*name, SERVICE)))
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, SERVICE, &SHARED)?;
    add_methods(lua, shared, raw, ROOT, &SHARED)?;
    add_methods(lua, shared, raw, SERVICE, &OLDER)
}

/// The world root whose groups a call is about.
fn root_of(s: &Shared, id: InstanceId) -> mlua::Result<InstanceId> {
    let model = s.model.borrow();
    let own = model.is_a(id, ROOT) == Ok(true)
        && !(model.is_a(id, "WorldModel") == Ok(true)
            && model.read(id).flag("UseWorkspaceCollisionGroups", false));
    match model.service("Workspace") {
        _ if own => Ok(id),
        Some(workspace) => Ok(workspace),
        None => fail("There is no Workspace"),
    }
}

fn read<R>(s: &Shared, id: InstanceId, ask: impl FnOnce(&CollisionGroups) -> R) -> mlua::Result<R> {
    let root = root_of(s, id)?;
    Ok(ask(&CollisionGroups::of(&s.model.borrow(), root)))
}

/// Changes the groups. Only the server may.
fn change<R>(
    s: &Shared,
    id: InstanceId,
    change: impl FnOnce(&mut CollisionGroups) -> mlua::Result<R>,
) -> mlua::Result<R> {
    if s.players.borrow().follows() {
        return fail("Collision groups can only be changed by the server");
    }
    let root = root_of(s, id)?;
    let mut groups = CollisionGroups::of(&s.model.borrow(), root);
    let done = change(&mut groups)?;
    or_fail(groups.keep(&mut s.model.borrow_mut(), root))?;
    Ok(done)
}

fn not_registered<T>(name: &str) -> mlua::Result<T> {
    fail(format!("Collision group '{name}' is not registered"))
}

/// A name a group may be given.
fn new_name(args: &Args, n: usize) -> mlua::Result<String> {
    let name = args.cast_string(n)?;
    if name.is_empty() {
        return fail("The name of a collision group cannot be empty");
    }
    if name.chars().count() > LONGEST {
        return fail(format!(
            "The name of a collision group cannot be longer than {LONGEST} characters"
        ));
    }
    Ok(name)
}

fn add(s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<u8> {
    let name = new_name(args, 1)?;
    change(s, id, |groups| {
        if groups.number(&name).is_some() {
            return fail(format!("Collision group '{name}' already exists"));
        }
        match groups.register(&name) {
            Some(number) => Ok(number),
            None => fail(format!("There can be no more than {MOST} collision groups")),
        }
    })
}

fn register_group(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    add(s, id, args)?;
    ().into_lua_multi(lua)
}

fn create_group(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    add(s, id, args)?.into_lua_multi(lua)
}

fn unregister_group(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    if name == DEFAULT {
        return fail(format!("Collision group '{DEFAULT}' cannot be removed"));
    }
    change(s, id, |groups| {
        groups.unregister(&name);
        Ok(())
    })?;
    ().into_lua_multi(lua)
}

fn rename_group(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let from = args.cast_string(1)?;
    let to = new_name(args, 2)?;
    if from == DEFAULT {
        return fail(format!("Collision group '{DEFAULT}' cannot be renamed"));
    }
    change(s, id, |groups| {
        if from != to && groups.number(&to).is_some() {
            return fail(format!("Collision group '{to}' already exists"));
        }
        groups.rename(&from, &to);
        Ok(())
    })?;
    ().into_lua_multi(lua)
}

fn set_collidable(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (one, two) = (args.cast_string(1)?, args.cast_string(2)?);
    let collide = match args.get(3) {
        mlua::Value::Nil => return missing(3),
        mlua::Value::Boolean(collide) => *collide,
        other => return cannot_cast(other, "bool"),
    };
    change(s, id, |groups| {
        for name in [&one, &two] {
            if groups.number(name).is_none() {
                return not_registered(name);
            }
        }
        groups.set_collidable(&one, &two, collide);
        Ok(())
    })?;
    ().into_lua_multi(lua)
}

fn are_collidable(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (one, two) = (args.cast_string(1)?, args.cast_string(2)?);
    read(s, id, |groups| groups.collidable(&one, &two))?.into_lua_multi(lua)
}

fn is_registered(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    read(s, id, |groups| groups.number(&name).is_some())?.into_lua_multi(lua)
}

/// The groups as tables of a name and a mask, and a number for the older call.
fn listed(lua: &Lua, s: &Shared, id: InstanceId, with_number: bool) -> mlua::Result<MultiValue> {
    let groups = read(s, id, CollisionGroups::clone)?;
    let list = lua.create_table()?;
    for (number, group) in groups.iter() {
        let one = lua.create_table()?;
        one.raw_set("name", &*group.name)?;
        // The mask is a signed number of 32 bits.
        one.raw_set("mask", f64::from(group.mask as i32))?;
        if with_number {
            one.raw_set("id", number)?;
        }
        list.raw_push(one)?;
    }
    list.into_lua_multi(lua)
}

fn registered(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    listed(lua, s, id, false)
}

fn numbered(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    listed(lua, s, id, true)
}

fn most(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    MOST.into_lua_multi(lua)
}

fn number_of(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    match read(s, id, |groups| groups.number(&name))? {
        Some(number) => number.into_lua_multi(lua),
        None => not_registered(&name),
    }
}

fn name_of(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let number = args.cast_number(1)?;
    if !(0.0..MOST as f64).contains(&number) {
        return fail(format!(
            "The number of a collision group is from 0 to {}",
            MOST - 1
        ));
    }
    let name = read(s, id, |groups| {
        let group = groups.group(number as u8);
        group.map(|group| group.name.to_string())
    })?;
    name.unwrap_or_default().into_lua_multi(lua)
}

fn part_of(s: &Shared, args: &Args, n: usize) -> mlua::Result<InstanceId> {
    match args.optional_instance(n)? {
        None => missing(n),
        Some(part) if s.model.borrow().is_a(part, "BasePart") == Ok(true) => Ok(part),
        Some(_) => cannot_cast(args.get(n), "BasePart"),
    }
}

fn set_part(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let part = part_of(s, args, 1)?;
    let name = args.cast_string(2)?;
    if read(s, id, |groups| groups.number(&name).is_none())? {
        return not_registered(&name);
    }
    let name = Value::string(name.as_str());
    or_fail(s.model.borrow_mut().set(part, "CollisionGroup", name))?;
    crate::runtime::signal::flush_if_immediate(s);
    ().into_lua_multi(lua)
}

fn contains_part(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    let part = part_of(s, args, 2)?;
    if read(s, id, |groups| groups.number(&name).is_none())? {
        return not_registered(&name);
    }
    (*group_of(&s.model.borrow(), part) == *name).into_lua_multi(lua)
}
