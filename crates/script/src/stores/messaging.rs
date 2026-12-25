//! `MessagingService`: messages between the servers of a game. The limits are Roblox's,
//! each as one server's part of them. The design is in
//! `.claude/docs/design/messaging-and-memory-store.md`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Function, Lua, Thread, Value as LuaValue};
use placewright_core::InstanceId;
use placewright_roles::{
    Message, MessagingError, MessagingEvent, MessagingRequest, RequestId, Topic,
};

use super::budget::Bucket;
use super::{call_later, reachable, Then};
use crate::runtime::call::{cannot_cast, fail, missing, Args};
use crate::runtime::running::RunId;
use crate::runtime::services::{settle, Does, ServiceMethod};
use crate::runtime::signal::ConnectionRef;
use crate::runtime::Shared;
use crate::values::json;

pub(super) const SERVICE: &str = "MessagingService";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "PublishAsync", Does::Waits(publish)),
    (SERVICE, "SubscribeAsync", Does::Waits(subscribe)),
];

/// Messages a minute this server may send: for itself, and for each player in it.
const SENT: (f64, f64) = (600.0, 240.0);

/// Messages a minute this server hears on one topic and on all of them. More are lost.
const HEARD_ON_TOPIC: f64 = 40.0 + 80.0;
const HEARD: f64 = 400.0 + 200.0;

/// The subscriptions this server may hold: for itself, and for each player in it.
const SUBSCRIPTIONS: (usize, usize) = (20, 8);

/// Times a minute this server may subscribe.
const SUBSCRIBED: f64 = 240.0;

/// One function subscribed to a topic.
#[derive(Clone)]
struct Subscription {
    connection: u64,
    topic: String,
    callback: Function,
    run: Option<RunId>,
}

/// The state of messaging in one runtime.
#[derive(Default)]
pub(crate) struct MessagingState {
    waiting: RefCell<HashMap<RequestId, Then<Result<(), MessagingError>>>>,
    subscriptions: RefCell<Vec<Subscription>>,
    /// How many subscriptions to each topic were asked for and are not yet there.
    asked: RefCell<HashMap<String, usize>>,
    sent: Cell<Option<Bucket>>,
    subscribed: Cell<Option<Bucket>>,
    heard: Cell<Option<Bucket>>,
    heard_on: RefCell<HashMap<String, Bucket>>,
}

fn now(shared: &Shared) -> f64 {
    shared.scheduler.borrow().time()
}

/// Takes one from an allowance that starts full.
fn take(shared: &Shared, bucket: &Cell<Option<Bucket>>, per_minute: f64) -> bool {
    let now = now(shared);
    let mut held = bucket.get().unwrap_or(Bucket::new(per_minute, now));
    held.fill(per_minute, now);
    let taken = held.take(1.0);
    bucket.set(Some(held));
    taken
}

fn ask(
    shared: &Shared,
    request: MessagingRequest,
    then: Then<Result<(), MessagingError>>,
) -> mlua::Result<()> {
    match shared.stores.ask_messaging(request) {
        Ok(id) => {
            shared
                .stores
                .messaging
                .waiting
                .borrow_mut()
                .insert(id, then);
            Ok(())
        }
        Err(why) => fail(why),
    }
}

fn failure(error: MessagingError) -> mlua::Error {
    mlua::Error::RuntimeError(error.to_string())
}

fn publish(
    _: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    reachable(shared, SERVICE)?;
    let topic = args.cast_string(1)?;
    let data = match json::encode_strict(args.get(2)) {
        Ok(text) => text.into_bytes(),
        Err(json::Refused::Type(kind)) => return fail(format!("Can't send {kind} in a message.")),
        Err(json::Refused::Why(why)) => return fail(format!("the message can't be sent: {why}")),
    };
    let most = SENT.0 + SENT.1 * shared.player_count() as f64;
    if !take(shared, &shared.stores.messaging.sent, most) {
        return fail(format!(
            "PublishAsync request dropped. This server may send {most} messages a minute."
        ));
    }
    let request = MessagingRequest::Publish {
        topic: Topic::new(shared.stores.game(), topic),
        data,
        sent_ms: shared.stores.unix_ms(),
    };
    let then: Then<_> = Box::new(move |shared, lua, outcome: Result<(), MessagingError>| {
        let outcome = outcome.map(|()| Vec::new()).map_err(failure);
        settle(shared, lua, thread, outcome);
    });
    ask(shared, request, then)
}

fn subscribe(
    _: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    reachable(shared, SERVICE)?;
    let topic = args.cast_string(1)?;
    let callback = match args.get(2) {
        LuaValue::Function(callback) => callback.clone(),
        LuaValue::Nil => return missing(2),
        LuaValue::Number(_) | LuaValue::Integer(_) => {
            return fail("Unable to cast double to Function")
        }
        other => return cannot_cast(other, "Function"),
    };
    let state = &shared.stores.messaging;
    let most = SUBSCRIPTIONS.0 + SUBSCRIPTIONS.1 * shared.player_count();
    let held = state.subscriptions.borrow().len() + state.asked.borrow().values().sum::<usize>();
    if held >= most {
        return fail(format!(
            "SubscribeAsync request dropped. This server may hold {most} subscriptions."
        ));
    }
    if !take(shared, &state.subscribed, SUBSCRIBED) {
        return fail(format!(
            "SubscribeAsync request dropped. This server may subscribe {SUBSCRIBED} times a \
             minute."
        ));
    }
    let run = shared.running.of_function(&callback);
    let request = MessagingRequest::Subscribe(Topic::new(shared.stores.game(), topic.clone()));
    let name = topic.clone();
    let then: Then<_> = Box::new(move |shared, lua, outcome: Result<(), MessagingError>| {
        let state = &shared.stores.messaging;
        if let Some(count) = state.asked.borrow_mut().get_mut(&topic) {
            *count = count.saturating_sub(1);
        }
        let connection = outcome.map_err(failure).and_then(|()| {
            let connection = shared.stores.new_connection();
            state.subscriptions.borrow_mut().push(Subscription {
                connection,
                topic,
                callback,
                run,
            });
            let data = lua.create_userdata(ConnectionRef::Subscription(connection))?;
            Ok(vec![LuaValue::UserData(data)])
        });
        settle(shared, lua, thread, connection);
    });
    ask(shared, request, then)?;
    *state.asked.borrow_mut().entry(name).or_default() += 1;
    Ok(())
}

/// Ends the subscriptions `ended` names. Once a topic has none left and none is on its
/// way, the server stops listening to it.
fn end(shared: &Shared, ended: impl Fn(&Subscription) -> bool) {
    let state = &shared.stores.messaging;
    let mut topics: Vec<String> = Vec::new();
    {
        let mut subscriptions = state.subscriptions.borrow_mut();
        subscriptions.retain(|subscription| {
            let ends = ended(subscription);
            if ends {
                topics.push(subscription.topic.clone());
            }
            !ends
        });
        let mut asked = state.asked.borrow_mut();
        asked.retain(|_, count| *count > 0);
        topics.sort();
        topics.dedup();
        topics.retain(|topic| {
            !asked.contains_key(topic) && !subscriptions.iter().any(|s| s.topic == *topic)
        });
    }
    for topic in topics {
        let request = MessagingRequest::Unsubscribe(Topic::new(shared.stores.game(), topic));
        // Nothing waits for it; a server that still listens drops what it hears.
        let _ = ask(shared, request, Box::new(|_, _, _| {}));
    }
}

pub(super) fn unsubscribe(shared: &Shared, connection: u64) {
    end(shared, |subscription| subscription.connection == connection);
}

pub(super) fn subscribed(shared: &Shared, connection: u64) -> bool {
    let subscriptions = shared.stores.messaging.subscriptions.borrow();
    subscriptions
        .iter()
        .any(|subscription| subscription.connection == connection)
}

/// Calls each function subscribed to the message's topic with `{Data, Sent}`, in a
/// thread of its own at the next resumption point.
fn deliver(shared: &Shared, lua: &Lua, message: &Message) {
    let state = &shared.stores.messaging;
    let subscriptions: Vec<Subscription> = {
        let all = state.subscriptions.borrow();
        let on_topic = all.iter().filter(|s| s.topic == message.topic.name);
        on_topic.cloned().collect()
    };
    if subscriptions.is_empty() {
        return;
    }
    let now = now(shared);
    let heard = {
        let mut topics = state.heard_on.borrow_mut();
        let topic = topics
            .entry(message.topic.name.clone())
            .or_insert(Bucket::new(HEARD_ON_TOPIC, now));
        topic.fill(HEARD_ON_TOPIC, now);
        topic.take(1.0)
    };
    if !heard || !take(shared, &state.heard, HEARD) {
        return;
    }
    for subscription in subscriptions {
        let given = (|| {
            // Data another program sent that is not JSON arrives as its text.
            let data = match json::decode(lua, &message.data)? {
                Some(value) => value,
                None => LuaValue::String(lua.create_string(&message.data)?),
            };
            let table = lua.create_table()?;
            table.raw_set("Data", data)?;
            table.raw_set("Sent", message.sent_ms as f64 / 1000.0)?;
            Ok::<_, mlua::Error>(LuaValue::Table(table))
        })();
        match given {
            Ok(given) => {
                let callback = &subscription.callback;
                call_later(shared, lua, subscription.run, callback, vec![given]);
            }
            Err(error) => shared.report(&error),
        }
    }
}

/// Hands on what has happened: requests that are done, and messages.
pub(super) fn step(shared: &Rc<Shared>, lua: &Lua, events: Vec<MessagingEvent>) {
    let state = &shared.stores.messaging;
    let stopped =
        |subscription: &Subscription| subscription.run.is_some_and(|run| shared.is_stopped(run));
    if state.subscriptions.borrow().iter().any(stopped) {
        end(shared, stopped);
    }
    for event in events {
        match event {
            MessagingEvent::Done(id, outcome) => {
                let then = state.waiting.borrow_mut().remove(&id);
                if let Some(then) = then {
                    then(shared, lua, outcome);
                }
            }
            MessagingEvent::Message(message) => deliver(shared, lua, &message),
        }
    }
}
