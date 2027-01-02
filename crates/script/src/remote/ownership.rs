//! The network ownership methods of `BasePart`. What a script asks is kept with the tree,
//! where the game server's host finds it.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, Table};
use placewright_core::ownership::{Ownership, Wish};
use placewright_core::InstanceId;

use crate::remote::{decides, session};
use crate::runtime::call::{fail, guard, instance_of, Args};
use crate::runtime::Shared;

pub(crate) const PART: &str = "BasePart";

const NOT_THE_SERVER: &str = "Network Ownership API can only be called from the Server.";
const NOT_IN_WORKSPACE: &str =
    "Can only call Network Ownership API on a part that is descendent of Workspace";
const ANCHORED: &str =
    "Network Ownership API cannot be called on Anchored parts or parts welded to Anchored parts.";

/// Why a part's ownership can be neither read nor set, if it cannot.
fn refusal(shared: &Shared, part: InstanceId) -> Option<&'static str> {
    if !decides(shared) {
        return Some(NOT_THE_SERVER);
    }
    let model = shared.model.borrow();
    let workspace = model.service("Workspace");
    let inside = workspace.is_some_and(|w| model.is_descendant_of(part, w) == Ok(true));
    if !inside {
        return Some(NOT_IN_WORKSPACE);
    }
    let held = Ownership::of(&model).is_some_and(|ownership| ownership.is_held(part));
    (held || model.read(part).flag("Anchored", false)).then_some(ANCHORED)
}

/// The part a method was called on, and the owners it is among.
fn ownable(shared: &Shared, args: &Args) -> mlua::Result<(InstanceId, Rc<Ownership>)> {
    let part = args.this_of(shared, PART)?;
    if let Some(why) = refusal(shared, part) {
        return fail(why);
    }
    match Ownership::of(&shared.model.borrow()) {
        Some(ownership) => Ok((part, ownership)),
        None => fail(NOT_IN_WORKSPACE),
    }
}

/// Adds the methods to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, methods: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    let set = guard(lua, "SetNetworkOwner", move |_, args| {
        let (part, ownership) = ownable(&s, &args)?;
        let wish = if args.get(1).is_nil() {
            Wish::Server
        } else {
            match instance_of(args.get(1)) {
                Some(id) if s.model.borrow().is_a(id, session::PLAYER) == Ok(true) => {
                    Wish::Player(id)
                }
                _ => return fail("SetNetworkOwner: playerInstance must be a Player or nil"),
            }
        };
        ownership.ask(part, wish);
        Ok(())
    })?;
    methods.raw_set("SetNetworkOwner", set)?;

    let s = shared.clone();
    let auto = guard(lua, "SetNetworkOwnershipAuto", move |_, args| {
        let (part, ownership) = ownable(&s, &args)?;
        ownership.ask(part, Wish::Auto);
        Ok(())
    })?;
    methods.raw_set("SetNetworkOwnershipAuto", auto)?;

    let s = shared.clone();
    let owner = guard(lua, "GetNetworkOwner", move |lua, args| {
        let (part, ownership) = ownable(&s, &args)?;
        match ownership.owner(part) {
            Some(player) => s.instance(lua, player),
            None => Ok(mlua::Value::Nil),
        }
    })?;
    methods.raw_set("GetNetworkOwner", owner)?;

    let s = shared.clone();
    let is_auto = guard(lua, "GetNetworkOwnershipAuto", move |_, args| {
        let (part, ownership) = ownable(&s, &args)?;
        Ok(ownership.wish([&part]) == Wish::Auto)
    })?;
    methods.raw_set("GetNetworkOwnershipAuto", is_auto)?;

    let s = shared.clone();
    let can = guard(lua, "CanSetNetworkOwnership", move |lua, args| {
        let part = args.this_of(&s, PART)?;
        match refusal(&s, part) {
            Some(why) => (false, why).into_lua_multi(lua),
            None => true.into_lua_multi(lua),
        }
    })?;
    methods.raw_set("CanSetNetworkOwnership", can)
}
