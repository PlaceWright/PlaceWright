//! `MemoryStoreService`: the hash maps, sorted maps and queues every server of a game
//! shares for a while.
//!
//! A failure starts with the name of its status, as in `DataUpdateConflict: ...`. The
//! design is in `.claude/docs/design/messaging-and-memory-store.md`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use mlua::{Function, Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_roles::{
    Bound, MapKind, MapName, MemoryEntry, MemoryError, MemoryKey, MemoryReply, MemoryRequest,
    MemoryResult, MemoryWrite, QueueName, Range, RequestId, SortKey,
};

use super::budget::Bucket;
use super::pages::{show, Page, Target};
use super::{call_transform, make_instance, reachable, Then};
use crate::runtime::call::{fail, missing, number_of, Args};
use crate::runtime::running::RunId;
use crate::runtime::services::{one, settle, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::{from_lua, json};

pub(super) const SERVICE: &str = "MemoryStoreService";
const HASH_MAP: &str = "MemoryStoreHashMap";
const SORTED_MAP: &str = "MemoryStoreSortedMap";
const QUEUE: &str = "MemoryStoreQueue";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "GetHashMap", Does::Answers(get_hash_map)),
    (SERVICE, "GetSortedMap", Does::Answers(get_sorted_map)),
    (SERVICE, "GetQueue", Does::Answers(get_queue)),
    (HASH_MAP, "GetAsync", Does::Waits(get)),
    (HASH_MAP, "SetAsync", Does::Waits(set)),
    (HASH_MAP, "UpdateAsync", Does::Waits(update)),
    (HASH_MAP, "RemoveAsync", Does::Waits(remove)),
    (HASH_MAP, "ListItemsAsync", Does::Waits(list_items)),
    (SORTED_MAP, "GetAsync", Does::Waits(get)),
    (SORTED_MAP, "SetAsync", Does::Waits(set)),
    (SORTED_MAP, "UpdateAsync", Does::Waits(update)),
    (SORTED_MAP, "RemoveAsync", Does::Waits(remove)),
    (SORTED_MAP, "GetRangeAsync", Does::Waits(get_range)),
    (SORTED_MAP, "GetSizeAsync", Does::Waits(map_size)),
    (QUEUE, "AddAsync", Does::Waits(add)),
    (QUEUE, "ReadAsync", Does::Waits(read)),
    (QUEUE, "RemoveAsync", Does::Waits(finish)),
    (QUEUE, "GetSizeAsync", Does::Waits(queue_size)),
];

/// The most bytes a value may take, encoded: 32 KB.
const MOST_VALUE: usize = 32 * 1024;

/// The most characters a key or a sort key may have.
const MOST_KEY: usize = 128;

/// The longest expiration, in seconds: 45 days.
const LONGEST: f64 = 3_888_000.0;

/// The most items one call may list and one read may take.
const MOST_LISTED: f64 = 200.0;
const MOST_READ: f64 = 100.0;

/// Seconds an item that was read stays out of sight unless the script says otherwise.
const HIDDEN_SECONDS: f64 = 30.0;

/// Seconds between the reads of a queue that waits for items.
const READ_AGAIN: f64 = 2.0;

/// Request units a minute: for the server, and for each player in it.
const UNITS: (f64, f64) = (1000.0, 120.0);

/// How many times an update is tried before it gives up.
const TRIES: u32 = 20;

/// What a method was called on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Structure {
    Map(MapKind, String),
    /// A queue, with how many milliseconds what is read from it is hidden.
    Queue(String, u64),
}

/// A read of a queue that looks again after a while.
struct Reading {
    queue: QueueName,
    count: u32,
    all_or_nothing: bool,
    hidden_for: Duration,
    /// When it stops waiting; never, if `None`.
    until: Option<f64>,
    thread: Thread,
    run: Option<RunId>,
}

/// The state of the memory stores in one runtime.
#[derive(Default)]
pub(crate) struct MemoryState {
    opened: RefCell<HashMap<Structure, InstanceId>>,
    structures: RefCell<HashMap<InstanceId, Structure>>,
    waiting: RefCell<HashMap<RequestId, Then<MemoryResult>>>,
    units: Cell<Option<Bucket>>,
    /// The reads that found nothing, with when each looks again.
    reading: RefCell<Vec<(f64, Reading)>>,
}

fn now(shared: &Shared) -> f64 {
    shared.scheduler.borrow().time()
}

// ----- Asking -----

/// The request units left, brought up to date.
fn units(shared: &Shared) -> Bucket {
    let now = now(shared);
    let state = &shared.stores.memory;
    let mut units = state.units.get().unwrap_or(Bucket::new(UNITS.0, now));
    units.fill(UNITS.0 + UNITS.1 * shared.player_count() as f64, now);
    units
}

/// Counts units that were used beyond those a request started with.
fn count_units(shared: &Shared, more: usize) {
    let mut units = units(shared);
    units.left -= more as f64;
    shared.stores.memory.units.set(Some(units));
}

/// Makes a request that costs `cost` units, or fails if there are too few left.
fn ask(
    shared: &Rc<Shared>,
    cost: f64,
    request: MemoryRequest,
    then: Then<MemoryResult>,
) -> mlua::Result<()> {
    let mut units = units(shared);
    let enough = units.take(cost);
    shared.stores.memory.units.set(Some(units));
    if !enough {
        return fail("TotalRequestsOverLimit: Exceeds universe-level request unit limit.");
    }
    match shared.stores.ask_memory(request) {
        Ok(id) => {
            shared.stores.memory.waiting.borrow_mut().insert(id, then);
            Ok(())
        }
        Err(why) => fail(format!("InternalError: {why}")),
    }
}

fn failure(error: MemoryError) -> mlua::Error {
    mlua::Error::RuntimeError(match error {
        MemoryError::Conflict(_) => {
            "DataUpdateConflict: Conflict due to concurrent update.".to_owned()
        }
        MemoryError::TooManyItems => "DataStructureItemsOverLimit: Exceeds data structure level \
                                      item count limit (1M)."
            .to_owned(),
        MemoryError::TooManyBytes => "DataStructureMemoryOverLimit: Exceeds data structure \
                                      level memory size limit (100 MB)."
            .to_owned(),
        MemoryError::Failed(why) => format!("InternalError: {why}"),
        other => format!("InternalError: {other}"),
    })
}

fn unexpected<T>(reply: &MemoryReply) -> mlua::Result<T> {
    fail(format!(
        "InternalError: an answer that was not asked for: {reply:?}"
    ))
}

// ----- Arguments -----

fn invalid<T>(why: impl std::fmt::Display) -> mlua::Result<T> {
    fail(format!("InvalidRequest: {why}"))
}

fn structure(shared: &Shared, id: InstanceId) -> mlua::Result<Structure> {
    let known = shared.stores.memory.structures.borrow().get(&id).cloned();
    match known {
        Some(structure) => Ok(structure),
        None => invalid("this was not given by MemoryStoreService"),
    }
}

fn map_name(shared: &Shared, id: InstanceId) -> mlua::Result<MapName> {
    match structure(shared, id)? {
        Structure::Map(kind, name) => Ok(MapName {
            game: shared.stores.game(),
            kind,
            name,
        }),
        Structure::Queue(..) => invalid("a queue has no keys"),
    }
}

fn queue_name(shared: &Shared, id: InstanceId) -> mlua::Result<(QueueName, Duration)> {
    match structure(shared, id)? {
        Structure::Queue(name, hidden) => {
            let game = shared.stores.game();
            Ok((QueueName { game, name }, Duration::from_millis(hidden)))
        }
        Structure::Map(..) => invalid("a map is not a queue"),
    }
}

fn checked_key(what: &str, key: String) -> mlua::Result<String> {
    if key.is_empty() {
        return invalid(format!("the {what} can't be empty"));
    }
    if key.chars().count() > MOST_KEY {
        return invalid(format!("the {what} exceeds {MOST_KEY} characters"));
    }
    Ok(key)
}

fn map_and_key(shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MemoryKey> {
    let map = map_name(shared, id)?;
    let key = checked_key("key", args.cast_string(1)?)?;
    Ok(MemoryKey { map, key })
}

fn stored(value: &LuaValue) -> mlua::Result<Vec<u8>> {
    let text = match json::encode_strict(value) {
        Ok(text) => text,
        Err(json::Refused::Type(kind)) => {
            return invalid(format!("Can't store {kind} in MemoryStore."))
        }
        Err(json::Refused::Why(why)) => return invalid(why),
    };
    if text.len() > MOST_VALUE {
        return fail("ItemValueSizeTooLarge: Value size exceeds limit (32 KB).");
    }
    Ok(text.into_bytes())
}

fn decoded(lua: &Lua, bytes: &[u8]) -> mlua::Result<LuaValue> {
    match json::decode(lua, bytes)? {
        Some(value) => Ok(value),
        None => fail("InternalError: the value kept is not JSON"),
    }
}

fn expiration(args: &Args, index: usize) -> mlua::Result<Duration> {
    let seconds = args.cast_number(index)?;
    if !(seconds > 0.0 && seconds <= LONGEST) {
        return invalid("expiration must be between 0 and 3,888,000");
    }
    Ok(Duration::from_secs_f64(seconds))
}

fn sort_key(value: &LuaValue) -> mlua::Result<Option<SortKey>> {
    match value {
        LuaValue::Nil => Ok(None),
        LuaValue::String(text) => {
            let text = checked_key("sort key", text.to_string_lossy())?;
            Ok(Some(SortKey::Text(text)))
        }
        LuaValue::Integer(_) | LuaValue::Number(_) => match number_of(value) {
            Some(n) if !n.is_nan() => Ok(Some(SortKey::Number(n))),
            _ => invalid("a sort key must be a number or a string"),
        },
        _ => invalid("a sort key must be a number or a string"),
    }
}

fn count_argument(args: &Args, index: usize, most: f64) -> mlua::Result<u32> {
    let count = args.cast_number(index)?;
    if count.fract() != 0.0 || !(1.0..=most).contains(&count) {
        return invalid(format!("count must be from 1 to {most}"));
    }
    Ok(count as u32)
}

fn sort_key_value(lua: &Lua, key: Option<&SortKey>) -> mlua::Result<LuaValue> {
    Ok(match key {
        None => LuaValue::Nil,
        Some(SortKey::Number(n)) => LuaValue::Number(*n),
        Some(SortKey::Text(text)) => LuaValue::String(lua.create_string(text)?),
    })
}

// ----- Opening -----

fn open(
    shared: &Shared,
    lua: &Lua,
    args: &Args,
    kind: Option<MapKind>,
) -> mlua::Result<MultiValue> {
    reachable(shared, SERVICE)?;
    let name = args.cast_string(1)?;
    if name.is_empty() {
        return invalid("the name can't be empty");
    }
    let (class, structure) = match kind {
        Some(kind) => (
            match kind {
                MapKind::Hash => HASH_MAP,
                MapKind::Sorted => SORTED_MAP,
            },
            Structure::Map(kind, name.clone()),
        ),
        None => {
            let seconds = match args.get(2) {
                LuaValue::Nil => HIDDEN_SECONDS,
                _ => args.cast_number(2)?,
            };
            if !(0.0..=LONGEST).contains(&seconds) {
                return invalid("invisibilityTimeout must be between 0 and 3,888,000");
            }
            let hidden = (seconds * 1000.0) as u64;
            (QUEUE, Structure::Queue(name.clone(), hidden))
        }
    };
    let state = &shared.stores.memory;
    let known = state.opened.borrow().get(&structure).copied();
    let id = match known {
        Some(id) => id,
        None => {
            let id = make_instance(shared, class, &name)?;
            state.opened.borrow_mut().insert(structure.clone(), id);
            state.structures.borrow_mut().insert(id, structure);
            id
        }
    };
    one(lua, shared.instance(lua, id)?)
}

fn get_hash_map(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    open(shared, lua, args, Some(MapKind::Hash))
}

fn get_sorted_map(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    open(shared, lua, args, Some(MapKind::Sorted))
}

fn get_queue(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    open(shared, lua, args, None)
}

// ----- Maps -----

/// An item as a script gets it: its value, and in a sorted map its sort key.
fn given(lua: &Lua, kind: MapKind, item: Option<&MemoryEntry>) -> mlua::Result<Vec<LuaValue>> {
    let mut values = vec![match item {
        Some(item) => decoded(lua, &item.value)?,
        None => LuaValue::Nil,
    }];
    if kind == MapKind::Sorted {
        let key = item.and_then(|item| item.sort_key.as_ref());
        values.push(sort_key_value(lua, key)?);
    }
    Ok(values)
}

fn get(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let key = map_and_key(shared, id, args)?;
    let kind = key.map.kind;
    let then: Then<MemoryResult> = Box::new(move |shared, lua, reply| {
        let values = match reply.map_err(failure) {
            Ok(MemoryReply::Got(item)) => given(lua, kind, item.as_ref()),
            Ok(other) => unexpected(&other),
            Err(error) => Err(error),
        };
        settle(shared, lua, thread, values);
    });
    ask(shared, 1.0, MemoryRequest::Get(key), then)
}

fn set(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let key = map_and_key(shared, id, args)?;
    if args.get(2).is_nil() {
        return missing(2);
    }
    let write = MemoryWrite {
        value: stored(args.get(2))?,
        expires: expiration(args, 3)?,
        sort_key: match key.map.kind {
            MapKind::Sorted => sort_key(args.get(4))?,
            MapKind::Hash => None,
        },
    };
    let then: Then<MemoryResult> = Box::new(move |shared, lua, reply| {
        let existed = match reply.map_err(failure) {
            Ok(MemoryReply::Stored { existed, .. }) => Ok(vec![LuaValue::Boolean(existed)]),
            Ok(other) => unexpected(&other),
            Err(error) => Err(error),
        };
        settle(shared, lua, thread, existed);
    });
    ask(shared, 1.0, MemoryRequest::Set(key, write), then)
}

/// Resumes the thread with nothing once the request is done.
fn when_done(thread: Thread) -> Then<MemoryResult> {
    Box::new(move |shared, lua, reply| {
        let done = reply.map_err(failure).map(|_| Vec::new());
        settle(shared, lua, thread, done);
    })
}

/// Resumes the thread with the size the reply holds.
fn when_sized(thread: Thread) -> Then<MemoryResult> {
    Box::new(move |shared, lua, reply| {
        let size = match reply.map_err(failure) {
            Ok(MemoryReply::Size(size)) => Ok(vec![LuaValue::Number(size as f64)]),
            Ok(other) => unexpected(&other),
            Err(error) => Err(error),
        };
        settle(shared, lua, thread, size);
    })
}

fn remove(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let key = map_and_key(shared, id, args)?;
    ask(shared, 1.0, MemoryRequest::Remove(key), when_done(thread))
}

fn map_size(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let map = map_name(shared, id)?;
    ask(shared, 1.0, MemoryRequest::Size(map), when_sized(thread))
}

/// An update under way.
struct Updating {
    key: MemoryKey,
    transform: Function,
    expires: Duration,
    thread: Thread,
    /// The checked write waited on; `None` while the read is.
    writing: Option<MemoryWrite>,
    tries: u32,
}

fn update(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let key = map_and_key(shared, id, args)?;
    let updating = Updating {
        transform: args.function(2)?,
        expires: expiration(args, 3)?,
        key: key.clone(),
        thread,
        writing: None,
        tries: 0,
    };
    let then: Then<MemoryResult> =
        Box::new(move |shared, lua, reply| step_update(shared, lua, updating, reply));
    // One unit to read and one to write.
    ask(shared, 2.0, MemoryRequest::Get(key), then)
}

fn step_update(shared: &Rc<Shared>, lua: &Lua, mut updating: Updating, reply: MemoryResult) {
    let thread = updating.thread.clone();
    let kind = updating.key.map.kind;
    let current = match (reply, updating.writing.take()) {
        (Ok(MemoryReply::Got(current)), None) => current,
        (Ok(MemoryReply::Stored { version, .. }), Some(write)) => {
            let item = MemoryEntry {
                value: write.value,
                sort_key: write.sort_key,
                version,
            };
            return settle(shared, lua, thread, given(lua, kind, Some(&item)));
        }
        // The conflict holds what is there now: no need to read again.
        (Err(MemoryError::Conflict(current)), Some(_)) if updating.tries < TRIES => current,
        (Err(error), _) => return settle(shared, lua, thread, Err(failure(error))),
        (Ok(other), _) => return settle(shared, lua, thread, unexpected(&other)),
    };
    let write = (|| {
        let old = given(lua, kind, current.as_ref())?;
        let results = call_transform(shared, lua, &updating.transform, old)?;
        let result = |n: usize| results.get(n).unwrap_or(&LuaValue::Nil);
        if result(0).is_nil() {
            return Ok(None);
        }
        Ok(Some(MemoryWrite {
            value: stored(result(0))?,
            sort_key: match kind {
                MapKind::Sorted => sort_key(result(1))?,
                MapKind::Hash => None,
            },
            expires: updating.expires,
        }))
    })();
    let write = match write {
        Ok(Some(write)) => write,
        Ok(None) => return settle(shared, lua, thread, given(lua, kind, None)),
        Err(error) => return settle(shared, lua, thread, Err(error)),
    };
    let request = MemoryRequest::WriteIf {
        key: updating.key.clone(),
        expected: current.map(|item| item.version),
        write: write.clone(),
    };
    updating.writing = Some(write);
    updating.tries += 1;
    // The first write was paid for with the read.
    let cost = if updating.tries == 1 { 0.0 } else { 1.0 };
    let then: Then<MemoryResult> =
        Box::new(move |shared, lua, reply| step_update(shared, lua, updating, reply));
    if let Err(error) = ask(shared, cost, request, then) {
        settle(shared, lua, thread, Err(error));
    }
}

/// The items a listing found, counted against the request units.
fn listed(shared: &Shared, reply: MemoryResult) -> mlua::Result<Vec<(String, MemoryEntry)>> {
    match reply.map_err(failure)? {
        MemoryReply::Items(items) => {
            count_units(shared, items.len().saturating_sub(1));
            Ok(items)
        }
        other => unexpected(&other),
    }
}

fn row(lua: &Lua, key: &str, item: &MemoryEntry) -> mlua::Result<mlua::Table> {
    let row = lua.create_table()?;
    row.raw_set("key", key)?;
    row.raw_set("value", decoded(lua, &item.value)?)?;
    row.raw_set("sortKey", sort_key_value(lua, item.sort_key.as_ref())?)?;
    Ok(row)
}

fn get_range(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let map = map_name(shared, id)?;
    let ascending = match from_lua(args.get(1)) {
        Ok(Value::Nil) => return missing(1),
        Ok(Value::Enum(item)) if &*item.enum_name == "SortDirection" => item.value == 0,
        _ => return args.bad(1, "SortDirection"),
    };
    let limit = count_argument(args, 2, MOST_LISTED)?;
    let bound = |index: usize| -> mlua::Result<Bound> {
        match args.get(index) {
            LuaValue::Nil => Ok(Bound::default()),
            LuaValue::Table(table) => {
                let key = match table.get::<LuaValue>("key")? {
                    LuaValue::Nil => None,
                    LuaValue::String(key) => Some(checked_key("key", key.to_string_lossy())?),
                    _ => return invalid("a bound's key must be a string"),
                };
                let sort_key = sort_key(&table.get("sortKey")?)?;
                if key.is_none() && sort_key.is_none() {
                    return invalid("a bound has a key, a sortKey or both");
                }
                Ok(Bound { sort_key, key })
            }
            _ => invalid("a bound is a table with a key, a sortKey or both"),
        }
    };
    let range = Range {
        map,
        ascending,
        lower: bound(3)?,
        upper: bound(4)?,
        limit,
    };
    let then: Then<MemoryResult> = Box::new(move |shared, lua, reply| {
        let items = listed(shared, reply).and_then(|items| {
            let table = lua.create_table()?;
            for (key, item) in &items {
                table.raw_push(row(lua, key, item)?)?;
            }
            Ok(vec![LuaValue::Table(table)])
        });
        settle(shared, lua, thread, items);
    });
    ask(shared, 1.0, MemoryRequest::Range(range), then)
}

fn items_page(
    shared: &Rc<Shared>,
    thread: Thread,
    target: Target,
    mut range: Range,
) -> mlua::Result<()> {
    let size = range.limit as usize - 1;
    let request = MemoryRequest::Range(range.clone());
    let then: Then<MemoryResult> = Box::new(move |shared, lua, reply| {
        let page = (|| {
            let mut found = listed(shared, reply)?;
            let more = found.len() > size;
            found.truncate(size);
            let items = lua.create_table()?;
            for (key, item) in &found {
                items.raw_push(row(lua, key, item)?)?;
            }
            range.lower.key = found.pop().map(|(key, _)| key);
            Ok(Page {
                items,
                cursor: String::new(),
                next: more.then(|| {
                    Rc::new(move |shared: &Rc<Shared>, thread, target| {
                        items_page(shared, thread, target, range.clone())
                    }) as _
                }),
            })
        })();
        show(shared, lua, thread, target, page);
    });
    ask(shared, 1.0, request, then)
}

fn list_items(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let range = Range {
        map: map_name(shared, id)?,
        ascending: true,
        lower: Bound::default(),
        upper: Bound::default(),
        limit: count_argument(args, 1, MOST_LISTED)? + 1,
    };
    items_page(
        shared,
        thread,
        Target::New("MemoryStoreHashMapPages"),
        range,
    )
}

// ----- Queues -----

fn add(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (queue, _) = queue_name(shared, id)?;
    if args.get(1).is_nil() {
        return missing(1);
    }
    let priority = match args.get(3) {
        LuaValue::Nil => 0.0,
        _ => args.cast_number(3)?,
    };
    if !priority.is_finite() {
        return invalid("priority must be a finite number");
    }
    let request = MemoryRequest::Add {
        queue,
        value: stored(args.get(1))?,
        priority,
        expires: expiration(args, 2)?,
    };
    ask(shared, 1.0, request, when_done(thread))
}

fn read(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (queue, hidden_for) = queue_name(shared, id)?;
    let wait = match args.get(3) {
        LuaValue::Nil => -1.0,
        _ => args.cast_number(3)?,
    };
    if !(wait >= 0.0 || wait == -1.0) {
        return invalid("waitTimeout must be -1, 0 or a number of seconds");
    }
    shared.running.adopt(&thread);
    look(
        shared,
        Reading {
            queue,
            count: count_argument(args, 1, MOST_READ)?,
            all_or_nothing: matches!(args.get(2), LuaValue::Boolean(true)),
            hidden_for,
            until: (wait >= 0.0).then(|| now(shared) + wait),
            run: shared.run_of_thread(&thread),
            thread,
        },
    )
}

/// Reads a queue once. If there is nothing to take, the read is kept to look again.
fn look(shared: &Rc<Shared>, reading: Reading) -> mlua::Result<()> {
    let request = MemoryRequest::Read {
        queue: reading.queue.clone(),
        count: reading.count,
        all_or_nothing: reading.all_or_nothing,
        hidden_for: reading.hidden_for,
    };
    let then: Then<MemoryResult> = Box::new(move |shared, lua, reply| {
        let thread = reading.thread.clone();
        let (id, values) = match reply.map_err(failure) {
            Ok(MemoryReply::Read { id, values }) => (id, values),
            Ok(other) => return settle(shared, lua, thread, unexpected(&other)),
            Err(error) => return settle(shared, lua, thread, Err(error)),
        };
        if values.is_empty() {
            let again = now(shared) + READ_AGAIN;
            if reading.until.is_none_or(|until| again <= until) {
                let mut waiting = shared.stores.memory.reading.borrow_mut();
                waiting.push((again, reading));
                return;
            }
        }
        count_units(shared, values.len().saturating_sub(1));
        let items = (|| {
            let items = lua.create_table()?;
            for value in &values {
                items.raw_push(decoded(lua, value)?)?;
            }
            let id = match values.is_empty() {
                true => LuaValue::Nil,
                false => LuaValue::String(lua.create_string(id)?),
            };
            Ok(vec![LuaValue::Table(items), id])
        })();
        settle(shared, lua, thread, items);
    });
    ask(shared, 1.0, request, then)
}

fn finish(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (queue, _) = queue_name(shared, id)?;
    let id = args.cast_string(1)?;
    if placewright_roles::parse_read_id(&id).is_none() {
        return invalid("the id was not given by ReadAsync");
    }
    let request = MemoryRequest::Finish { queue, id };
    ask(shared, 1.0, request, when_done(thread))
}

fn queue_size(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (queue, _) = queue_name(shared, id)?;
    let request = MemoryRequest::QueueSize {
        queue,
        without_hidden: matches!(args.get(1), LuaValue::Boolean(true)),
    };
    ask(shared, 1.0, request, when_sized(thread))
}

// ----- Each step -----

/// Hands each reply to what waits for it, and looks again at the queues that had
/// nothing to read.
pub(super) fn step(shared: &Rc<Shared>, lua: &Lua, replies: Vec<(RequestId, MemoryResult)>) {
    let state = &shared.stores.memory;
    for (id, reply) in replies {
        let then = state.waiting.borrow_mut().remove(&id);
        if let Some(then) = then {
            then(shared, lua, reply);
        }
    }
    let now = now(shared);
    let due: Vec<Reading> = state
        .reading
        .borrow_mut()
        .extract_if(.., |(at, _)| *at <= now)
        .map(|(_, reading)| reading)
        .collect();
    for reading in due {
        if reading.run.is_some_and(|run| shared.is_stopped(run)) {
            continue;
        }
        let thread = reading.thread.clone();
        if let Err(error) = look(shared, reading) {
            settle(shared, lua, thread, Err(error));
        }
    }
}
