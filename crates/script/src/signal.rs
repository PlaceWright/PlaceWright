//! Signals and connections as script values, and when queued events are delivered.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{AnyUserData, Lua, Table, UserData, UserDataFields, UserDataMethods};
use mlua::{Value as LuaValue, Variadic};
use placewright_core::{ConnectionId, EnumKey, InstanceId, Listener, Signal, Value};

use crate::call::{fail, guard, Args};
use crate::runtime::{OutputLevel, Shared};
use crate::values::glue_meta;

/// How many rounds one immediate flush may take before the events still queued are
/// dropped. The same number bounds a deferred resumption point, in the scheduler.
const ROUND_LIMIT: u32 = 80;

/// How deep listeners may nest in immediate mode: a listener that changes the tree
/// runs the listeners of that change before it goes on, on the native stack. Each
/// level costs about 30 kB of it in an unoptimised build, so the limit is kept well
/// under what a 1 MB stack holds.
const NESTING_LIMIT: u32 = 16;

/// One signal of one instance.
pub(crate) struct SignalRef {
    pub(crate) id: InstanceId,
    pub(crate) signal: Signal,
}

impl UserData for SignalRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "signal", "RBXScriptSignal", &["__index"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_function("__eq", |_, (a, b): (AnyUserData, AnyUserData)| {
            Ok(match (a.borrow::<SignalRef>(), b.borrow::<SignalRef>()) {
                (Ok(a), Ok(b)) => a.id == b.id && a.signal == b.signal,
                _ => false,
            })
        });
        methods.add_meta_method("__tostring", |_, this, ()| {
            Ok(match &this.signal {
                Signal::PropertyChanged(name) => format!("Signal {name}Changed"),
                Signal::Named(name) => format!("Signal {name}"),
                other => format!("Signal {other:?}"),
            })
        });
    }
}

/// One connection of a listener.
pub(crate) struct ConnectionRef(ConnectionId);

impl UserData for ConnectionRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "connection", "RBXScriptConnection", &["__index"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method("__tostring", |_, _, ()| Ok("Connection"));
    }
}

/// Whether events are delivered at once: `Workspace.SignalBehavior` is `Immediate`.
/// Every other setting, and a tree without the property, is deferred.
pub(crate) fn is_immediate(shared: &Shared) -> bool {
    let model = shared.model.borrow();
    let behaviour = model
        .service("Workspace")
        .and_then(|workspace| model.get(workspace, "SignalBehavior").ok());
    let Some(Value::Enum(item)) = behaviour else {
        return false;
    };
    model
        .class_db()
        .enum_item(&item.enum_name, EnumKey::Number(item.value))
        .is_some_and(|found| &*found.name == "Immediate")
}

/// Delivers everything queued when it is called. Returns whether a listener ran.
/// What those listeners queue waits for the next round.
pub(crate) fn flush_round(shared: &Shared) -> bool {
    let calls = shared.model.borrow_mut().take_pending();
    let mut ran = false;
    for call in &calls {
        ran |= call.invoke();
    }
    ran
}

/// In immediate mode, delivers queued events until none are left. A host function
/// calls this after it changed the tree, so listeners run before the script goes on.
pub(crate) fn flush_if_immediate(shared: &Shared) {
    if !shared.model.borrow().has_pending() || !is_immediate(shared) {
        return;
    }
    let depth = shared.flush_depth.get();
    let mut rounds = 0;
    shared.flush_depth.set(depth + 1);
    while shared.model.borrow().has_pending() {
        rounds += 1;
        if depth >= NESTING_LIMIT || rounds > ROUND_LIMIT {
            let limit = if depth >= NESTING_LIMIT {
                NESTING_LIMIT
            } else {
                ROUND_LIMIT
            };
            shared.model.borrow_mut().take_pending();
            shared.emit(
                OutputLevel::Error,
                &format!("Maximum event re-entrancy depth ({limit}) exceeded"),
            );
            break;
        }
        flush_round(shared);
    }
    shared.flush_depth.set(depth);
}

fn signal_of(args: &Args) -> mlua::Result<(InstanceId, Signal)> {
    if let LuaValue::UserData(data) = args.get(0) {
        if let Ok(signal) = data.borrow::<SignalRef>() {
            return Ok((signal.id, signal.signal.clone()));
        }
    }
    fail("Expected ':' not '.' calling member function of RBXScriptSignal")
}

fn connect(shared: &Shared, args: &Args, listener: Listener) -> mlua::Result<ConnectionId> {
    let (id, signal) = signal_of(args)?;
    shared
        .model
        .borrow_mut()
        .connect(id, signal, listener)
        .map_err(|error| mlua::Error::RuntimeError(error.to_string()))
}

/// Adds the signal functions to the table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    raw.raw_set(
        "connect",
        guard(lua, "Connect", move |lua, args| {
            let function = args.function(1)?;
            let weak = Rc::downgrade(&s);
            let listener: Listener = Rc::new(move |values: &[Value]| {
                let Some(shared) = weak.upgrade() else { return };
                if let Some(lua) = shared.lua.try_upgrade() {
                    shared.call_in_thread(&lua, &function, values);
                }
            });
            lua.create_userdata(ConnectionRef(connect(&s, &args, listener)?))
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "once",
        guard(lua, "Once", move |lua, args| {
            let function = args.function(1)?;
            let weak = Rc::downgrade(&s);
            let own = Rc::new(Cell::new(None));
            let slot = own.clone();
            let listener: Listener = Rc::new(move |values: &[Value]| {
                let (Some(shared), Some(connection)) = (weak.upgrade(), slot.take()) else {
                    return;
                };
                shared.model.borrow_mut().disconnect(connection);
                if let Some(lua) = shared.lua.try_upgrade() {
                    shared.call_in_thread(&lua, &function, values);
                }
            });
            let connection = connect(&s, &args, listener)?;
            own.set(Some(connection));
            lua.create_userdata(ConnectionRef(connection))
        })?,
    )?;

    // Wait: the glue yields the calling thread; the first event resumes it.
    let s = shared.clone();
    raw.raw_set(
        "signal_wait",
        guard(lua, "Wait", move |lua, args| {
            let thread = lua.current_thread();
            let weak = Rc::downgrade(&s);
            let own = Rc::new(Cell::new(None));
            let slot = own.clone();
            let listener: Listener = Rc::new(move |values: &[Value]| {
                let (Some(shared), Some(connection)) = (weak.upgrade(), slot.take()) else {
                    return;
                };
                shared.model.borrow_mut().disconnect(connection);
                let Some(lua) = shared.lua.try_upgrade() else {
                    return;
                };
                let args: mlua::Result<Vec<LuaValue>> = values
                    .iter()
                    .map(|value| shared.to_lua(&lua, value))
                    .collect();
                match args {
                    Ok(args) => {
                        shared.resume(&thread, args);
                    }
                    Err(error) => shared.report(&error),
                }
            });
            own.set(Some(connect(&s, &args, listener)?));
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "disconnect",
        guard(lua, "Disconnect", move |_, args| {
            let connection = connection_of(args.get(0));
            let Some(connection) = connection else {
                return fail("Expected ':' not '.' calling member function Disconnect");
            };
            s.model.borrow_mut().disconnect(connection);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "connected",
        lua.create_function(move |_, values: Variadic<LuaValue>| {
            let connection = values.first().and_then(connection_of);
            Ok(connection.is_some_and(|c| s.model.borrow().is_connected(c)))
        })?,
    )
}

fn connection_of(value: &LuaValue) -> Option<ConnectionId> {
    match value {
        LuaValue::UserData(data) => data.borrow::<ConnectionRef>().ok().map(|c| c.0),
        _ => None,
    }
}
