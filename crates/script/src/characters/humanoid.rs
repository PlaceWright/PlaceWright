//! The script API of a `Humanoid` that is not plain properties: `Move`, `GetState`,
//! `ChangeState`, `TakeDamage` and its signals.
//!
//! Nothing here moves a character. The methods read and write the properties
//! `placewright_core::humanoid` names, and whoever simulates the character reads those
//! and fires the signals.

use mlua::{IntoLuaMulti, Lua, MultiValue, Value as LuaValue};
use placewright_core::humanoid::{self, HumanoidState, CLASS, STATE_ENUM};
use placewright_core::workspace::current_camera;
use placewright_core::{EnumKey, InstanceId, Value};

use super::Methods;
use crate::runtime::call::{fail, missing, or_fail, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

pub(super) const METHODS: Methods = (
    CLASS,
    &[
        ("Move", walk),
        ("GetState", get_state),
        ("ChangeState", change_state),
        ("SetStateEnabled", set_state_enabled),
        ("GetStateEnabled", get_state_enabled),
        ("TakeDamage", take_damage),
        ("takeDamage", take_damage),
        ("GetCanCollideOnDeath", collides_dead),
    ],
);

/// The signals a `Humanoid` has. Whoever simulates it fires them; the ones nothing
/// fires yet are listed so that a script can connect to them.
pub(crate) const SIGNALS: &[&str] = &[
    "StateChanged",
    "Running",
    "Jumping",
    "FreeFalling",
    "Died",
    "HealthChanged",
    "MoveToFinished",
    "Seated",
    "Climbing",
    "Swimming",
    "GettingUp",
    "FallingDown",
    "PlatformStanding",
    "Ragdoll",
    "Strafing",
    "StateEnabledChanged",
    "ApplyDescriptionFinished",
    "AnimationPlayed",
    "Touched",
];

/// A value's type as the error for a wrong argument names it.
fn cast_name(value: &LuaValue) -> String {
    match value {
        LuaValue::Number(_) | LuaValue::Integer(_) => "double".to_owned(),
        LuaValue::Boolean(_) => "bool".to_owned(),
        other => match from_lua(other) {
            Ok(Value::Enum(item)) => item.enum_name.to_string(),
            _ => script_type_name(other),
        },
    }
}

/// A direction given relative to the current camera, as a direction of the world:
/// turned by the camera's turn about the vertical, so that -Z is the way the camera
/// faces along the ground; or, `swimming`, the way it looks, up and down too.
fn from_camera(shared: &Shared, direction: [f32; 3], swimming: bool) -> [f32; 3] {
    let model = shared.model.borrow();
    let camera = current_camera(&model).and_then(|camera| model.read(camera).cframe("CFrame"));
    let Some(camera) = camera else {
        return direction;
    };
    if swimming {
        return [0, 1, 2].map(|axis| {
            let row = camera.rotation[axis];
            row[0] * direction[0] + row[1] * direction[1] + row[2] * direction[2]
        });
    }
    // A camera looking straight up or down has no look along the ground; its up
    // direction then points the way its top faces.
    let look = camera.look_vector();
    let up = camera.up_vector();
    let flat = [look, up]
        .into_iter()
        .map(|v| (v[0], v[2]))
        .find(|(x, z)| (x * x + z * z).sqrt() > 1e-3);
    let Some((x, z)) = flat else {
        return direction;
    };
    let length = (x * x + z * z).sqrt();
    let (fx, fz) = (x / length, z / length);
    // Forward is (fx, fz); right is forward turned a quarter turn clockwise from above.
    let (rx, rz) = (-fz, fx);
    let [dx, dy, dz] = direction;
    [dx * rx - dz * fx, dy, dx * rz - dz * fz]
}

/// The state an argument of `ChangeState` names, if it names one.
fn state_argument(shared: &Shared, value: &LuaValue) -> mlua::Result<Option<HumanoidState>> {
    let number = match from_lua(value) {
        Ok(Value::Enum(item)) if &*item.enum_name == STATE_ENUM => Some(item.value),
        Ok(Value::Enum(item)) => {
            return fail(format!("Unable to cast {} to {STATE_ENUM}", item.enum_name))
        }
        Ok(Value::String(name)) => {
            let model = shared.model.borrow();
            let item = model.class_db().enum_item(STATE_ENUM, EnumKey::Name(&name));
            item.map(|item| item.value)
        }
        Ok(Value::Number(n)) if n.fract() == 0.0 && (0.0..=255.0).contains(&n) => Some(n as u32),
        _ => None,
    };
    Ok(number.and_then(HumanoidState::from_number))
}

/// `Humanoid:Move`. The driver of a vehicle seat steers it as it would walk, whichever
/// way the camera looks.
pub(super) fn walk(
    _: &Lua,
    shared: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let given = args.get(1);
    if given.is_nil() {
        return missing(1);
    }
    let Ok(Value::Vector3(direction)) = from_lua(given) else {
        return fail(format!("Unable to cast {} to Vector3", cast_name(given)));
    };
    let relative = match args.get(2) {
        LuaValue::Nil => false,
        LuaValue::Boolean(relative) => *relative,
        other => return fail(format!("Unable to cast {} to bool", cast_name(other))),
    };
    let (state, seat) = {
        let model = shared.model.borrow();
        let seat = humanoid::seat_of(&model, id)
            .filter(|seat| model.is_a(*seat, "VehicleSeat") == Ok(true))
            .and_then(|seat| model.read(seat).cframe("CFrame"));
        (humanoid::state(&model, id), seat)
    };
    let direction = match (relative, seat) {
        (true, Some(seat)) => seat.vector_to_world(direction),
        (true, None) => from_camera(shared, direction, state == HumanoidState::Swimming),
        (false, _) => direction,
    };
    humanoid::set_walk_direction(&mut shared.model.borrow_mut(), id, direction);
    Ok(MultiValue::new())
}

/// No rules of ours say how the dead collide, so the script's own answer stands.
fn collides_dead(lua: &Lua, _: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    matches!(args.get(2), LuaValue::Boolean(true)).into_lua_multi(lua)
}

fn get_state(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let state = humanoid::state(&shared.model.borrow(), id);
    shared.to_lua(lua, &state.value())?.into_lua_multi(lua)
}

fn change_state(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    // Nil, a name that is no state and `None` ask for nothing, as does a state that
    // is off.
    match state_argument(shared, args.get(1))? {
        Some(HumanoidState::None) | None => {}
        Some(state) => {
            let mut model = shared.model.borrow_mut();
            if humanoid::state_enabled(&model, id, state) {
                humanoid::set_state(&mut model, id, state);
            }
        }
    }
    Ok(MultiValue::new())
}

fn set_state_enabled(
    _: &Lua,
    shared: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let enabled = match args.get(2) {
        LuaValue::Boolean(enabled) => *enabled,
        LuaValue::Nil => return missing(2),
        other => return fail(format!("Unable to cast {} to bool", cast_name(other))),
    };
    if let Some(state) = state_argument(shared, args.get(1))? {
        let mut model = shared.model.borrow_mut();
        let was = humanoid::state_enabled(&model, id, state);
        humanoid::set_state_enabled(&model, id, state, enabled);
        if was != enabled {
            let told = [state.value(), Value::Bool(enabled)];
            model.fire_named(id, "StateEnabledChanged", &told);
        }
    }
    Ok(MultiValue::new())
}

fn get_state_enabled(
    lua: &Lua,
    shared: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let state = state_argument(shared, args.get(1))?;
    let model = shared.model.borrow();
    let enabled = state.is_some_and(|state| humanoid::state_enabled(&model, id, state));
    enabled.into_lua_multi(lua)
}

/// Whether a `ForceField` protects the `Humanoid`: one in its character, in its root
/// part, or in a model the character is in.
fn is_protected(shared: &Shared, id: InstanceId) -> bool {
    let model = shared.model.borrow();
    let has_field = |id| {
        let field = model.find_first_child_of_class(id, "ForceField");
        matches!(field, Ok(Some(_)))
    };
    if humanoid::root_part(&model, id).is_some_and(|(_, root)| has_field(root)) {
        return true;
    }
    let mut above = model.parent(id).ok().flatten();
    while let Some(holder) = above.filter(|holder| model.is_a(*holder, "Workspace") != Ok(true)) {
        if has_field(holder) {
            return true;
        }
        above = model.parent(holder).ok().flatten();
    }
    false
}

fn take_damage(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let amount = args.number(1)?;
    if is_protected(shared, id) {
        return Ok(MultiValue::new());
    }
    let health = {
        let model = shared.model.borrow();
        let read = |name: &str| model.read(id).any_number(name).unwrap_or(0.0);
        // The dead take no damage and are not healed.
        if humanoid::state(&model, id) == HumanoidState::Dead {
            return Ok(MultiValue::new());
        }
        (read("Health") - amount).clamp(0.0, read("MaxHealth").max(0.0))
    };
    let health = Value::Number(health);
    or_fail(shared.model.borrow_mut().set(id, "Health", health))?;
    Ok(MultiValue::new())
}
