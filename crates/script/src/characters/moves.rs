//! `Humanoid:MoveTo` and what tells how a character moves.

use mlua::{IntoLuaMulti, Lua, MultiValue, Value as LuaValue};
use placewright_core::humanoid::{self, CLASS, ROOT_VELOCITY};
use placewright_core::value::vector::sub;
use placewright_core::{InstanceId, Value};

use super::Methods;
use crate::runtime::call::{cannot_cast, instance_of, Args};
use crate::runtime::Shared;

pub(super) const METHODS: Methods = (
    CLASS,
    &[
        ("MoveTo", move_to),
        ("GetMoveVelocity", move_velocity),
        ("GetRelativeVelocityAtFloor", velocity_at_floor),
    ],
);

fn move_to(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?;
    let part = instance_of(args.get(2));
    let is_part = |part| shared.model.borrow().is_a(part, "BasePart") == Ok(true);
    if !args.get(2).is_nil() && !part.is_some_and(is_part) {
        return cannot_cast(args.get(2), "BasePart");
    }
    let follows = shared.players.borrow().follows();
    humanoid::request_walk(&mut shared.model.borrow_mut(), id, point, part, follows);
    Ok(MultiValue::new())
}

fn vector(lua: &Lua, shared: &Shared, vector: [f32; 3]) -> mlua::Result<MultiValue> {
    let vector: LuaValue = shared.to_lua(lua, &Value::Vector3(vector))?;
    vector.into_lua_multi(lua)
}

/// The velocity the character is trying to walk at.
fn move_velocity(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let velocity = {
        let model = shared.model.borrow();
        let read = model.read(id);
        let speed = read.number("WalkSpeed", 16.0);
        let way = read.vector("MoveDirection").unwrap_or_default();
        way.map(|n| n * speed)
    };
    vector(lua, shared, velocity)
}

/// The velocity of the character as what it stands on sees it.
fn velocity_at_floor(
    lua: &Lua,
    shared: &Shared,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let velocity = {
        let model = shared.model.borrow();
        let root = humanoid::root_part(&model, id);
        let own = root.and_then(|(_, root)| model.read(root).vector(ROOT_VELOCITY));
        let floor = humanoid::observed(&model, id).floor_velocity.get();
        sub(own.unwrap_or_default(), floor)
    };
    vector(lua, shared, velocity)
}
