//! The methods of the older movers and of a `Motor`.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use placewright_core::mover::{self, Moving};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{add_methods, or_fail, Args, Method};
use crate::runtime::Shared;

const ALL: [(&str, &[(&str, Method)]); 4] = [
    (
        "BodyPosition",
        &[("GetLastForce", last_force), ("lastForce", last_force)],
    ),
    // Documented never to say what the force was by its newer name.
    (
        "BodyVelocity",
        &[("GetLastForce", no_force), ("lastForce", last_force)],
    ),
    (
        "RocketPropulsion",
        &[("Fire", fire), ("fire", fire), ("Abort", abort)],
    ),
    ("Motor", &[("SetDesiredAngle", set_desired_angle)]),
];

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let of = |(class, list): &(&'static str, &'static [(&'static str, Method)])| {
        let class = *class;
        list.iter().map(move |(name, _)| (*name, class))
    };
    ALL.iter().flat_map(of)
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    for (class, list) in ALL {
        add_methods(lua, shared, raw, class, list)?;
    }
    Ok(())
}

fn state(s: &Shared, id: InstanceId) -> mlua::Result<Rc<Moving>> {
    or_fail(s.model.borrow().attached::<Moving>(id))
}

fn last_force(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let force = Value::Vector3(state(s, id)?.force.get());
    s.to_lua(lua, &force)?.into_lua_multi(lua)
}

fn no_force(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    s.to_lua(lua, &Value::Vector3([0.0; 3]))?
        .into_lua_multi(lua)
}

fn fire(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    mover::set_fired(&mut s.model.borrow_mut(), id, true);
    ().into_lua_multi(lua)
}

fn abort(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    mover::set_fired(&mut s.model.borrow_mut(), id, false);
    ().into_lua_multi(lua)
}

fn set_desired_angle(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let angle = Value::Number(args.cast_number(1)?);
    or_fail(s.model.borrow_mut().set(id, "DesiredAngle", angle))?;
    crate::runtime::signal::flush_if_immediate(s);
    ().into_lua_multi(lua)
}
