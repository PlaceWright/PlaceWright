//! The script API of `SensorBase` and its kin. What a sensor finds is looked for when a
//! script reads it, by whoever simulates the world.

use mlua::{IntoLuaMulti, Lua, MultiValue};
use placewright_core::sensor::{self, CHANGED, CLASS};
use placewright_core::{DataModel, InstanceId, Value};

use super::{nothing, Methods};
use crate::runtime::call::Args;
use crate::runtime::Shared;
use crate::world::parts::ask;

/// The sensor that feels the air.
const FLUID: &str = "FluidForceSensor";

pub(super) const METHODS: Methods = (CLASS, &[("Sense", sense)]);
pub(super) const FLUID_METHODS: Methods = (FLUID, &[("EvaluateAsync", evaluate)]);
pub(super) const SIGNALS: &[&str] = &[CHANGED];

/// Has a sensor look, if a script is about to read what it finds. The tree is not
/// borrowed here.
pub(crate) fn refresh(shared: &Shared, id: InstanceId, property: &str) {
    if sensor::is_output(property) && is_automatic(&shared.model.borrow(), id) {
        look(shared, id);
    }
}

/// Whether the instance is a sensor that looks for itself.
fn is_automatic(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, CLASS) == Ok(true) && !sensor::is_manual(model, id)
}

fn look(shared: &Shared, id: InstanceId) {
    let found = ask(shared, |world, model| world.sense(model, id)).flatten();
    if let Some(found) = found {
        sensor::note(&mut shared.model.borrow_mut(), id, found);
    }
}

/// What a sensor that looks for itself last found.
pub(super) fn worked_out(model: &DataModel, id: InstanceId, property: &str) -> Option<Value> {
    if !sensor::is_output(property) || !is_automatic(model, id) {
        return None;
    }
    let values = sensor::last(model, id)?.values();
    let found = values.into_iter().find(|(name, _)| *name == property);
    found.map(|(_, value)| value)
}

/// A script set a property of a sensor: one it now writes itself keeps what it last
/// found, and says so when a script changes that.
pub(super) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    let mode = property == "UpdateType";
    if !mode && !sensor::is_output(property) {
        return;
    }
    let mut model = shared.model.borrow_mut();
    if model.is_a(id, CLASS) != Ok(true) || !sensor::is_manual(&model, id) {
        return;
    }
    if mode {
        let last = sensor::last(&model, id).map(|last| last.values());
        for (name, value) in last.unwrap_or_default() {
            // Fails only for a sensor already gone.
            let _ = model.set_unchecked(id, name, value);
        }
    } else {
        let now = sensor::written(&model, id);
        sensor::note(&mut model, id, now);
    }
}

fn sense(_: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    if is_automatic(&shared.model.borrow(), id) {
        look(shared, id);
    }
    nothing()
}

fn evaluate(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let moves = [args.cast_vector3(1)?, args.cast_vector3(2)?];
    let at = args.cast_cframe(3)?;
    let felt = ask(shared, |world, model| {
        let part = model.parent(id).ok()??;
        Some(world.fluid_force(model, part, moves, &at))
    });
    let felt = felt.flatten().unwrap_or_default();
    let mut answer = Vec::with_capacity(3);
    for vector in [felt.force, felt.torque, felt.center] {
        answer.push(shared.to_lua(lua, &Value::Vector3(vector))?);
    }
    MultiValue::from_iter(answer).into_lua_multi(lua)
}
