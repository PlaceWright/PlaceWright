//! `InsertService`, and `AssetService:LoadAssetAsync`: a copy of a model of the game's
//! own. What asks the marketplace for something finds an empty one.

use std::rc::Rc;

use mlua::{Lua, MultiValue, Thread};
use placewright_core::{InstanceId, Value};

use super::models;
use crate::remote::decides;
use crate::runtime::call::{cannot_cast, fail, or_fail, Args};
use crate::runtime::services::{nothing, one, settle, Does, ServiceMethod};
use crate::runtime::Shared;

const INSERT: &str = "InsertService";

pub(super) const METHODS: &[ServiceMethod] = &[
    (INSERT, "LoadAsset", Does::Waits(load)),
    (INSERT, "loadAsset", Does::Waits(load)),
    (INSERT, "LoadAssetVersion", Does::Waits(load)),
    (
        super::details::ASSETS,
        "LoadAssetAsync",
        Does::Waits(load_sandboxed),
    ),
    (INSERT, "GetLatestAssetVersionAsync", Does::Waits(version)),
    (INSERT, "Insert", Does::Answers(insert)),
    (INSERT, "ApproveAssetId", Does::Answers(approve)),
    (INSERT, "ApproveAssetVersionId", Does::Answers(approve)),
    (INSERT, "GetFreeModels", Does::Waits(search)),
    (INSERT, "GetFreeModelsAsync", Does::Waits(search)),
    (INSERT, "GetFreeDecals", Does::Waits(search)),
    (INSERT, "GetFreeDecalsAsync", Does::Waits(search)),
    (INSERT, "GetBaseCategories", Does::Waits(no_sets)),
    (INSERT, "GetBaseSets", Does::Waits(no_sets)),
    (INSERT, "GetCollection", Does::Waits(no_sets)),
    (INSERT, "GetUserCategories", Does::Waits(no_sets)),
    (INSERT, "GetUserSets", Does::Waits(no_sets)),
];

/// The asset id a call is given.
pub(super) fn asset_arg(args: &Args, index: usize) -> mlua::Result<i64> {
    let id = args.cast_number(index)?;
    if id.is_finite() {
        Ok(id as i64)
    } else {
        cannot_cast(args.get(index), "int64")
    }
}

/// Only a game server has the models: what a client sees of one is replicated to it.
fn server_only(shared: &Shared, method: &str) -> mlua::Result<()> {
    if decides(shared) {
        Ok(())
    } else {
        fail(format!("{method} can only be called by the server"))
    }
}

/// A new `Model` with a copy of all the asset holds, for a script.
fn copy(shared: &Shared, id: i64, sandboxed: bool) -> mlua::Result<InstanceId> {
    let holder = or_fail(models::get(shared, id))?;
    let mut model = shared.model.borrow_mut();
    let copy = or_fail(model.clone_tree(holder))?;
    if sandboxed {
        or_fail(model.set_unchecked(copy, "Sandboxed", Value::Bool(true)))?;
    }
    Ok(copy)
}

fn give(shared: &Rc<Shared>, lua: &Lua, id: i64, thread: Thread, sandboxed: bool) {
    models::when(shared, lua, vec![id], move |shared, lua| {
        let made = copy(shared, id, sandboxed);
        let made = made.and_then(|copy| Ok(vec![shared.instance(lua, copy)?]));
        settle(shared, lua, thread, made);
    });
}

/// `LoadAsset` and `LoadAssetVersion`. A pack holds each asset once, as its newest
/// version was, so an asset's version goes by the asset's own id.
fn load(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    server_only(shared, "LoadAsset")?;
    give(shared, lua, asset_arg(args, 1)?, thread, false);
    Ok(())
}

fn load_sandboxed(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    server_only(shared, "LoadAssetAsync")?;
    give(shared, lua, asset_arg(args, 1)?, thread, true);
    Ok(())
}

fn version(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    server_only(shared, "GetLatestAssetVersionAsync")?;
    let id = asset_arg(args, 1)?;
    models::when(shared, lua, vec![id], move |shared, lua| {
        let found = or_fail(models::get(shared, id));
        let found = found.map(|_| vec![mlua::Value::Number(id as f64)]);
        settle(shared, lua, thread, found);
    });
    Ok(())
}

fn insert(_: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let Some(given) = args.optional_instance(1)? else {
        return crate::runtime::call::missing(1);
    };
    let mut model = shared.model.borrow_mut();
    let workspace = model.service("Workspace");
    or_fail(model.set_parent(given, workspace))?;
    nothing()
}

/// Once approved an asset for loading, and does nothing now, as documented.
fn approve(_: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    nothing()
}

/// A page of a search that found nothing: the marketplace is the platform's.
fn search(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let page = lua.create_table()?;
    page.raw_set("CurrentStartIndex", 1)?;
    page.raw_set("TotalCount", 0)?;
    page.raw_set("Results", lua.create_table()?)?;
    let pages = one(lua, lua.create_sequence_from([page])?)?.into_vec();
    settle(shared, lua, thread, Ok(pages));
    Ok(())
}

/// The sets were taken off the platform long ago; there are none.
fn no_sets(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let none = one(lua, lua.create_table()?)?.into_vec();
    settle(shared, lua, thread, Ok(none));
    Ok(())
}
