//! The script API of tools and seats: what a character holds, and what holds it.

use mlua::{Lua, MultiValue};
use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::InstanceId;

use super::{instance_arg, nothing, Methods};
use crate::runtime::call::{or_fail, Args};
use crate::runtime::Shared;

pub(super) const HUMANOID_METHODS: Methods =
    (HUMANOID, &[("EquipTool", equip), ("UnequipTools", unequip)]);

pub(super) const TOOL_METHODS: Methods = (
    "Tool",
    &[("Activate", activate), ("Deactivate", deactivate)],
);

pub(super) const SEAT_METHODS: Methods = ("Seat", &[("Sit", sit)]);
pub(super) const VEHICLE_SEAT_METHODS: Methods = ("VehicleSeat", &[("Sit", sit)]);

/// The signals the players' server fires on a `Tool`.
pub(super) const SIGNALS: &[&str] = &["Equipped", "Unequipped", "Activated", "Deactivated"];

fn equip(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let tool = instance_arg(shared, args, 1, "Tool")?;
    let mut model = shared.model.borrow_mut();
    if let Ok(Some(character)) = model.parent(id) {
        let mut server = shared.players.borrow_mut();
        or_fail(server.equip(&mut model, character, tool))?;
    }
    nothing()
}

fn unequip(_: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let mut model = shared.model.borrow_mut();
    if let Ok(Some(character)) = model.parent(id) {
        shared.players.borrow_mut().unequip(&mut model, character);
    }
    nothing()
}

fn activate(_: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let mut server = shared.players.borrow_mut();
    server.activate(&mut shared.model.borrow_mut(), id, true);
    nothing()
}

fn deactivate(_: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let mut server = shared.players.borrow_mut();
    server.activate(&mut shared.model.borrow_mut(), id, false);
    nothing()
}

fn sit(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let humanoid = instance_arg(shared, args, 1, HUMANOID)?;
    let mut server = shared.players.borrow_mut();
    or_fail(server.sit(&mut shared.model.borrow_mut(), id, humanoid))?;
    nothing()
}
