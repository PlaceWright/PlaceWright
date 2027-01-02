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

use placewright_core::Value;

use crate::instance::stored;
use crate::runtime::call::{error_message, fail, guard};
use crate::runtime::native::Native;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::{Code, Shared};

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

/// The tables scripts share. They are in the environment of each script and not in the
/// globals: Luau looks a name up in the globals once, as it loads a script, and an
/// `Actor`'s scripts have others.
pub(super) const SHARED_TABLES: [&str; 2] = ["_G", "shared"];

/// What `version()` gives. Its first number is never that of the engine a game was made
/// on, so a game that asks can tell the two apart.
const VERSION: &str = concat!("0.", env!("CARGO_PKG_VERSION"));

/// The shortest time the older `spawn` and `delay` wait, in seconds.
const LEGACY_DELAY_MINIMUM: f64 = 0.029;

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
    Native::join(&lua);
    let globals = lua.globals();
    for name in REMOVED {
        globals.raw_set(name, LuaValue::Nil)?;
    }
    // `_G` is a table scripts share, not the global table itself.
    globals.raw_set("_G", LuaValue::Nil)?;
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
    lua.sandbox(true)?;
    lua.set_compiler(super::compiler(super::Optimised::ToDebug, false));
    Ok(())
}

/// The environment of a function a script called from.
pub(super) fn environment_of(caller: &LuaValue) -> LuaValue {
    match caller {
        LuaValue::Function(caller) => caller.environment().map_or(LuaValue::Nil, LuaValue::Table),
        _ => LuaValue::Nil,
    }
}

/// Whether this place lets scripts load code from text, which only a server ever does:
/// `ServerScriptService.LoadStringEnabled`.
fn loads_strings(shared: &Shared) -> bool {
    let model = shared.model.borrow();
    let service = model.service("ServerScriptService");
    !shared.players.borrow().follows()
        && service.is_some_and(|service| {
            stored(&model, service, "LoadStringEnabled") == Some(Value::Bool(true))
        })
}

/// Adds the functions behind the remaining globals to the table the glue reads.
pub(crate) fn register_globals(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    let adopt = lua.create_function(move |lua, ()| {
        s.waiting_thread(lua);
        Ok(())
    })?;
    raw.raw_set("adopt", adopt)?;
    crate::direct::pace::register(lua, raw)?;
    let s = shared.clone();
    let has = lua.create_function(move |_, ()| {
        s.has_finalizers.set(true);
        Ok(())
    })?;
    raw.raw_set("has_finalizers", has)?;
    let s = shared.clone();
    let name = lua.create_function(move |_, ()| {
        let script = s.running.current_script();
        let name = script.and_then(|script| s.model.borrow().name(script).ok());
        Ok(name.map_or_else(String::new, |name| name.to_string()))
    })?;
    raw.raw_set("script_name", name)?;
    raw.raw_set("version", VERSION)?;

    let s = shared.clone();
    raw.raw_set("tick", lua.create_function(move |_, ()| Ok(s.unix_time()))?)?;
    let s = shared.clone();
    let time = lua.create_function(move |_, ()| Ok(s.scheduler.borrow().time()))?;
    raw.raw_set("time", time)?;
    let s = shared.clone();
    let elapsed = lua.create_function(move |_, ()| Ok(s.precise_time()))?;
    raw.raw_set("elapsed_time", elapsed)?;

    let s = shared.clone();
    raw.raw_set(
        "legacy_delay",
        guard(lua, "delay", move |lua, args| {
            let seconds = args.number_or(0, 0.0)?.max(LEGACY_DELAY_MINIMUM);
            let function = args.function(1)?;
            let thread = lua.create_thread(function.clone())?;
            s.running.own(&thread, s.running.of_function(&function));
            let task = Task::Thread {
                thread,
                args: Vec::new(),
                resume: ResumeWith::WaitedAndTime,
                parallel: s.parallel.is_now(),
            };
            s.schedule(task, |scheduler, task| scheduler.delay(seconds, task));
            Ok(())
        })?,
    )?;

    // The function that is given back runs in the environment of the code that asked.
    let s = shared.clone();
    raw.raw_set(
        "loadstring",
        guard(lua, "loadstring", move |lua, args| {
            if !loads_strings(&s) {
                return fail("loadstring() is not available");
            }
            let source = args.string(0)?;
            let name = match args.get(1) {
                LuaValue::Nil => format!("[string \"{}\"]", source.lines().next().unwrap_or("")),
                _ => args.string(1)?,
            };
            let name = name.trim_start_matches(['=', '@']).to_owned();
            let env = match environment_of(args.get(2)) {
                LuaValue::Table(env) => {
                    // Another chunk may now set the globals this one's code reads.
                    env.set_safeenv(false);
                    Some(env)
                }
                _ => None,
            };
            Ok(match s.function_of(lua, &name, &Code::Text(source), env) {
                Ok(function) => (LuaValue::Function(function), LuaValue::Nil),
                Err(error) => (LuaValue::Nil, s.text(&error_message(&error))),
            })
        })?,
    )
}
