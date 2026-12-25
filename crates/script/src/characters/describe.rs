//! The script API of a `HumanoidDescription`: its accessories as a table, and its
//! emotes.

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::value::OtherValue;
use placewright_core::{InstanceId, Value};
use placewright_players::appearance::description::{self, Worn};
use placewright_players::appearance::{DESCRIPTION, MAKEUP_DECAL};

use super::{nothing, optional, Methods};
use crate::runtime::call::{cannot_cast, fail, instance_of, missing, or_fail, Args};
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const METHODS: Methods = (
    DESCRIPTION,
    &[
        ("GetAccessories", get_accessories),
        ("SetAccessories", set_accessories),
        ("AddEmote", add_emote),
        ("RemoveEmote", remove_emote),
        ("GetEmotes", get_emotes),
        ("SetEmotes", set_emotes),
        ("GetEquippedEmotes", get_equipped),
        ("SetEquippedEmotes", set_equipped),
    ],
);

pub(super) const ACCESSORY_METHODS: Methods = (
    "AccessoryDescription",
    &[("GetAppliedInstance", applied_instance)],
);

pub(super) const MAKEUP_METHODS: Methods = (
    "MakeupDescription",
    &[("GetAppliedInstance", applied_makeup)],
);

/// The signals of a description, each with a table: see [`emote_table`].
pub(super) const SIGNALS: &[&str] = &["EmotesChanged", "EquippedEmotesChanged"];

type Answer = mlua::Result<MultiValue>;

fn one(value: LuaValue) -> Answer {
    Ok(MultiValue::from_iter([value]))
}

fn table_arg(args: &Args, index: usize) -> mlua::Result<&Table> {
    match args.get(index) {
        LuaValue::Table(table) => Ok(table),
        LuaValue::Nil => missing(index),
        other => cannot_cast(other, "Array"),
    }
}

fn flag(args: &Args, index: usize) -> bool {
    matches!(args.get(index), LuaValue::Boolean(true))
}

fn applied_instance(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let made = {
        let model = shared.model.borrow();
        let made = model.read(id).instance("AppliedInstance");
        made.filter(|made| model.contains(*made))
    };
    optional(lua, shared, made)
}

/// The make-up on the head of the character that wears the description: the piece that
/// lies on top, where there are several.
fn applied_makeup(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let made = {
        let model = shared.model.borrow();
        let up = |id: Option<InstanceId>| model.parent(id?).ok()?;
        let humanoid = up(up(Some(id)));
        let humanoid = humanoid.filter(|id| model.is_a(*id, "Humanoid") == Ok(true));
        let head = up(humanoid).and_then(|of| model.find_first_child(of, "Head").ok()?);
        let all = head.and_then(|head| model.children(head).ok());
        let named = |id: &InstanceId| model.name(*id).is_ok_and(|name| &*name == MAKEUP_DECAL);
        let all = all.unwrap_or_default().into_iter().filter(named);
        all.max_by_key(|id| model.read(*id).whole("ZIndex", 0))
    };
    optional(lua, shared, made)
}

fn get_accessories(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let rigid = flag(args, 1);
    let all = description::accessories(&shared.model.borrow(), id);
    let listed = lua.create_table()?;
    for worn in all {
        if worn.order.is_none() && !rigid {
            continue;
        }
        let entry = lua.create_table()?;
        entry.raw_set("AssetId", worn.asset)?;
        let kind = Value::enum_item("AccessoryType", worn.kind);
        entry.raw_set("AccessoryType", shared.to_lua(lua, &kind)?)?;
        entry.raw_set("IsLayered", worn.order.is_some())?;
        if let Some(order) = worn.order {
            entry.raw_set("Order", order)?;
        }
        if let Some(puffiness) = worn.puffiness {
            entry.raw_set("Puffiness", puffiness)?;
        }
        for (name, vector) in [
            ("Position", worn.position),
            ("Rotation", worn.rotation),
            ("Scale", worn.scale),
        ] {
            entry.raw_set(name, shared.to_lua(lua, &Value::Vector3(vector))?)?;
        }
        listed.raw_push(entry)?;
    }
    one(LuaValue::Table(listed))
}

/// One entry of the table `SetAccessories` takes.
fn worn(entry: &Table) -> mlua::Result<Worn> {
    let asset: Option<f64> = entry.get("AssetId")?;
    let Some(asset) = asset else {
        return fail("an accessory has no AssetId");
    };
    let kind = match from_lua(&entry.get("AccessoryType")?) {
        Ok(Value::Enum(item)) if &*item.enum_name == "AccessoryType" => item.value,
        _ => return fail("an accessory has no AccessoryType"),
    };
    let order: Option<f64> = entry.get("Order")?;
    let layered: Option<bool> = entry.get("IsLayered")?;
    let order = order.or_else(|| (layered == Some(true)).then_some(0.0));
    let mut worn = Worn::new(asset as i64, kind, order.map(|order| order as i64));
    worn.puffiness = entry.get("Puffiness")?;
    for (name, to) in [
        ("Position", &mut worn.position),
        ("Rotation", &mut worn.rotation),
        ("Scale", &mut worn.scale),
    ] {
        if let Ok(Value::Vector3(vector)) = from_lua(&entry.get(name)?) {
            *to = vector;
        }
    }
    Ok(worn)
}

fn set_accessories(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let list = table_arg(args, 1)?.sequence_values::<Table>();
    let list: Vec<Worn> = list
        .map(|entry| worn(&entry?))
        .collect::<mlua::Result<_>>()?;
    let mut assets: Vec<i64> = list.iter().map(|worn| worn.asset).collect();
    assets.sort_unstable();
    if assets.windows(2).any(|pair| pair[0] == pair[1]) {
        return fail("an accessory is listed twice");
    }
    let mut model = shared.model.borrow_mut();
    or_fail(description::set_accessories(
        &mut model,
        id,
        &list,
        flag(args, 2),
    ))?;
    nothing()
}

type Emotes = Vec<(String, Vec<i64>)>;
type Equipped = Vec<(String, i64)>;

/// A list of emotes as the argument of a signal, which carries values of the tree.
fn told<T: PartialEq + 'static>(list: T) -> Value {
    Value::Other(OtherValue::new("Emotes", list))
}

/// The table such an argument is to a script. `None` for any other value.
pub(crate) fn emote_table(lua: &Lua, value: &Value) -> mlua::Result<Option<Table>> {
    let Value::Other(value) = value else {
        return Ok(None);
    };
    if let Some(emotes) = value.payload::<Emotes>() {
        return emotes_table(lua, emotes).map(Some);
    }
    let equipped = value.payload::<Equipped>();
    equipped.map(|list| equipped_table(lua, list)).transpose()
}

fn emotes_table(lua: &Lua, emotes: &Emotes) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (name, ids) in emotes {
        table.raw_set(name.as_str(), ids.clone())?;
    }
    Ok(table)
}

fn equipped_table(lua: &Lua, equipped: &Equipped) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (name, slot) in equipped {
        let entry = lua.create_table()?;
        entry.raw_set("Name", name.as_str())?;
        entry.raw_set("Slot", *slot)?;
        table.raw_push(entry)?;
    }
    Ok(table)
}

fn emotes_of(shared: &Shared, id: InstanceId) -> Emotes {
    description::emotes(&shared.model.borrow(), id)
}

fn keep_emotes(shared: &Shared, id: InstanceId, emotes: &Emotes) -> Answer {
    let mut model = shared.model.borrow_mut();
    or_fail(description::set_emotes(&mut model, id, emotes))?;
    model.fire_named(id, "EmotesChanged", &[told(emotes.clone())]);
    nothing()
}

fn add_emote(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let name = args.cast_string(1)?;
    let emote = args.cast_number(2)? as i64;
    let mut emotes = emotes_of(shared, id);
    match emotes.iter_mut().find(|(own, _)| *own == name) {
        Some((_, ids)) if ids.contains(&emote) => {}
        Some((_, ids)) => ids.push(emote),
        None => emotes.push((name, vec![emote])),
    }
    keep_emotes(shared, id, &emotes)
}

fn remove_emote(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let name = args.cast_string(1)?;
    let mut emotes = emotes_of(shared, id);
    let had = emotes.len();
    emotes.retain(|(own, _)| *own != name);
    if emotes.len() == had {
        return nothing();
    }
    keep_emotes(shared, id, &emotes)
}

fn get_emotes(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let table = emotes_table(lua, &emotes_of(shared, id))?;
    one(LuaValue::Table(table))
}

fn set_emotes(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let given = table_arg(args, 1)?.pairs::<String, Vec<f64>>();
    let mut emotes: Emotes = Vec::new();
    for pair in given {
        let (name, ids) = pair?;
        emotes.push((name, ids.into_iter().map(|id| id as i64).collect()));
    }
    // A table has no order of its own.
    emotes.sort();
    keep_emotes(shared, id, &emotes)
}

fn get_equipped(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let equipped = description::equipped(&shared.model.borrow(), id);
    let table = equipped_table(lua, &equipped)?;
    one(LuaValue::Table(table))
}

fn set_equipped(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let mut equipped: Equipped = Vec::new();
    let given = table_arg(args, 1)?.sequence_values::<LuaValue>();
    for (entry, at) in given.zip(1..) {
        equipped.push(match entry? {
            LuaValue::Table(entry) => {
                let slot: Option<f64> = entry.get("Slot")?;
                (entry.get("Name")?, slot.map_or(at, |slot| slot as i64))
            }
            LuaValue::String(name) => (name.to_string_lossy(), at),
            other if instance_of(&other).is_none() => return cannot_cast(&other, "string"),
            _ => return fail("an emote is a name, or a table with a Name and a Slot"),
        });
    }
    let mut model = shared.model.borrow_mut();
    or_fail(description::set_equipped(&mut model, id, &equipped))?;
    model.fire_named(id, "EquippedEmotesChanged", &[told(equipped)]);
    nothing()
}
