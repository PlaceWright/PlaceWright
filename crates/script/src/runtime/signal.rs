//! Signals and connections as script values, and when queued events are delivered.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{AnyUserData, Function, Lua, Table, UserData, UserDataFields, UserDataMethods};
use mlua::{Value as LuaValue, Variadic};
use placewright_core::{ConnectionId, InstanceId, Listener, Signal, Value};

use crate::runtime::call::{fail, guard, not_its_method, or_fail, Args};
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
            Ok(format!("Signal {}", signal_name(&this.signal)))
        });
    }
}

/// The name of a signal as scripts see it.
fn signal_name(signal: &Signal) -> String {
    match signal {
        Signal::PropertyChanged(name) => format!("{name}Changed"),
        Signal::Named(name) => match name.strip_prefix(crate::interface::styles::STYLED) {
            Some(property) => format!("{property}Changed"),
            None => name.to_string(),
        },
        other => format!("{other:?}"),
    }
}

/// One connection: of a listener to a signal, or of a callback to a messaging
/// topic, which `SubscribeAsync` returns.
pub(crate) enum ConnectionRef {
    Signal(ConnectionId),
    Subscription(u64),
    /// One that `BindToCollisionSummaries` gave.
    Contacts(u64),
    /// One that `BindToSimulation` and its like gave.
    Bound(u64),
    /// One that `UIDragDetector:AddConstraintFunction` gave.
    Drag(u64),
    /// One that `DragDetector:AddConstraintFunction` gave.
    Constraint(InstanceId, u64),
}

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
    model
        .service("Workspace")
        .and_then(|workspace| model.read(workspace).item_name("SignalBehavior"))
        .is_some_and(|name| &*name == "Immediate")
}

/// Delivers everything queued when it is called. Returns whether a listener ran.
/// What those listeners queue waits for the next round.
pub(crate) fn flush_round(shared: &Shared) -> bool {
    shared.send_log();
    crate::instance::collections::update(shared);
    crate::interface::styles::tell_rules(shared);
    let calls = shared.model.borrow_mut().take_pending();
    let mut ran = false;
    for call in &calls {
        ran |= call.invoke();
    }
    ran
}

/// Drops everything queued, because listeners kept firing more events up to the
/// re-entrancy limit. Each dropped call of a script function is reported; a thread
/// that waits for an event is still resumed. Returns whether anything was queued.
pub(crate) fn refuse_pending(shared: &Shared) -> bool {
    let calls = shared.model.borrow_mut().take_pending();
    let before = shared.refusing.replace(true);
    let mut any = false;
    for call in &calls {
        any |= call.invoke();
    }
    shared.refusing.set(before);
    any
}

/// Reports one call dropped at the re-entrancy limit. `event` is `Class.Signal`.
fn report_refused(shared: &Shared, event: &str, function: &Function) {
    let info = function.info();
    let function = match info.name.filter(|name| !name.is_empty()) {
        Some(name) => name,
        None => format!(
            "anonymous function on line {}",
            info.line_defined.unwrap_or(0)
        ),
    };
    let script = info.short_src.unwrap_or_default();
    shared.emit(
        OutputLevel::Error,
        &format!(
            "Maximum event re-entrancy depth exceeded for {event} when calling {function} in {script}"
        ),
    );
}

/// `Class.Signal` for the signal a script is connecting to.
fn event_name(shared: &Shared, args: &Args) -> mlua::Result<String> {
    let (id, signal) = signal_of(args)?;
    let class = or_fail(shared.model.borrow().class_name(id))?;
    Ok(format!("{class}.{}", signal_name(&signal)))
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
            refuse_pending(shared);
            break;
        }
        flush_round(shared);
    }
    shared.flush_depth.set(depth);
}

/// Fires a signal of an instance, and in immediate mode delivers it at once.
pub(crate) fn fire(shared: &Shared, id: InstanceId, name: &str, args: &[Value]) {
    let fired = shared
        .model
        .borrow_mut()
        .fire(id, &Signal::named(name), args);
    if fired.is_ok() {
        flush_if_immediate(shared);
    }
}

fn signal_of(args: &Args) -> mlua::Result<(InstanceId, Signal)> {
    if let LuaValue::UserData(data) = args.get(0) {
        if let Ok(signal) = data.borrow::<SignalRef>() {
            return Ok((signal.id, signal.signal.clone()));
        }
    }
    fail("Expected ':' not '.' calling member function of RBXScriptSignal")
}

fn connect(shared: &Rc<Shared>, args: &Args, listener: Listener) -> mlua::Result<ConnectionId> {
    let (id, signal) = signal_of(args)?;
    crate::remote::check_side(shared, &signal)?;
    if let Signal::Named(name) = &signal {
        crate::world::parts::listen(shared, id, name)?;
    }
    let connected = shared
        .model
        .borrow_mut()
        .connect(id, signal.clone(), listener);
    crate::remote::connected(shared, id, &signal);
    or_fail(connected)
}

/// Adds the signal functions to the table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    raw.raw_set(
        "connect",
        guard(lua, "Connect", move |lua, args| {
            let function = args.function(1)?;
            let event = event_name(&s, &args)?;
            let run = s.running.of_function(&function);
            let weak = Rc::downgrade(&s);
            let listener: Listener = Rc::new(move |values: &[Value]| {
                let Some(shared) = weak.upgrade() else { return };
                if shared.refusing.get() {
                    return report_refused(&shared, &event, &function);
                }
                if let Some(lua) = shared.lua.try_upgrade() {
                    shared.telling_of(&event, || {
                        shared.call_of_run(&lua, run, &function, values);
                    });
                }
            });
            let connection = connect(&s, &args, listener)?;
            s.own_connection(run, connection);
            lua.create_userdata(ConnectionRef::Signal(connection))
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "once",
        guard(lua, "Once", move |lua, args| {
            let function = args.function(1)?;
            let event = event_name(&s, &args)?;
            let run = s.running.of_function(&function);
            let weak = Rc::downgrade(&s);
            let own = Rc::new(Cell::new(None));
            let slot = own.clone();
            let listener: Listener = Rc::new(move |values: &[Value]| {
                let (Some(shared), Some(connection)) = (weak.upgrade(), slot.take()) else {
                    return;
                };
                shared.model.borrow_mut().disconnect(connection);
                if shared.refusing.get() {
                    return report_refused(&shared, &event, &function);
                }
                if let Some(lua) = shared.lua.try_upgrade() {
                    shared.telling_of(&event, || {
                        shared.call_of_run(&lua, run, &function, values);
                    });
                }
            });
            let connection = connect(&s, &args, listener)?;
            own.set(Some(connection));
            s.own_connection(run, connection);
            lua.create_userdata(ConnectionRef::Signal(connection))
        })?,
    )?;

    // Wait: the glue yields the calling thread; the first event resumes it.
    let s = shared.clone();
    raw.raw_set(
        "signal_wait",
        guard(lua, "Wait", move |lua, args| {
            let thread = s.waiting_thread(lua);
            let run = s.run_of_thread(&thread);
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
                match crate::remote::carry::expand(&shared, &lua, values) {
                    Ok(args) => {
                        shared.resume(&thread, args);
                    }
                    Err(error) => shared.report(&error),
                }
            });
            let connection = connect(&s, &args, listener)?;
            own.set(Some(connection));
            s.own_connection(run, connection);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "disconnect",
        guard(lua, "Disconnect", move |_, args| {
            match connection_of(args.get(0)) {
                Some(Connection::Signal(connection)) => s.model.borrow_mut().disconnect(connection),
                Some(Connection::Subscription(id)) => crate::stores::unsubscribe(&s, id),
                Some(Connection::Contacts(id)) => crate::world::contacts::unbind(&s, id),
                Some(Connection::Bound(id)) => crate::runtime::simulating::unbind(&s, id),
                Some(Connection::Drag(id)) => crate::interface::drags::unbind(&s, id),
                Some(Connection::Constraint(detector, id)) => {
                    crate::interface::reaching::unbind(&s, detector, id);
                }
                None => return not_its_method("Disconnect"),
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "connected",
        lua.create_function(move |_, values: Variadic<LuaValue>| {
            let connection = values.first().and_then(connection_of);
            Ok(match connection {
                Some(Connection::Signal(c)) => s.model.borrow().is_connected(c),
                Some(Connection::Subscription(id)) => crate::stores::subscribed(&s, id),
                Some(Connection::Contacts(id)) => crate::world::contacts::is_bound(&s, id),
                Some(Connection::Bound(id)) => crate::runtime::simulating::is_bound(&s, id),
                Some(Connection::Drag(id)) => crate::interface::drags::is_bound(&s, id),
                Some(Connection::Constraint(detector, id)) => {
                    crate::interface::reaching::is_bound(&s, detector, id)
                }
                None => false,
            })
        })?,
    )
}

/// What a connection value connects.
enum Connection {
    Signal(ConnectionId),
    Subscription(u64),
    Contacts(u64),
    Bound(u64),
    Drag(u64),
    Constraint(InstanceId, u64),
}

fn connection_of(value: &LuaValue) -> Option<Connection> {
    let LuaValue::UserData(data) = value else {
        return None;
    };
    let connection = data.borrow::<ConnectionRef>().ok()?;
    Some(match &*connection {
        ConnectionRef::Signal(id) => Connection::Signal(*id),
        ConnectionRef::Subscription(id) => Connection::Subscription(*id),
        ConnectionRef::Contacts(id) => Connection::Contacts(*id),
        ConnectionRef::Bound(id) => Connection::Bound(*id),
        ConnectionRef::Drag(id) => Connection::Drag(*id),
        ConnectionRef::Constraint(detector, id) => Connection::Constraint(*detector, *id),
    })
}
