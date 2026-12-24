//! `TeleportOptions` and `TeleportAsyncResult`, and the data of a teleport as a script
//! gives and gets it.

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::remote::Argument;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_roles::Destination;
use std::cell::RefCell;

use super::{Going, TeleportNews, OPTIONS, RESULT};
use crate::remote::carry;
use crate::runtime::call::{fail, or_fail, Args, Method};
use crate::runtime::{OutputLevel, Shared};

pub(super) const METHODS: &[(&str, Method)] =
    &[("SetTeleportData", set_data), ("GetTeleportData", get_data)];

/// The data set on a `TeleportOptions`, attached to it.
#[derive(Default)]
struct Data(RefCell<Option<Argument>>);

fn set_data(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let data = data_of(shared, lua, args.get(1))?;
    let kept = or_fail(shared.model.borrow().attached::<Data>(id))?;
    *kept.0.borrow_mut() = data;
    Ok(MultiValue::new())
}

fn get_data(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let kept = or_fail(shared.model.borrow().attached::<Data>(id))?;
    let data = kept.0.borrow().clone();
    Ok(MultiValue::from_iter([to_lua(shared, lua, data.as_ref())?]))
}

/// A copy of the data a script gives for a teleport. What cannot cross between servers
/// is left out, and the output says so.
pub(super) fn data_of(
    shared: &Shared,
    lua: &Lua,
    value: &LuaValue,
) -> mlua::Result<Option<Argument>> {
    if value.is_nil() {
        return Ok(None);
    }
    let (data, removed) = carry::between_servers(shared, lua, value)?;
    for what in removed {
        let text = format!(
            "teleport data cannot hold a value of type {what}, so it was taken out: use a \
             plain value in its place, such as a number or a name"
        );
        shared.emit(OutputLevel::Error, &text);
    }
    Ok(match data {
        Argument::Nil => None,
        data => Some(data),
    })
}

/// A script's own copy of teleport data; nil for none.
pub(super) fn to_lua(
    shared: &Shared,
    lua: &Lua,
    data: Option<&Argument>,
) -> mlua::Result<LuaValue> {
    data.map_or(Ok(LuaValue::Nil), |data| carry::copy(shared, lua, data))
}

/// What a `TeleportOptions` says.
#[derive(Default)]
pub(super) struct Chosen {
    /// `None` for a private server of a player, of which there are none.
    pub(super) to: Option<Destination>,
    pub(super) force_public: bool,
    pub(super) data: Option<Argument>,
}

/// Reads a `TeleportOptions`. More than one way of choosing a server is an error.
pub(super) fn read(model: &DataModel, id: InstanceId) -> mlua::Result<Chosen> {
    let of = model.read(id);
    let text = |name: &str| of.text(name).filter(|text| !text.is_empty());
    let mut ways = Vec::new();
    if let Some(id) = text("ReservedServerId") {
        ways.push(Some(Destination::Reserved(id.to_string())));
    }
    if text("VipServerId").is_some() {
        ways.push(None);
    }
    if let Some(code) = text("ReservedServerAccessCode") {
        ways.push(Some(Destination::Code(code.to_string())));
    }
    if of.flag("ShouldReserveServer", false) {
        ways.push(Some(Destination::NewReserved));
    }
    if let Some(job) = text("ServerInstanceId") {
        ways.push(Some(Destination::Server(job.to_string())));
    }
    let force_public = of.flag("ForcePublicServer", false);
    if ways.len() + usize::from(force_public) > 1 {
        return fail(
            "Incompatible Parameters: only one of ReservedServerId, VipServerId, \
             ReservedServerAccessCode, ShouldReserveServer, ServerInstanceId and \
             ForcePublicServer may be set",
        );
    }
    let data = or_fail(model.attached::<Data>(id))?.0.borrow().clone();
    Ok(Chosen {
        to: ways.pop().unwrap_or(Some(Destination::Public)),
        force_public,
        data,
    })
}

/// New options that send the player to the same place again: on a server everything the
/// teleport was asked with, on a client what its server told it.
pub(super) fn to_retry(
    shared: &Shared,
    player: InstanceId,
    news: &TeleportNews,
) -> Option<InstanceId> {
    let TeleportNews::Failed { job, data, .. } = news else {
        return None;
    };
    let mut model = shared.model.borrow_mut();
    let options = model.create_unchecked(OPTIONS).ok()?;
    let going = model.attached::<Going>(player).ok()?;
    let going = going.0.borrow();
    let mut set = |name: &str, value: Value| {
        let _ = model.set_unchecked(options, name, value);
    };
    match going.as_ref().map(|leaving| &leaving.to) {
        Some(Destination::Reserved(id)) => set("ReservedServerId", Value::string(id.as_str())),
        Some(Destination::Code(code)) => {
            set("ReservedServerAccessCode", Value::string(code.as_str()));
        }
        Some(Destination::NewReserved) => set("ShouldReserveServer", Value::Bool(true)),
        _ if !job.is_empty() => set("ServerInstanceId", Value::string(job.as_str())),
        _ => {}
    }
    if going.as_ref().is_some_and(|leaving| leaving.force_public) {
        set("ForcePublicServer", Value::Bool(true));
    }
    if let Ok(kept) = model.attached::<Data>(options) {
        *kept.0.borrow_mut() = data.clone();
    }
    Some(options)
}

/// What `TeleportAsync` gives back.
pub(super) fn result(
    shared: &Shared,
    lua: &Lua,
    private_server: &str,
    access_code: &str,
) -> mlua::Result<LuaValue> {
    let id = {
        let mut model = shared.model.borrow_mut();
        let id = or_fail(model.create_unchecked(RESULT))?;
        for (name, text) in [
            ("PrivateServerId", private_server),
            ("ReservedServerAccessCode", access_code),
        ] {
            or_fail(model.set_unchecked(id, name, Value::string(text)))?;
        }
        id
    };
    shared.instance(lua, id)
}
