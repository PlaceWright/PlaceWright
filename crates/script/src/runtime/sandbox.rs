//! The Luau state scripts run in, and what is kept out of it.
//!
//! Scripts get Luau's own safe libraries and nothing of the host. `loadstring` and the
//! file-based `require` that `mlua` adds are removed, the `os` library tells the time the
//! host gives (see [`super::clock`]), and chunks are loaded as text only.
//! Once the globals are in place the state is put in Luau's sandbox mode, which makes
//! the global table and every library read-only; each chunk then runs in its own
//! environment table that reads through to those globals.

use std::rc::Rc;

use mlua::{Function, Lua, LuaOptions, StdLib, Table, Value as LuaValue, Variadic};

use crate::runtime::call::guard;
use crate::runtime::Shared;

/// Globals that must not exist. Most are absent already; this makes sure.
const REMOVED: [&str; 7] = [
    "loadstring",
    "require",
    "load",
    "loadfile",
    "dofile",
    "io",
    "package",
];

/// A state with the safe libraries and without the removed globals.
pub(crate) fn new_state() -> mlua::Result<Lua> {
    let libraries = StdLib::COROUTINE
        | StdLib::TABLE
        | StdLib::OS
        | StdLib::STRING
        | StdLib::UTF8
        | StdLib::BIT
        | StdLib::MATH
        | StdLib::BUFFER
        | StdLib::VECTOR
        | StdLib::DEBUG;
    let lua = Lua::new_with(libraries, LuaOptions::default())?;
    let globals = lua.globals();
    for name in REMOVED {
        globals.raw_set(name, LuaValue::Nil)?;
    }
    // `_G` is a table scripts share and may write to, not the global table itself.
    globals.raw_set("_G", lua.create_table()?)?;
    // Luau seeds its random numbers from the clock; the runtime must not depend on it.
    let math: Table = globals.raw_get("math")?;
    math.raw_get::<Function>("randomseed")?.call::<()>(0)?;
    Ok(lua)
}

/// Replaces the `os` library with one that reads the runtime's clock.
pub(crate) fn register_os(lua: &Lua, shared: &Rc<Shared>, libraries: &Table) -> mlua::Result<()> {
    let original: Table = lua.globals().raw_get("os")?;
    let os = lua.create_table()?;

    let s = shared.clone();
    os.raw_set(
        "clock",
        guard(lua, "clock", move |_, _| Ok(s.precise_time()))?,
    )?;

    let s = shared.clone();
    let time: Function = original.raw_get("time")?;
    os.raw_set(
        "time",
        guard(lua, "time", move |_, args| {
            if args.get(0).is_nil() {
                Ok(Variadic::from_iter([LuaValue::Number(
                    s.unix_time().floor(),
                )]))
            } else {
                time.call::<Variadic<LuaValue>>(args.get(0))
            }
        })?,
    )?;

    let s = shared.clone();
    let date: Function = original.raw_get("date")?;
    os.raw_set(
        "date",
        guard(lua, "date", move |_, args| {
            let format = if args.get(0).is_nil() {
                "%c".to_owned()
            } else {
                args.string(0)?
            };
            let seconds = args.number_or(1, s.unix_time().floor())?;
            // Luau's own function is always asked for the date in UTC: a local date is
            // the UTC date of a moment as far ahead as local time is.
            let (format, seconds) = if format.starts_with('!') {
                (format, seconds)
            } else {
                let ahead = s.clock.local_offset(seconds);
                (format!("!{format}"), seconds + ahead)
            };
            date.call::<Variadic<LuaValue>>((format, seconds))
        })?,
    )?;

    let difftime: Function = original.raw_get("difftime")?;
    os.raw_set(
        "difftime",
        guard(lua, "difftime", move |_, args| {
            difftime.call::<Variadic<LuaValue>>((args.number(0)?, args.number_or(1, 0.0)?))
        })?,
    )?;

    libraries.raw_set("os", os)
}

/// Turns on Luau's sandbox mode. Call once every global is in place.
pub(crate) fn seal(lua: &Lua) -> mlua::Result<()> {
    let shared_table: Table = lua.globals().raw_get("_G")?;
    lua.sandbox(true)?;
    // Sandbox mode made every table in the globals read-only; `_G` stays writable.
    shared_table.set_readonly(false);
    Ok(())
}
