//! The functions scripts set as `OnServerInvoke`, `OnClientInvoke` and `OnInvoke`: setting
//! one, and running it for what was invoked, before it was set or after.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Value as LuaValue};
use placewright_core::remote::{RemoteMessage, RemoteTarget};
use placewright_core::{DataModel, InstanceId};

use super::{
    carry, decides, has_a_player, post, report_dropped, user_of, Arguments, Invocation, Running,
    BINDABLE_FUNCTION, ON_CLIENT_INVOKE, ON_INVOKE, ON_SERVER_INVOKE, REMOTE_FUNCTION,
};
use crate::runtime::call::{error_message, fail};
use crate::runtime::services::settle;
use crate::runtime::task::Task;
use crate::runtime::{Outcome, OutputLevel, Shared};

/// The callbacks a script may set. Roblox calls that of an `AdGui` no more, and nothing
/// here does.
const CALLBACKS: [(&str, &str); 5 + crate::chat::CALLBACKS.len()] = [
    (REMOTE_FUNCTION, ON_SERVER_INVOKE),
    (REMOTE_FUNCTION, ON_CLIENT_INVOKE),
    (BINDABLE_FUNCTION, ON_INVOKE),
    ("AdGui", "OnAdEvent"),
    crate::market::CALLBACK,
    crate::chat::CALLBACKS[0],
    crate::chat::CALLBACKS[1],
    crate::chat::CALLBACKS[2],
    crate::chat::CALLBACKS[3],
    crate::chat::CALLBACKS[4],
];

pub(crate) fn callback(shared: &Shared, id: InstanceId, name: &'static str) -> Option<Function> {
    shared.remote.callbacks.borrow().get(&(id, name)).cloned()
}

/// The callback `key` names on that instance, if it is one.
fn callback_name(model: &DataModel, id: InstanceId, key: &str) -> Option<&'static str> {
    CALLBACKS
        .iter()
        .find(|(class, name)| *name == key && model.is_a(id, class) == Ok(true))
        .map(|(_, name)| *name)
}

/// Why a callback cannot be read, if `key` names one: a script may only set it.
pub(crate) fn unreadable(model: &DataModel, id: InstanceId, key: &str) -> Option<String> {
    let closes = key == "OnClose" && id == model.root();
    let name = callback_name(model, id, key).or(closes.then_some("OnClose"))?;
    let class = model.class_name(id).unwrap_or_default();
    Some(set_only(name, &class))
}

/// Why a callback of a class cannot be read.
pub(crate) fn set_only(name: &str, class: &str) -> String {
    format!(
        "{name} is a callback member of {class}; you can only set the callback value, get is not available"
    )
}

/// Sets the callback `key` names, if it is one: `None` if the instance has no such
/// callback. Whatever waited for one is handed to it at the next resumption point.
pub(crate) fn set_callback(
    shared: &Rc<Shared>,
    id: InstanceId,
    key: &str,
    value: &LuaValue,
) -> Option<mlua::Result<()>> {
    let name = callback_name(&shared.model.borrow(), id, key)?;
    let here = match name {
        ON_SERVER_INVOKE => decides(shared),
        ON_CLIENT_INVOKE => has_a_player(shared),
        _ => true,
    };
    if !here {
        let side = if name == ON_SERVER_INVOKE {
            "server"
        } else {
            "client"
        };
        return Some(fail(format!("{name} can only be used on the {side}")));
    }
    let function = match value {
        LuaValue::Function(function) => function.clone(),
        LuaValue::Nil if is_of_chat(name) => {
            crate::chat::set_callback(shared, id, name, None);
            return Some(Ok(()));
        }
        LuaValue::Nil => {
            shared.remote.callbacks.borrow_mut().remove(&(id, name));
            return Some(Ok(()));
        }
        _ => {
            return Some(fail(format!(
                "Unable to assign callback {name}. function expected, got {}",
                crate::values::script_type_name(value)
            )))
        }
    };
    if is_of_chat(name) {
        crate::chat::set_callback(shared, id, name, Some(function));
        return Some(Ok(()));
    }
    {
        let model = shared.model.borrow();
        let mut callbacks = shared.remote.callbacks.borrow_mut();
        callbacks.retain(|(id, _), _| model.contains(*id));
        callbacks.insert((id, name), function);
    }
    let task = Task::Host(Box::new(move |shared: &Rc<Shared>| {
        answer(shared, id, name)
    }));
    shared.schedule(task, |scheduler, task| scheduler.defer(task));
    Some(Ok(()))
}

/// Whether the chat keeps the callback, and not this.
fn is_of_chat(name: &str) -> bool {
    crate::chat::CALLBACKS.iter().any(|(_, own)| *own == name)
}

/// Hands a callback what was invoked before it was set.
fn answer(shared: &Rc<Shared>, id: InstanceId, name: &'static str) {
    if name == crate::market::PROCESS_RECEIPT {
        return crate::market::callback_set(shared);
    }
    if name == ON_INVOKE {
        let threads = shared.remote.unanswered.borrow_mut().remove(&id);
        for thread in threads.unwrap_or_default() {
            if let Some(callback) = callback(shared, id, name) {
                let of = |run| shared.running.actor_of(run);
                let across =
                    of(shared.running.of_function(&callback)) != of(shared.run_of_thread(&thread));
                let given = vec![LuaValue::Function(callback), LuaValue::Boolean(across)];
                shared.resume(&thread, given);
            }
        }
        return;
    }
    let waiting = shared.remote.invoked.borrow_mut().remove(&id);
    for invocation in waiting.unwrap_or_default() {
        run_callback(shared, id, name, invocation);
    }
}

/// Runs the callback for one invocation from the other side, or keeps the invocation
/// until there is a callback.
pub(super) fn run_callback(
    shared: &Rc<Shared>,
    id: InstanceId,
    name: &'static str,
    mut invocation: Invocation,
) {
    let Invocation { call, from, .. } = invocation;
    let target = from.map_or(RemoteTarget::Server, RemoteTarget::Player);
    let user = user_of(shared, from);
    let shares = &shared.remote.shares;
    let Some(callback) = callback(shared, id, name) else {
        if let Some(share) = shares.wait(id, user, &invocation.arguments) {
            invocation.kept = Some((invocation.arguments.keep(shared), share));
            let mut invoked = shared.remote.invoked.borrow_mut();
            invoked.entry(id).or_default().push_back(invocation);
        } else {
            report_dropped(shared, id, name, "queue exhausted");
            let result = Err(format!("nothing is set as {name}"));
            post(shared, target, RemoteMessage::Return { call, result });
        }
        return;
    };
    // What a server invokes at its client is its own to limit.
    let running = Running::default();
    if let Some(user) = user {
        let share = shares.run(user, &invocation.arguments);
        if share.is_none() {
            report_busy(shared, user);
            let result = Err("too many calls of InvokeServer wait for an answer".to_owned());
            return post(shared, target, RemoteMessage::Return { call, result });
        }
        running.set(share);
    }
    // Called once: with what the callback gave, or with why it gave nothing.
    let done = Rc::new(Cell::new(false));
    let ended = Rc::clone(&running);
    let weak = Rc::downgrade(shared);
    let finished = Rc::clone(&done);
    let finish = move |lua: &Lua, values: MultiValue| {
        ended.take();
        let Some(shared) = weak.upgrade().filter(|_| !finished.replace(true)) else {
            return Ok(());
        };
        let values = outcome(name, values);
        let result = values.and_then(|values| {
            carry::remote(&shared, lua, &values).map_err(|error| error_message(&error))
        });
        if let Err(message) = &result {
            // The side whose script it is hears of it too, and not the invoker alone.
            shared.emit(OutputLevel::Error, message);
        }
        post(&shared, target, RemoteMessage::Return { call, result });
        Ok(())
    };
    let failed = run_function(shared, name, callback, finish, |lua| {
        invocation.arguments.to_lua(shared, lua, None)
    });
    if failed.is_some() {
        running.take();
    }
    if let Some(message) = failed.filter(|_| !done.replace(true)) {
        let result = Err(message);
        post(shared, target, RemoteMessage::Return { call, result });
    }
}

/// Reports, once for each time a user is in the game, that calls of its client are refused.
fn report_busy(shared: &Shared, user: i64) {
    if shared.remote.told_busy.borrow_mut().insert(user) {
        let text = format!(
            "calls of InvokeServer from the client of user {user} are refused: too many have \
             no answer yet; does a function set as OnServerInvoke never return?"
        );
        shared.emit(OutputLevel::Warn, &text);
    }
}

/// Invokes a callback of another actor's script: in a thread of its own, which is of that
/// actor. The thread that runs now is resumed with what it gives, as the glue takes it.
pub(super) fn invoke_across(
    shared: &Rc<Shared>,
    lua: &Lua,
    callback: Function,
    values: &[LuaValue],
) -> mlua::Result<()> {
    let of = |run| shared.running.actor_of(run);
    let here = shared.running.current_actor();
    let there = of(shared.running.of_function(&callback));
    let arguments = Arguments::local_from(shared, lua, values, here)?;
    let waiting = shared.waiting_thread(lua);
    let done = Rc::new(Cell::new(false));
    let (weak, finished, thread) = (Rc::downgrade(shared), done.clone(), waiting.clone());
    let finish = move |lua: &Lua, values: MultiValue| {
        let Some(shared) = weak.upgrade().filter(|_| !finished.replace(true)) else {
            return Ok(());
        };
        let result = outcome(ON_INVOKE, values).or_else(fail).and_then(|values| {
            Arguments::local_from(&shared, lua, &values, there)?.to_lua(&shared, lua, here)
        });
        settle(&shared, lua, thread.clone(), result);
        Ok(())
    };
    let failed = run_function(shared, ON_INVOKE, callback, finish, |lua| {
        arguments.to_lua(shared, lua, there)
    });
    if let Some(message) = failed.filter(|_| !done.replace(true)) {
        settle(shared, lua, waiting, fail(message));
    }
    Ok(())
}

/// Runs a script's function in a thread of its own, and calls `finish` once it has
/// returned or failed, however long it waits first; see [`outcome`]. Returns why it will
/// never be called, if the function was stopped or could not start.
pub(crate) fn run_function(
    shared: &Shared,
    name: &str,
    function: Function,
    finish: impl Fn(&Lua, MultiValue) -> mlua::Result<()> + 'static,
    args: impl FnOnce(&Lua) -> mlua::Result<Vec<LuaValue>>,
) -> Option<String> {
    let started = (|| {
        let lua = shared
            .lua
            .try_upgrade()
            .ok_or_else(|| mlua::Error::runtime("the runtime has stopped"))?;
        let runner = shared
            .remote
            .runner
            .get()
            .ok_or_else(|| mlua::Error::runtime("remotes are not set up"))?;
        // What it does in an actor depends on whose it is.
        let run = shared.running.of_function(&function);
        let run = run.filter(|run| shared.running.actor_of(Some(*run)).is_some());
        let mut all = vec![
            LuaValue::Function(function),
            LuaValue::Function(lua.create_function(finish)?),
        ];
        all.extend(args(&lua)?);
        let thread = lua.create_thread(runner.clone())?;
        shared.running.own(&thread, run);
        Ok::<Outcome, mlua::Error>(shared.resume(&thread, all))
    })();
    // A function stopped for running too long takes the runner with it.
    match started {
        Ok(Outcome::Failed) => Some(format!("{name} was stopped")),
        Ok(_) => None,
        Err(error) => Some(error_message(&error)),
    }
}

/// What a function run by [`run_function`] returned, or its error in words.
pub(crate) fn outcome(name: &str, values: MultiValue) -> Result<Vec<LuaValue>, String> {
    let mut values = values.into_vec();
    if matches!(values.first(), Some(LuaValue::Boolean(true))) {
        values.remove(0);
        return Ok(values);
    }
    Err(match values.get(1) {
        Some(LuaValue::String(text)) => text.to_string_lossy(),
        Some(LuaValue::Error(error)) => error_message(error),
        other => format!(
            "{name} raised a {}",
            other.map_or("nil", |other| other.type_name())
        ),
    })
}
