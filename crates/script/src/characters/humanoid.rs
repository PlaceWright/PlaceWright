//! The script API of a `Humanoid` that is not plain properties: `Move`, `GetState`,
//! `ChangeState` and its signals.
//!
//! Nothing here moves a character. The methods read and write the properties
//! `placewright_core::humanoid` names, and whoever simulates the character reads those
//! and fires the signals.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::humanoid::{self, HumanoidState, CLASS, STATE_ENUM};
use placewright_core::{EnumKey, InstanceId, Value};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

/// The methods only a `Humanoid` has.
pub(crate) const METHODS: [(&str, &str); 5] = [
    ("Move", CLASS),
    ("GetState", CLASS),
    ("ChangeState", CLASS),
    ("SetStateEnabled", CLASS),
    ("GetStateEnabled", CLASS),
];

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

/// The `Humanoid` a method was called on.
fn this(shared: &Shared, args: &Args, method: &str) -> mlua::Result<InstanceId> {
    let id = args.this()?;
    if shared.model.borrow().is_a(id, CLASS).unwrap_or(false) {
        Ok(id)
    } else {
        fail(format!(
            "Expected ':' not '.' calling member function {method}"
        ))
    }
}

/// A direction given relative to the current camera, as a direction of the world:
/// turned by the camera's turn about the vertical, so that -Z is the way the camera
/// faces along the ground; or, `swimming`, the way it looks, up and down too.
fn from_camera(shared: &Shared, direction: [f32; 3], swimming: bool) -> [f32; 3] {
    let model = shared.model.borrow();
    let camera = model
        .service("Workspace")
        .and_then(|workspace| model.get(workspace, "CurrentCamera").ok())
        .and_then(|camera| match camera {
            Value::Instance(Some(camera)) => model.get(camera, "CFrame").ok(),
            _ => None,
        });
    let Some(Value::CFrame(camera)) = camera else {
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

/// Adds the methods of `Humanoid` to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;

    let s = shared.clone();
    methods.raw_set(
        "Move",
        guard(lua, "Move", move |_, args| {
            let id = this(&s, &args, "Move")?;
            let given = args.get(1);
            if given.is_nil() {
                return fail("Argument 1 missing or nil");
            }
            let Ok(Value::Vector3(direction)) = from_lua(given) else {
                return fail(format!("Unable to cast {} to Vector3", cast_name(given)));
            };
            let relative = match args.get(2) {
                LuaValue::Nil => false,
                LuaValue::Boolean(relative) => *relative,
                other => return fail(format!("Unable to cast {} to bool", cast_name(other))),
            };
            let direction = if relative {
                let state = humanoid::state(&s.model.borrow(), id);
                from_camera(&s, direction, state == HumanoidState::Swimming)
            } else {
                direction
            };
            humanoid::set_walk_direction(&mut s.model.borrow_mut(), id, direction);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "GetState",
        guard(lua, "GetState", move |lua, args| {
            let id = this(&s, &args, "GetState")?;
            let state = humanoid::state(&s.model.borrow(), id);
            s.to_lua(lua, &state.value())
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "ChangeState",
        guard(lua, "ChangeState", move |_, args| {
            let id = this(&s, &args, "ChangeState")?;
            // Nil, a name that is no state and `None` ask for nothing.
            match state_argument(&s, args.get(1))? {
                Some(HumanoidState::None) | None => {}
                Some(state) => humanoid::set_state(&mut s.model.borrow_mut(), id, state),
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "SetStateEnabled",
        guard(lua, "SetStateEnabled", move |_, args| {
            let id = this(&s, &args, "SetStateEnabled")?;
            let enabled = match args.get(2) {
                LuaValue::Boolean(enabled) => *enabled,
                LuaValue::Nil => return fail("Argument 2 missing or nil"),
                other => return fail(format!("Unable to cast {} to bool", cast_name(other))),
            };
            if let Some(state) = state_argument(&s, args.get(1))? {
                humanoid::set_state_enabled(&s.model.borrow(), id, state, enabled);
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "GetStateEnabled",
        guard(lua, "GetStateEnabled", move |_, args| {
            let id = this(&s, &args, "GetStateEnabled")?;
            Ok(match state_argument(&s, args.get(1))? {
                Some(state) => humanoid::state_enabled(&s.model.borrow(), id, state),
                None => false,
            })
        })?,
    )
}
