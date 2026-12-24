//! The methods of `InputAction` and `InputBinding`.

use mlua::{Lua, MultiValue};
use placewright_core::{InstanceId, Value};

use super::settling::{say_state, settle};
use super::{is_enabled, Kind, ACTION};
use crate::interface::{nothing, one};
use crate::runtime::call::{fail, missing, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

/// The state a script fires, which must be of the action's kind.
fn state_arg(args: &Args, kind: Kind) -> mlua::Result<Value> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let given = from_lua(args.get(1))
        .ok()
        .and_then(|value| kind.given(value));
    given.map_or_else(
        || {
            fail(format!(
                "Fire expected a {} for the action's Type, got {}",
                kind.name(),
                script_type_name(args.get(1))
            ))
        },
        Ok,
    )
}

pub(super) fn fire_action(
    _: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let kind = Kind::of(&s.model.borrow(), id);
    let value = state_arg(args, kind)?;
    if is_enabled(&s.model.borrow(), id) {
        say_state(s, id, kind, value);
    }
    nothing()
}

pub(super) fn get_state(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let state = s.bindings.states.borrow().get(&id).cloned();
    let state = state.unwrap_or_else(|| Kind::of(&s.model.borrow(), id).rest());
    one(lua, s, &state)
}

pub(super) fn fire_binding(
    _: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let action = {
        let model = s.model.borrow();
        if model.read(id).item("Type", 0) != 1 {
            return fail("Fire can only be called on an InputBinding whose Type is Scriptable");
        }
        let action = model.parent(id).ok().flatten();
        action.filter(|action| model.is_a(*action, ACTION) == Ok(true))
    };
    let Some(action) = action else {
        return nothing();
    };
    let kind = Kind::of(&s.model.borrow(), action);
    let value = state_arg(args, kind)?;
    if is_enabled(&s.model.borrow(), action) {
        s.bindings.fired.borrow_mut().insert(id, value);
        settle(s, action);
    }
    nothing()
}

/// How the device is held is asked of it each time, so there is nothing to begin anew.
pub(super) fn recalibrate(
    _: &Lua,
    _: &Shared,
    _: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    nothing()
}
