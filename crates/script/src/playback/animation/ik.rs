//! What scripts call on an `IKControl`: its chain, and where it aims. What it does to the
//! joints is the [step](super::tracks::step)'s.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};
use placewright_rig::ik;

use super::add;
use crate::instance::refused::call_of_roblox;
use crate::runtime::call::{cannot_cast, missing, Args};
use crate::runtime::Shared;

/// The joints of a control's chain, each in the world and as the one before sees it.
fn nodes(shared: &Shared, control: InstanceId) -> Vec<[CFrame; 2]> {
    ik::chain(&shared.model.borrow(), control)
}

fn frame(lua: &Lua, shared: &Shared, frame: Option<CFrame>) -> mlua::Result<LuaValue> {
    shared.to_lua(lua, &Value::CFrame(frame.unwrap_or(CFrame::IDENTITY)))
}

/// The joint an index names, counted from 1, seen from the world or from the one before.
fn node(
    lua: &Lua,
    shared: &Shared,
    control: InstanceId,
    args: &Args,
    seen: usize,
) -> mlua::Result<LuaValue> {
    let index = match args.get(1) {
        LuaValue::Nil => return missing(1),
        LuaValue::String(text) => text.to_str()?.trim().parse::<f64>().ok(),
        LuaValue::Integer(_) | LuaValue::Number(_) => Some(args.cast_number(1)?),
        _ => None,
    };
    let Some(index) = index else {
        return cannot_cast(args.get(1), "int");
    };
    // A number below 1, or that is none, names no joint.
    let index = (index >= 1.0).then(|| index as usize - 1);
    let found = index.and_then(|index| nodes(shared, control).get(index).map(|node| node[seen]));
    frame(lua, shared, found)
}

fn aimed(shared: &Shared, control: InstanceId, smoothed: usize) -> Option<CFrame> {
    let controls = shared.animation.controls.borrow();
    controls.aimed(control).map(|both| both[smoothed])
}

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add(
        lua,
        shared,
        raw,
        &[
            ("GetChainCount", |_, s, control, _| {
                let bones = nodes(s, control).len().saturating_sub(1);
                Ok(LuaValue::Number(bones as f64))
            }),
            ("GetChainLength", |_, s, control, _| {
                let nodes = nodes(s, control);
                let bone =
                    |two: &[[CFrame; 2]]| length(sub(two[1][0].position, two[0][0].position));
                let whole = nodes
                    .windows(2)
                    .map(bone)
                    .fold(0.0, |whole, bone| whole + bone);
                Ok(LuaValue::Number(f64::from(whole)))
            }),
            ("GetNodeWorldCFrame", |lua, s, control, args| {
                node(lua, s, control, args, 0)
            }),
            ("GetNodeLocalCFrame", |lua, s, control, args| {
                node(lua, s, control, args, 1)
            }),
            ("GetRawFinalTarget", |lua, s, control, _| {
                frame(lua, s, aimed(s, control, 0))
            }),
            ("GetSmoothedFinalTarget", |lua, s, control, _| {
                frame(lua, s, aimed(s, control, 1))
            }),
            ("Solve", |_, _, _, _| call_of_roblox("Solve")),
        ],
    )
}
