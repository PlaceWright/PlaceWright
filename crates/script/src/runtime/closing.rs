//! The end of a game: the functions given to `game:BindToClose`, the older `OnClose`, and
//! the `Close` event. The host says when it begins and asks when it is over, so that how
//! long it may take is the host's.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, Table, Thread, Value as LuaValue};
use placewright_core::Value;

use crate::runtime::call::{fail, guard};
use crate::runtime::{signal, Shared};

/// The items of `CloseReason` a host can mean.
const DEVELOPER_SHUTDOWN: u32 = 2;
const SERVER_EMPTY: u32 = 4;

/// What runs when the game closes.
#[derive(Default)]
pub(crate) struct ClosingState {
    bound: RefCell<Vec<Function>>,
    /// The function a script gave as `game.OnClose`.
    callback: RefCell<Option<Function>>,
    begun: Cell<bool>,
    running: RefCell<Vec<Thread>>,
}

/// Sets `game.OnClose`, or takes it away for nil.
pub(crate) fn set_callback(shared: &Shared, value: &LuaValue) -> mlua::Result<()> {
    let callback = match value {
        LuaValue::Function(function) => Some(function.clone()),
        LuaValue::Nil => None,
        _ => return fail("OnClose is a callback member of DataModel; it takes a function"),
    };
    shared.closing.callback.replace(callback);
    Ok(())
}

/// Starts the end: fires `Close` and runs every bound function, each in its own thread.
pub(crate) fn begin(shared: &Shared, lua: &Lua) {
    let state = &shared.closing;
    if state.begun.replace(true) {
        return;
    }
    let (root, is_empty) = {
        let model = shared.model.borrow();
        let players = model.service("Players");
        let of = players.and_then(|players| model.children(players).ok());
        let anyone = of.is_some_and(|all| {
            all.into_iter()
                .any(|child| model.is_a(child, "Player") == Ok(true))
        });
        (model.root(), !anyone)
    };
    signal::fire(shared, root, "Close", &[]);
    let reason = if is_empty {
        SERVER_EMPTY
    } else {
        DEVELOPER_SHUTDOWN
    };
    let reason = shared.to_lua(lua, &Value::enum_item("CloseReason", reason));
    let reason = reason.unwrap_or(LuaValue::Nil);
    let bound = state.bound.take().into_iter();
    for function in bound.chain(state.callback.take()) {
        let run = shared.running.of_function(&function);
        match lua.create_thread(function) {
            Ok(thread) => {
                shared.running.own(&thread, run);
                shared.resume(&thread, vec![reason.clone()]);
                state.running.borrow_mut().push(thread);
            }
            Err(error) => shared.report(&error),
        }
    }
}

/// Whether every bound function has ended.
pub(crate) fn is_over(shared: &Shared) -> bool {
    let mut running = shared.closing.running.borrow_mut();
    running.retain(|thread| {
        !matches!(
            thread.status(),
            ThreadStatus::Finished | ThreadStatus::Error
        )
    });
    running.is_empty()
}

/// Adds `BindToClose` and `IsLoaded` to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let s = shared.clone();
    methods.raw_set(
        "BindToClose",
        guard(lua, "BindToClose", move |_, args| {
            args.this()?;
            let function = args.function(1)?;
            if s.players.borrow().follows() {
                return fail("BindToClose can only be called on the server");
            }
            s.closing.bound.borrow_mut().push(function);
            Ok(())
        })?,
    )?;
    for name in ["IsLoaded", "isLoaded"] {
        let s = shared.clone();
        let loaded = guard(lua, name, move |_, args| {
            args.this()?;
            Ok(!s.scripts.is_loading())
        })?;
        methods.raw_set(name, loaded)?;
    }
    Ok(())
}
