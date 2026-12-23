//! The store services: `DataStoreService`, `MemoryStoreService` and
//! `MessagingService`, over the roles the host hands in at startup.
//!
//! Every `...Async` call checks its arguments at once, makes one request of the role
//! and yields the calling thread. Each step the runtime polls the roles; a reply
//! resumes its thread at that step's resumption point, with the result or with an
//! error the glue raises in the thread. An update reads, has the script's function
//! make the new value, and writes it only if the key is still at the version read;
//! a write that loses runs the function again on what is there now.
//!
//! A runtime given no stores, as a client's is, has the services but refuses their
//! calls. The design is in `.claude/docs/design/store-services.md`.

pub(crate) mod json;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, MultiValue, Table, Thread, Value as LuaValue, Variadic};
use placewright_core::InstanceId;
use placewright_roles::{
    DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry, GameId, MemoryKey,
    MemoryRequest, MemoryStore, Messaging, MessagingError, MessagingEvent, MessagingRequest,
    RequestId, Topic, Version,
};

use crate::runtime::call::{error_message, fail, guard, Args};
use crate::runtime::signal::ConnectionRef;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::Shared;

/// The most characters a data store's name, its scope or a key may have.
const MAX_NAME_LEN: usize = 50;

/// The most bytes a data store value may take, encoded.
const MAX_DATA_VALUE: usize = 4_194_304;

/// The most bytes a memory store value may take, encoded: 32 KB.
const MAX_MEMORY_VALUE: usize = 32 * 1024;

/// The longest expiration a memory store takes, in seconds: 45 days.
const MAX_EXPIRATION: f64 = 3_888_000.0;

/// The scope a data store has when none is given.
const DEFAULT_SCOPE: &str = "global";

const DATA_STORE_SERVICE: &str = "DataStoreService";
const MEMORY_STORE_SERVICE: &str = "MemoryStoreService";
const MESSAGING_SERVICE: &str = "MessagingService";
const GLOBAL_DATA_STORE: &str = "GlobalDataStore";
const HASH_MAP: &str = "MemoryStoreHashMap";

/// The store services' methods, and the classes that have each.
const METHODS: &[(&str, &[&str])] = &[
    ("GetDataStore", &[DATA_STORE_SERVICE]),
    ("GetHashMap", &[MEMORY_STORE_SERVICE]),
    ("PublishAsync", &[MESSAGING_SERVICE]),
    ("SubscribeAsync", &[MESSAGING_SERVICE]),
    ("GetAsync", &[GLOBAL_DATA_STORE, HASH_MAP]),
    ("SetAsync", &[GLOBAL_DATA_STORE, HASH_MAP]),
    ("UpdateAsync", &[GLOBAL_DATA_STORE, HASH_MAP]),
    ("RemoveAsync", &[GLOBAL_DATA_STORE, HASH_MAP]),
    ("IncrementAsync", &[GLOBAL_DATA_STORE]),
];

/// The classes that have a store method, or `None` if `method` is not one.
pub(crate) fn method_classes(method: &str) -> Option<&'static [&'static str]> {
    METHODS
        .iter()
        .find(|(name, _)| *name == method)
        .map(|(_, classes)| *classes)
}

/// The roles behind the store services, handed to a game server's runtime at
/// startup. Each is this server's own handle; the game id is part of every key and
/// topic, so one game never reaches another's.
pub struct Stores {
    pub game: GameId,
    pub data: Box<dyn DataStore>,
    pub messaging: Box<dyn Messaging>,
    pub memory: Box<dyn MemoryStore>,
    /// The machine's clock in milliseconds since the Unix epoch, for when a message
    /// was sent.
    pub unix_ms: Box<dyn Fn() -> u64>,
}

/// Where an update writes.
#[derive(Clone)]
enum Target {
    Data(DataKey),
    Memory(MemoryKey, Duration),
}

/// How an update makes the new value from the old.
enum Change {
    /// A script's transform function: its first result, or nil to cancel.
    Transform(Function),
    /// Adds a whole number to a whole number, or to nothing.
    Increment(i64),
    /// Puts this value in whatever was there, saying whether there was one.
    Replace(Vec<u8>),
}

/// An update under way.
struct Updating {
    target: Target,
    change: Change,
    /// The value of the checked write waited on; `None` while the read is.
    writing: Option<Vec<u8>>,
    /// Whether the key held a value when it was last read.
    existed: bool,
}

/// What a data store or memory store request's reply is for.
enum Call {
    Get,
    Set,
    Remove {
        /// `RemoveAsync` of a data store returns what was there; of a hash map,
        /// nothing.
        returns: bool,
    },
    Update(Box<Updating>),
}

struct Waiter {
    thread: Thread,
    call: Call,
}

/// What a messaging request's `Done` is for.
enum Asked {
    Publish(Thread),
    Subscribe {
        thread: Thread,
        topic: String,
        callback: Function,
    },
    Unsubscribe,
}

/// The callbacks subscribed to one topic.
#[derive(Default)]
struct TopicCallbacks {
    callbacks: Vec<(u64, Function)>,
    /// Subscriptions asked for and not yet done.
    pending: usize,
}

#[derive(Default)]
struct Subscriptions {
    last: u64,
    topics: HashMap<String, TopicCallbacks>,
    /// Each connection's topic, while it is connected.
    topic_of: HashMap<u64, String>,
}

/// The store services' state in one runtime.
#[derive(Default)]
pub(crate) struct StoreState {
    handles: RefCell<Option<Stores>>,
    /// Each `DataStore` instance's name and scope, and back.
    data_stores: RefCell<HashMap<InstanceId, (String, String)>>,
    data_by_name: RefCell<HashMap<(String, String), InstanceId>>,
    /// Each `MemoryStoreHashMap` instance's name, and back.
    maps: RefCell<HashMap<InstanceId, String>>,
    maps_by_name: RefCell<HashMap<String, InstanceId>>,
    data_waiting: RefCell<HashMap<RequestId, Waiter>>,
    memory_waiting: RefCell<HashMap<RequestId, Waiter>>,
    messaging_waiting: RefCell<HashMap<RequestId, Asked>>,
    subscriptions: RefCell<Subscriptions>,
}

impl StoreState {
    pub(crate) fn set(&self, stores: Stores) {
        *self.handles.borrow_mut() = Some(stores);
    }

    fn game(&self) -> GameId {
        self.handles
            .borrow()
            .as_ref()
            .map_or(GameId(0), |stores| stores.game)
    }

    fn data(&self, request: DataRequest) -> mlua::Result<RequestId> {
        match self.handles.try_borrow_mut() {
            Ok(mut handles) => match handles.as_mut() {
                Some(stores) => Ok(stores.data.request(request)),
                None => fail("the data store is not available"),
            },
            Err(_) => fail("the data store cannot be asked from here"),
        }
    }

    fn memory(&self, request: MemoryRequest) -> mlua::Result<RequestId> {
        match self.handles.try_borrow_mut() {
            Ok(mut handles) => match handles.as_mut() {
                Some(stores) => Ok(stores.memory.request(request)),
                None => fail("the memory store is not available"),
            },
            Err(_) => fail("the memory store cannot be asked from here"),
        }
    }

    fn messaging(&self, request: MessagingRequest) -> mlua::Result<RequestId> {
        match self.handles.try_borrow_mut() {
            Ok(mut handles) => match handles.as_mut() {
                Some(stores) => Ok(stores.messaging.request(request)),
                None => fail("messaging is not available"),
            },
            Err(_) => fail("messaging cannot be asked from here"),
        }
    }

    fn unix_ms(&self) -> u64 {
        self.handles
            .borrow()
            .as_ref()
            .map_or(0, |stores| (stores.unix_ms)())
    }
}

/// Fails unless this runtime can reach the store behind `service`: a client never
/// can, as on Roblox, and a runtime given no stores cannot either.
fn reachable(shared: &Shared, service: &str) -> mlua::Result<()> {
    if shared.players.borrow().follows() {
        return fail(match service {
            DATA_STORE_SERVICE => "DataStore can't be accessed from client".to_owned(),
            other => format!("{other} must be called from server"),
        });
    }
    if shared.stores.handles.borrow().is_none() {
        return fail(format!(
            "{service} is not available: this game was started with no stores"
        ));
    }
    Ok(())
}

/// A name or key: present and at most 50 characters, in the words Roblox uses.
fn checked_name(what: &str, text: String) -> mlua::Result<String> {
    if text.is_empty() {
        return fail(format!("{what} can't be empty."));
    }
    if text.chars().count() > MAX_NAME_LEN {
        return fail(format!(
            "{what} exceeds the {MAX_NAME_LEN} character limit."
        ));
    }
    Ok(text)
}

fn data_value(value: &LuaValue) -> mlua::Result<Vec<u8>> {
    let bytes = json::encode(value, "DataStore").map_err(mlua::Error::RuntimeError)?;
    if bytes.len() > MAX_DATA_VALUE {
        return fail("Serialized value exceeds 4MB limit.");
    }
    Ok(bytes)
}

fn memory_value(value: &LuaValue) -> mlua::Result<Vec<u8>> {
    let bytes = json::encode(value, "MemoryStore").map_err(mlua::Error::RuntimeError)?;
    if bytes.len() > MAX_MEMORY_VALUE {
        return fail("Value size exceeds limit (32 KB)");
    }
    Ok(bytes)
}

fn expiration(args: &Args, index: usize) -> mlua::Result<Duration> {
    let seconds = args.number(index)?;
    if !(seconds > 0.0 && seconds <= MAX_EXPIRATION) {
        return fail("expiration must be between 0 and 3,888,000");
    }
    Ok(Duration::from_secs_f64(seconds))
}

/// The value a non-yielding argument must not be.
fn present(args: &Args, index: usize) -> mlua::Result<LuaValue> {
    let value = args.get(index).clone();
    if value.is_nil() {
        return fail(format!("Argument {index} missing or nil"));
    }
    Ok(value)
}

/// What a method was called on: a data store or a hash map this runtime made.
enum Holder {
    Data(String, String),
    Map(String),
}

fn holder(shared: &Shared, args: &Args, method: &str) -> mlua::Result<Holder> {
    let id = args.this()?;
    if let Some((name, scope)) = shared.stores.data_stores.borrow().get(&id) {
        return Ok(Holder::Data(name.clone(), scope.clone()));
    }
    if let Some(name) = shared.stores.maps.borrow().get(&id) {
        return Ok(Holder::Map(name.clone()));
    }
    fail(format!(
        "{method} needs a store made by GetDataStore or GetHashMap"
    ))
}

/// Makes the instance that stands for a store, outside the tree, named as it is.
fn make_instance(shared: &Shared, class: &str, name: &str) -> mlua::Result<InstanceId> {
    let mut model = shared.model.borrow_mut();
    let id = model
        .create_unchecked(class)
        .map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
    let _ = model.set(id, "Name", placewright_core::Value::string(name));
    Ok(id)
}

/// Adds the store methods: the plain ones to `raw.methods`, the yielding ones to
/// `raw.yielding`, which the glue wraps to yield after each.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let yielding = lua.create_table()?;

    let s = shared.clone();
    methods.raw_set(
        "GetDataStore",
        guard(lua, "GetDataStore", move |lua, args| {
            args.this()?;
            reachable(&s, DATA_STORE_SERVICE)?;
            let name = checked_name("DataStore name", args.string(1)?)?;
            let scope = match args.get(2) {
                LuaValue::Nil => DEFAULT_SCOPE.to_owned(),
                _ => checked_name("DataStore scope", args.string(2)?)?,
            };
            if !args.get(3).is_nil() {
                return fail("DataStoreOptions are not supported");
            }
            let key = (name.clone(), scope.clone());
            let known = s.stores.data_by_name.borrow().get(&key).copied();
            let id = match known {
                Some(id) => id,
                None => {
                    let id = make_instance(&s, "DataStore", &name)?;
                    s.stores.data_stores.borrow_mut().insert(id, key.clone());
                    s.stores.data_by_name.borrow_mut().insert(key, id);
                    id
                }
            };
            s.instance(lua, id)
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "GetHashMap",
        guard(lua, "GetHashMap", move |lua, args| {
            args.this()?;
            reachable(&s, MEMORY_STORE_SERVICE)?;
            let name = args.string(1)?;
            if name.is_empty() {
                return fail("a hash map's name can't be empty");
            }
            let known = s.stores.maps_by_name.borrow().get(&name).copied();
            let id = match known {
                Some(id) => id,
                None => {
                    let id = make_instance(&s, HASH_MAP, &name)?;
                    s.stores.maps.borrow_mut().insert(id, name.clone());
                    s.stores.maps_by_name.borrow_mut().insert(name, id);
                    id
                }
            };
            s.instance(lua, id)
        })?,
    )?;

    let s = shared.clone();
    yielding.raw_set(
        "GetAsync",
        guard(lua, "GetAsync", move |lua, args| {
            let thread = lua.current_thread();
            match holder(&s, &args, "GetAsync")? {
                Holder::Data(store, scope) => {
                    let key = checked_name("Key name", args.string(1)?)?;
                    let key = DataKey::new(s.stores.game(), store, scope, key);
                    let id = s.stores.data(DataRequest::Get(key))?;
                    wait_data(&s, id, thread, Call::Get);
                }
                Holder::Map(map) => {
                    let key = map_key(&s, map, &args)?;
                    let id = s.stores.memory(MemoryRequest::Get(key))?;
                    wait_memory(&s, id, thread, Call::Get);
                }
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    yielding.raw_set(
        "SetAsync",
        guard(lua, "SetAsync", move |lua, args| {
            let thread = lua.current_thread();
            match holder(&s, &args, "SetAsync")? {
                Holder::Data(store, scope) => {
                    let key = checked_name("Key name", args.string(1)?)?;
                    let value = data_value(&present(&args, 2)?)?;
                    // The user ids are accepted and not kept; options are refused.
                    if !args.get(4).is_nil() {
                        return fail("DataStoreSetOptions are not supported");
                    }
                    let key = DataKey::new(s.stores.game(), store, scope, key);
                    let id = s.stores.data(DataRequest::Set(key, value))?;
                    wait_data(&s, id, thread, Call::Set);
                }
                Holder::Map(map) => {
                    let key = map_key(&s, map, &args)?;
                    let value = memory_value(&present(&args, 2)?)?;
                    let expires = expiration(&args, 3)?;
                    // Read, then write if unchanged, so the reply can say whether
                    // the key held a value.
                    let updating = Updating {
                        target: Target::Memory(key.clone(), expires),
                        change: Change::Replace(value),
                        writing: None,
                        existed: false,
                    };
                    let id = s.stores.memory(MemoryRequest::Get(key))?;
                    wait_memory(&s, id, thread, Call::Update(Box::new(updating)));
                }
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    yielding.raw_set(
        "UpdateAsync",
        guard(lua, "UpdateAsync", move |lua, args| {
            let thread = lua.current_thread();
            let holder = holder(&s, &args, "UpdateAsync")?;
            let (target, function) = match holder {
                Holder::Data(store, scope) => {
                    let key = checked_name("Key name", args.string(1)?)?;
                    let function = args.function(2)?;
                    let key = DataKey::new(s.stores.game(), store, scope, key);
                    (Target::Data(key), function)
                }
                Holder::Map(map) => {
                    let key = map_key(&s, map, &args)?;
                    let function = args.function(2)?;
                    (Target::Memory(key, expiration(&args, 3)?), function)
                }
            };
            start_update(&s, thread, target, Change::Transform(function))
        })?,
    )?;

    let s = shared.clone();
    yielding.raw_set(
        "IncrementAsync",
        guard(lua, "IncrementAsync", move |lua, args| {
            let thread = lua.current_thread();
            let Holder::Data(store, scope) = holder(&s, &args, "IncrementAsync")? else {
                return fail("IncrementAsync needs a store made by GetDataStore");
            };
            let key = checked_name("Key name", args.string(1)?)?;
            let delta = args.number_or(2, 1.0)?;
            if delta.fract() != 0.0 || !delta.is_finite() || delta.abs() >= 9.0e15 {
                return fail("IncrementAsync's delta must be an integer");
            }
            if !args.get(4).is_nil() {
                return fail("DataStoreIncrementOptions are not supported");
            }
            let key = DataKey::new(s.stores.game(), store, scope, key);
            start_update(
                &s,
                thread,
                Target::Data(key),
                Change::Increment(delta as i64),
            )
        })?,
    )?;

    let s = shared.clone();
    yielding.raw_set(
        "RemoveAsync",
        guard(lua, "RemoveAsync", move |lua, args| {
            let thread = lua.current_thread();
            match holder(&s, &args, "RemoveAsync")? {
                Holder::Data(store, scope) => {
                    let key = checked_name("Key name", args.string(1)?)?;
                    let key = DataKey::new(s.stores.game(), store, scope, key);
                    let id = s.stores.data(DataRequest::Remove(key))?;
                    wait_data(&s, id, thread, Call::Remove { returns: true });
                }
                Holder::Map(map) => {
                    let key = map_key(&s, map, &args)?;
                    let id = s.stores.memory(MemoryRequest::Remove(key))?;
                    wait_memory(&s, id, thread, Call::Remove { returns: false });
                }
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    yielding.raw_set(
        "PublishAsync",
        guard(lua, "PublishAsync", move |lua, args| {
            args.this()?;
            reachable(&s, MESSAGING_SERVICE)?;
            let topic = args.string(1)?;
            let data = json::encode(args.get(2), "a message").map_err(mlua::Error::RuntimeError)?;
            let request = MessagingRequest::Publish {
                topic: Topic::new(s.stores.game(), topic),
                data,
                sent_ms: s.stores.unix_ms(),
            };
            let id = s.stores.messaging(request)?;
            let asked = Asked::Publish(lua.current_thread());
            s.stores.messaging_waiting.borrow_mut().insert(id, asked);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    yielding.raw_set(
        "SubscribeAsync",
        guard(lua, "SubscribeAsync", move |lua, args| {
            args.this()?;
            reachable(&s, MESSAGING_SERVICE)?;
            let topic = args.string(1)?;
            let callback = args.function(2)?;
            let request = MessagingRequest::Subscribe(Topic::new(s.stores.game(), topic.clone()));
            let id = s.stores.messaging(request)?;
            s.stores
                .subscriptions
                .borrow_mut()
                .topics
                .entry(topic.clone())
                .or_default()
                .pending += 1;
            let asked = Asked::Subscribe {
                thread: lua.current_thread(),
                topic,
                callback,
            };
            s.stores.messaging_waiting.borrow_mut().insert(id, asked);
            Ok(())
        })?,
    )?;

    raw.raw_set("yielding", yielding)
}

fn map_key(shared: &Shared, map: String, args: &Args) -> mlua::Result<MemoryKey> {
    let key = args.string(1)?;
    if key.is_empty() {
        return fail("Key name can't be empty.");
    }
    Ok(MemoryKey::new(shared.stores.game(), map, key))
}

fn wait_data(shared: &Shared, id: RequestId, thread: Thread, call: Call) {
    let waiter = Waiter { thread, call };
    shared.stores.data_waiting.borrow_mut().insert(id, waiter);
}

fn wait_memory(shared: &Shared, id: RequestId, thread: Thread, call: Call) {
    let waiter = Waiter { thread, call };
    shared.stores.memory_waiting.borrow_mut().insert(id, waiter);
}

fn start_update(
    shared: &Shared,
    thread: Thread,
    target: Target,
    change: Change,
) -> mlua::Result<()> {
    let updating = Box::new(Updating {
        target: target.clone(),
        change,
        writing: None,
        existed: false,
    });
    match target {
        Target::Data(key) => {
            let id = shared.stores.data(DataRequest::Get(key))?;
            wait_data(shared, id, thread, Call::Update(updating));
        }
        Target::Memory(key, _) => {
            let id = shared.stores.memory(MemoryRequest::Get(key))?;
            wait_memory(shared, id, thread, Call::Update(updating));
        }
    }
    Ok(())
}

/// Ends a subscription: its callback is called no more, and once a topic has no
/// callback left and none is on its way, the server stops listening to it.
pub(crate) fn unsubscribe(shared: &Shared, connection: u64) {
    let emptied = {
        let mut subscriptions = shared.stores.subscriptions.borrow_mut();
        let Some(topic) = subscriptions.topic_of.remove(&connection) else {
            return;
        };
        let Some(callbacks) = subscriptions.topics.get_mut(&topic) else {
            return;
        };
        callbacks.callbacks.retain(|(id, _)| *id != connection);
        let emptied = callbacks.callbacks.is_empty() && callbacks.pending == 0;
        if emptied {
            subscriptions.topics.remove(&topic);
        }
        emptied.then_some(topic)
    };
    if let Some(topic) = emptied {
        let request = MessagingRequest::Unsubscribe(Topic::new(shared.stores.game(), topic));
        if let Ok(id) = shared.stores.messaging(request) {
            shared
                .stores
                .messaging_waiting
                .borrow_mut()
                .insert(id, Asked::Unsubscribe);
        }
    }
}

/// Whether a subscription's connection is still connected.
pub(crate) fn subscribed(shared: &Shared, connection: u64) -> bool {
    shared
        .stores
        .subscriptions
        .borrow()
        .topic_of
        .contains_key(&connection)
}

/// Resumes a waiting thread at the next resumption point: with `true` and the
/// results, or `false` and the error the glue raises in it.
fn finish(shared: &Shared, lua: &Lua, thread: Thread, outcome: Result<Vec<LuaValue>, String>) {
    let args = match outcome {
        Ok(mut values) => {
            values.insert(0, LuaValue::Boolean(true));
            values
        }
        Err(message) => match lua.create_string(&message) {
            Ok(message) => vec![LuaValue::Boolean(false), LuaValue::String(message)],
            Err(error) => {
                shared.report(&error);
                return;
            }
        },
    };
    let task = Task::Thread {
        thread,
        args,
        resume: ResumeWith::Args,
    };
    shared.schedule(task, |scheduler, task| scheduler.defer(task));
}

/// Calls a script's function in a thread of its own, which may not yield. Gives
/// its first result.
fn call_transform(
    shared: &Shared,
    lua: &Lua,
    function: &Function,
    args: Vec<LuaValue>,
) -> Result<LuaValue, String> {
    let Some(_nested) = shared.enter() else {
        return Err("UpdateAsync is nested too deeply".to_owned());
    };
    let thread = lua
        .create_thread(function.clone())
        .map_err(|error| error.to_string())?;
    let result = thread.resume::<MultiValue>(MultiValue::from_vec(args));
    if thread.status() == ThreadStatus::Resumable {
        // It yielded. Nothing may resume it now.
        shared.unschedule(&thread);
        let _ = shared.close.call::<Variadic<LuaValue>>(&thread);
        return Err("UpdateAsync's transform function cannot yield".to_owned());
    }
    match result {
        Ok(values) => Ok(values.into_iter().next().unwrap_or(LuaValue::Nil)),
        Err(error) => {
            let message = error_message(&error);
            Err(match message.split_once("\nstack traceback:\n") {
                Some((message, _)) => message.to_owned(),
                None => message,
            })
        }
    }
}

/// The update's new value made from the key's current bytes: `None` to cancel.
fn change_value(
    shared: &Shared,
    lua: &Lua,
    updating: &Updating,
    current: Option<&[u8]>,
) -> Result<Option<Vec<u8>>, String> {
    let memory = matches!(updating.target, Target::Memory(..));
    match &updating.change {
        Change::Replace(value) => Ok(Some(value.clone())),
        Change::Increment(delta) => {
            let now = match current {
                None => 0,
                Some(bytes) => match json::decode(lua, bytes)? {
                    LuaValue::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => n as i64,
                    _ => {
                        return Err(
                            "the value under the key is not an integer, so it cannot be \
                             incremented"
                                .to_owned(),
                        )
                    }
                },
            };
            let sum = now
                .checked_add(*delta)
                .ok_or("the incremented value is too large")?;
            json::encode(&LuaValue::Number(sum as f64), "DataStore").map(Some)
        }
        Change::Transform(function) => {
            let old = match current {
                Some(bytes) => json::decode(lua, bytes)?,
                None => LuaValue::Nil,
            };
            // A data store's transform also gets the key's info, which is not kept.
            let args = if memory {
                vec![old]
            } else {
                vec![old, LuaValue::Nil]
            };
            let new = call_transform(shared, lua, function, args)?;
            if new.is_nil() {
                return Ok(None);
            }
            let checked = if memory {
                memory_value(&new)
            } else {
                data_value(&new)
            };
            checked.map(Some).map_err(|error| error_message(&error))
        }
    }
}

/// The plain words of a store's error.
fn failure(error: DataError, memory: bool) -> String {
    let store = if memory { "memory store" } else { "data store" };
    match error {
        DataError::Failed(why) => format!("the {store} failed: {why}"),
        DataError::Conflict(_) => format!("the {store}'s key was written by someone else"),
        other => format!("the {store} failed: {other}"),
    }
}

fn decoded(lua: &Lua, bytes: &[u8]) -> Result<LuaValue, String> {
    json::decode(lua, bytes)
}

/// One reply of the data store or the memory store, to the waiter that asked.
fn answer(shared: &Shared, lua: &Lua, waiter: Waiter, reply: DataResult, memory: bool) {
    let Waiter { thread, call } = waiter;
    let outcome = match (call, reply) {
        (Call::Update(updating), reply) => {
            return step_update(shared, lua, thread, updating, reply)
        }
        (_, Err(error)) => Err(failure(error, memory)),
        (Call::Get, Ok(DataReply::Got(entry))) => match entry {
            Some(entry) => decoded(lua, &entry.value).map(|value| vec![value]),
            None => Ok(vec![LuaValue::Nil]),
        },
        (Call::Set, Ok(DataReply::Stored(Version(version)))) => lua
            .create_string(version.to_string())
            .map(|text| vec![LuaValue::String(text)])
            .map_err(|error| error.to_string()),
        (Call::Remove { returns }, Ok(DataReply::Removed(entry))) => match entry {
            Some(entry) if returns => decoded(lua, &entry.value).map(|value| vec![value]),
            _ if returns => Ok(vec![LuaValue::Nil]),
            _ => Ok(Vec::new()),
        },
        (_, Ok(other)) => Err(format!(
            "the store gave an answer that was not asked for: {other:?}"
        )),
    };
    finish(shared, lua, thread, outcome);
}

fn step_update(
    shared: &Shared,
    lua: &Lua,
    thread: Thread,
    mut updating: Box<Updating>,
    reply: DataResult,
) {
    let memory = matches!(updating.target, Target::Memory(..));
    let current: Option<Entry> = match (reply, updating.writing.take()) {
        (Ok(DataReply::Got(current)), None) => current,
        (Ok(DataReply::Written(_)), Some(value)) => {
            let outcome = match &updating.change {
                // A hash map's SetAsync says whether the key held a value.
                Change::Replace(_) => Ok(vec![LuaValue::Boolean(updating.existed)]),
                _ => decoded(lua, &value).map(|value| vec![value]),
            };
            return finish(shared, lua, thread, outcome);
        }
        // The conflict holds what is there now: no need to read again.
        (Err(DataError::Conflict(current)), Some(_)) => current,
        (Err(error), _) => return finish(shared, lua, thread, Err(failure(error, memory))),
        (Ok(other), _) => {
            let why = format!("the store gave an answer that was not asked for: {other:?}");
            return finish(shared, lua, thread, Err(why));
        }
    };
    updating.existed = current.is_some();
    let value = current.as_ref().map(|entry| entry.value.as_slice());
    let new = match change_value(shared, lua, &updating, value) {
        Ok(Some(new)) => new,
        // Cancelled: nothing is written, and the call returns nil.
        Ok(None) => return finish(shared, lua, thread, Ok(vec![LuaValue::Nil])),
        Err(why) => return finish(shared, lua, thread, Err(why)),
    };
    let expected = current.map(|entry| entry.version);
    updating.writing = Some(new.clone());
    let asked = match updating.target.clone() {
        Target::Data(key) => shared
            .stores
            .data(DataRequest::WriteIf {
                key,
                expected,
                value: Some(new),
            })
            .map(|id| wait_data(shared, id, thread.clone(), Call::Update(updating))),
        Target::Memory(key, expires) => shared
            .stores
            .memory(MemoryRequest::WriteIf {
                key,
                expected,
                value: Some((new, expires)),
            })
            .map(|id| wait_memory(shared, id, thread.clone(), Call::Update(updating))),
    };
    if let Err(error) = asked {
        finish(shared, lua, thread, Err(error_message(&error)));
    }
}

/// Polls each role and hands what has arrived to the threads waiting for it and to
/// the subscriptions. The threads resume at the next resumption point. The runtime
/// calls this at the start of each step.
pub(crate) fn poll(shared: &Shared, lua: &Lua) {
    // Each poll is taken whole before any script code runs, which may ask more.
    let (data, memory, messaging) = {
        let mut handles = shared.stores.handles.borrow_mut();
        let Some(stores) = handles.as_mut() else {
            return;
        };
        (
            stores.data.poll(),
            stores.memory.poll(),
            stores.messaging.poll(),
        )
    };
    for (id, reply) in data {
        let waiter = shared.stores.data_waiting.borrow_mut().remove(&id);
        if let Some(waiter) = waiter {
            answer(shared, lua, waiter, reply, false);
        }
    }
    for (id, reply) in memory {
        let waiter = shared.stores.memory_waiting.borrow_mut().remove(&id);
        if let Some(waiter) = waiter {
            answer(shared, lua, waiter, reply, true);
        }
    }
    for event in messaging {
        match event {
            MessagingEvent::Done(id, outcome) => {
                let asked = shared.stores.messaging_waiting.borrow_mut().remove(&id);
                if let Some(asked) = asked {
                    done(shared, lua, asked, outcome);
                }
            }
            MessagingEvent::Message(message) => deliver(shared, lua, &message),
        }
    }
}

fn messaging_failure(error: MessagingError) -> String {
    error.to_string()
}

fn done(shared: &Shared, lua: &Lua, asked: Asked, outcome: Result<(), MessagingError>) {
    match asked {
        Asked::Publish(thread) => {
            let outcome = outcome.map(|()| Vec::new()).map_err(messaging_failure);
            finish(shared, lua, thread, outcome);
        }
        Asked::Subscribe {
            thread,
            topic,
            callback,
        } => {
            let connection = {
                let mut subscriptions = shared.stores.subscriptions.borrow_mut();
                let subscriptions = &mut *subscriptions;
                let callbacks = subscriptions.topics.entry(topic.clone()).or_default();
                callbacks.pending = callbacks.pending.saturating_sub(1);
                match outcome {
                    Ok(()) => {
                        subscriptions.last += 1;
                        let id = subscriptions.last;
                        callbacks.callbacks.push((id, callback));
                        subscriptions.topic_of.insert(id, topic);
                        Ok(id)
                    }
                    Err(error) => Err(messaging_failure(error)),
                }
            };
            let outcome = connection.and_then(|id| {
                lua.create_userdata(ConnectionRef::Subscription(id))
                    .map(|data| vec![LuaValue::UserData(data)])
                    .map_err(|error| error.to_string())
            });
            finish(shared, lua, thread, outcome);
        }
        Asked::Unsubscribe => {}
    }
}

/// Calls each callback subscribed to a message's topic, each in a thread of its
/// own at the next resumption point, with `{Data, Sent}`.
fn deliver(shared: &Shared, lua: &Lua, message: &placewright_roles::Message) {
    let callbacks: Vec<Function> = {
        let subscriptions = shared.stores.subscriptions.borrow();
        match subscriptions.topics.get(&message.topic.name) {
            Some(topic) => topic.callbacks.iter().map(|(_, f)| f.clone()).collect(),
            None => return,
        }
    };
    for callback in callbacks {
        let made = (|| {
            // Data another program sent that is not JSON arrives as its text.
            let data = match json::decode(lua, &message.data) {
                Ok(value) => value,
                Err(_) => LuaValue::String(lua.create_string(&message.data)?),
            };
            let table = lua.create_table()?;
            table.raw_set("Data", data)?;
            table.raw_set("Sent", message.sent_ms as f64 / 1000.0)?;
            Ok::<_, mlua::Error>((lua.create_thread(callback)?, table))
        })();
        match made {
            Ok((thread, table)) => {
                let task = Task::Thread {
                    thread,
                    args: vec![LuaValue::Table(table)],
                    resume: ResumeWith::Args,
                };
                shared.schedule(task, |scheduler, task| scheduler.defer(task));
            }
            Err(error) => shared.report(&error),
        }
    }
}
