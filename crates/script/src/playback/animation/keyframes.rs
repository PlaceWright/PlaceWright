//! `KeyframeSequence`, `Keyframe` and `Pose` as scripts build and read them. Each `Add`
//! parents what it is given and each `Remove` takes it out again, whatever its class;
//! each `Get` lists the children.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::InstanceId;

use super::{add, instances, nothing};
use crate::runtime::call::{missing, or_fail, Args};
use crate::runtime::Shared;

fn put(_: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> mlua::Result<LuaValue> {
    let Some(child) = args.optional_instance(1)? else {
        return missing(1);
    };
    or_fail(s.model.borrow_mut().set_parent(child, Some(id)))?;
    nothing()
}

fn take(_: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> mlua::Result<LuaValue> {
    let Some(child) = args.optional_instance(1)? else {
        return missing(1);
    };
    let mut model = s.model.borrow_mut();
    if model.parent(child) == Ok(Some(id)) {
        or_fail(model.set_parent(child, None))?;
    }
    nothing()
}

/// The children of an instance that are of a class.
pub(super) fn children_of(
    lua: &Lua,
    s: &Rc<Shared>,
    id: InstanceId,
    class: &str,
) -> mlua::Result<LuaValue> {
    let children = {
        let model = s.model.borrow();
        let mut children = or_fail(model.children(id))?;
        children.retain(|child| model.read(*child).is(class));
        children
    };
    instances(lua, s, &children)
}

/// Adds the methods to the table the glue wraps.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add(
        lua,
        shared,
        raw,
        &[
            ("AddKeyframe", put),
            ("RemoveKeyframe", take),
            ("GetKeyframes", |lua, s, id, _| {
                children_of(lua, s, id, "Keyframe")
            }),
            ("AddMarker", put),
            ("RemoveMarker", take),
            ("AddPose", put),
            ("RemovePose", take),
            ("GetPoses", |lua, s, id, _| {
                children_of(lua, s, id, "PoseBase")
            }),
            ("AddSubPose", put),
            ("RemoveSubPose", take),
            ("GetSubPoses", |lua, s, id, _| {
                children_of(lua, s, id, "Instance")
            }),
        ],
    )
}
