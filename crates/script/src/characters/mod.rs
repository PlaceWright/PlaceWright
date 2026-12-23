//! The script API of the characters and of their players.

pub(crate) mod describe;
mod humanoid;
pub(crate) mod looks;
mod moves;
pub(crate) mod players;
mod social;
mod teams;
mod tools;

use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table};
use placewright_core::humanoid::{root_part, CLASS};
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{guard, instance_of, not_its_method, Args, Method};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;

/// The methods of one class: each with what it does.
type Methods = (&'static str, &'static [(&'static str, Method)]);

/// The methods here, by class. Two classes may each have one of the same name.
const METHODS: &[Methods] = &[
    humanoid::METHODS,
    looks::HUMANOID_METHODS,
    looks::PLAYERS_METHODS,
    looks::PLAYER_METHODS,
    describe::METHODS,
    describe::ACCESSORY_METHODS,
    moves::METHODS,
    players::PLAYERS_METHODS,
    players::PLAYER_METHODS,
    social::PLAYERS_METHODS,
    social::PLAYER_METHODS,
    social::STARTER_METHODS,
    teams::TEAM_METHODS,
    teams::TEAMS_METHODS,
    tools::HUMANOID_METHODS,
    tools::TOOL_METHODS,
    tools::SEAT_METHODS,
    tools::VEHICLE_SEAT_METHODS,
];

/// The signals here, by class. Whoever simulates a character fires its `Humanoid`'s,
/// and `placewright_players` the rest.
pub(crate) const SIGNALS: &[(&str, &[&str])] = &[
    (placewright_core::humanoid::CLASS, humanoid::SIGNALS),
    ("Players", players::PLAYERS_SIGNALS),
    ("Player", players::PLAYER_SIGNALS),
    (
        placewright_players::appearance::DESCRIPTION,
        describe::SIGNALS,
    ),
    ("Team", teams::SIGNALS),
    ("Tool", tools::SIGNALS),
];

/// Each method only some classes have, with the class.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let listed = METHODS.iter();
    listed.flat_map(|(class, list)| list.iter().map(|(name, _)| (*name, *class)))
}

/// Adds every method here to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let table: Table = raw.raw_get("methods")?;
    let mut done = Vec::new();
    for (name, _) in methods() {
        if done.contains(&name) {
            continue;
        }
        done.push(name);
        // Another class of the engine may have a method of the same name.
        let other: Option<Function> = table.raw_get(name)?;
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            let id = args.this()?;
            let Some(method) = method_of(&s.model.borrow(), id, name) else {
                return not_its_method(name);
            };
            let result = method(lua, &s, id, &args);
            flush_if_immediate(&s);
            result
        })?;
        let Some(other) = other else {
            table.raw_set(name, function)?;
            continue;
        };
        let s = shared.clone();
        let either = lua.create_function(move |_, values: MultiValue| {
            let this = values.front().and_then(instance_of);
            let ours = this.is_some_and(|id| method_of(&s.model.borrow(), id, name).is_some());
            let chosen = if ours { &function } else { &other };
            chosen.call::<MultiValue>(values)
        })?;
        table.raw_set(name, either)?;
    }
    Ok(())
}

/// What a method of that name does on that instance.
fn method_of(model: &DataModel, id: InstanceId, name: &str) -> Option<Method> {
    let of_class = |(class, list): &&Methods| {
        list.iter().any(|(own, _)| *own == name) && model.is_a(id, class) == Ok(true)
    };
    let (_, list) = METHODS.iter().find(of_class)?;
    let (_, method) = list.iter().find(|(own, _)| *own == name)?;
    Some(*method)
}

/// The result of a method that gives nothing.
fn nothing() -> mlua::Result<MultiValue> {
    Ok(MultiValue::new())
}

/// A list of instances as a script gets it.
fn list(lua: &Lua, shared: &Shared, ids: &[InstanceId]) -> mlua::Result<MultiValue> {
    let table = lua.create_table_with_capacity(ids.len(), 0)?;
    for id in ids {
        table.raw_push(shared.instance(lua, *id)?)?;
    }
    Ok(MultiValue::from_iter([mlua::Value::Table(table)]))
}

/// An instance, or nil, as a script gets it.
fn optional(lua: &Lua, shared: &Shared, id: Option<InstanceId>) -> mlua::Result<MultiValue> {
    let value = match id {
        Some(id) => shared.instance(lua, id)?,
        None => mlua::Value::Nil,
    };
    Ok(MultiValue::from_iter([value]))
}

/// The instance argument at `index`, which must be of `class`.
fn instance_arg(
    shared: &Shared,
    args: &Args,
    index: usize,
    class: &str,
) -> mlua::Result<InstanceId> {
    match args.optional_instance(index)? {
        Some(id) if shared.model.borrow().is_a(id, class) == Ok(true) => Ok(id),
        Some(_) => crate::runtime::call::cannot_cast(args.get(index), class),
        None => crate::runtime::call::missing(index),
    }
}

/// A script set a property: what others say of the same thing follows at once.
pub(crate) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    let of = |classes: &[&'static str]| {
        let model = shared.model.borrow();
        let mut classes = classes.iter().copied();
        classes.find(|class| model.is_a(id, class) == Ok(true))
    };
    let class = match property {
        "Team" | "TeamColor" | "Neutral" => of(&["Player"]),
        "Parent" => of(&["Tool", "Accoutrement", "BodyColors", "NumberValue"]),
        "Value" => of(&["NumberValue"]),
        "AutomaticScalingEnabled" => of(&[CLASS]),
        _ if property.contains("Color") => of(&["BodyColors"]),
        _ => None,
    };
    let Some(class) = class else {
        return;
    };
    let mut model = shared.model.borrow_mut();
    let mut server = shared.players.borrow_mut();
    match class {
        "Player" => server.team_set(&mut model),
        "Tool" => server.tool_moved(&mut model, id),
        // A number is anybody's; one in a `Humanoid` may be a size.
        "NumberValue" => {
            let holder = model.parent(id).ok().flatten();
            if holder.is_some_and(|holder| model.is_a(holder, CLASS) == Ok(true)) {
                server.look_set(&mut model);
            }
        }
        _ => server.look_set(&mut model),
    }
}

/// A property that is worked out when it is read, and not kept in the tree.
pub(crate) fn worked_out(model: &DataModel, id: InstanceId, property: &str) -> Option<Value> {
    let limb = match property {
        "RootPart" => {
            let root = model.is_a(id, CLASS).ok()?.then(|| root_part(model, id))?;
            return Some(Value::Instance(root.map(|(_, root)| root)));
        }
        "NumPlayers" | "numPlayers" if model.is_a(id, "Players").ok()? => {
            let count = players::players_of(model, id).len();
            return Some(Value::Int(count as i64));
        }
        "localPlayer" if model.is_a(id, "Players").ok()? => {
            return model.get(id, "LocalPlayer").ok();
        }
        "Torso" => ["UpperTorso", "Torso"],
        "LeftLeg" => ["LeftUpperLeg", "Left Leg"],
        "RightLeg" => ["RightUpperLeg", "Right Leg"],
        _ => return None,
    };
    if !model.is_a(id, CLASS).ok()? {
        return None;
    }
    let character = model.parent(id).ok()?;
    let part = character.and_then(|character| {
        let named = |name: &&str| model.find_first_child(character, name).ok()?;
        limb.iter().find_map(named)
    });
    Some(Value::Instance(part))
}
