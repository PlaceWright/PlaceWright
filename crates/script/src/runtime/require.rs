//! `require` for ModuleScripts: runs a module once and caches what it returns.

use std::rc::Rc;

use mlua::thread::ThreadStatus;
use mlua::{Lua, MultiValue, Table, Value as LuaValue, Variadic};
use placewright_core::InstanceId;

use crate::instance::source_of;
use crate::runtime::call::{fail, guard, instance_of};
use crate::runtime::{OutputLevel, Shared};

const INVALID_ARGUMENT: &str = "Attempted to call require with invalid argument(s).";
const LOAD_ERROR: &str = "Requested module experienced an error while loading";

/// Where a module is in its life.
pub(crate) enum Module {
    /// It is running now; requiring it again is a cycle.
    Loading,
    /// It returned this value.
    Loaded(LuaValue),
    /// It failed; requiring it again fails again.
    Failed,
}

/// Adds `require` to the table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    raw.raw_set(
        "require",
        guard(lua, "require", move |lua, args| {
            let Some(id) = instance_of(args.get(0)) else {
                return fail(INVALID_ARGUMENT);
            };
            if !s.model.borrow().is_a(id, "ModuleScript").unwrap_or(false) {
                return fail(INVALID_ARGUMENT);
            }
            match s.modules.borrow().get(&id) {
                Some(Module::Loaded(value)) => return Ok(value.clone()),
                Some(Module::Loading) => return fail("Requested module was required recursively"),
                Some(Module::Failed) => return fail(LOAD_ERROR),
                None => {}
            }
            s.modules.borrow_mut().insert(id, Module::Loading);
            let result = run(lua, &s, id);
            let state = match &result {
                Ok(value) => Module::Loaded(value.clone()),
                Err(_) => Module::Failed,
            };
            s.modules.borrow_mut().insert(id, state);
            result
        })?,
    )
}

/// Runs a module to its end and gives the one value it returned.
fn run(lua: &Lua, shared: &Rc<Shared>, id: InstanceId) -> mlua::Result<LuaValue> {
    let (name, source) = {
        let model = shared.model.borrow();
        (
            model.full_name(id).unwrap_or_default(),
            source_of(&model, id),
        )
    };
    let thread = match shared.load(lua, &name, &source, Some(id)) {
        Ok(thread) => thread,
        Err(error) => {
            shared.report(&error);
            return fail(LOAD_ERROR);
        }
    };
    let Some(_nested) = shared.enter() else {
        return fail("Modules require each other too deeply");
    };
    let returned = match thread.resume::<MultiValue>(()) {
        Ok(returned) => returned,
        Err(error) => {
            shared.report(&error);
            return fail(LOAD_ERROR);
        }
    };
    if thread.status() == ThreadStatus::Resumable {
        // The module yielded. Stop it for good, so nothing resumes it later.
        shared.unschedule(&thread);
        let _ = shared.close.call::<Variadic<LuaValue>>(&thread);
        shared.emit(
            OutputLevel::Error,
            &format!("{name}: a ModuleScript must not yield while it loads"),
        );
        return fail(format!(
            "Module code yielded while loading, which is not supported: {name}"
        ));
    }
    let mut values = returned.into_vec();
    match (values.pop(), values.is_empty()) {
        (Some(value), true) => Ok(value),
        _ => fail("Module code did not return exactly one value"),
    }
}
