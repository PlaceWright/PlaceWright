//! `DataStoreService` and the data stores it gives.
//!
//! A request is counted against the budget of its type. Reads, writes and removals
//! that find it empty wait their turn, up to thirty of a kind; the rest are refused at
//! once. The design is in `.claude/docs/design/data-store.md`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_roles::{
    DataError, DataKey, DataReply, DataRequest, DataResult, Entry, RequestId, Version, Write,
};

use super::budget::{self, Bucket, Budgets};
use super::{call_later, call_transform, make_instance, notes, reachable, Then};
use crate::runtime::call::{fail, missing, number_of, or_fail, Args};
use crate::runtime::running::RunId;
use crate::runtime::services::{nothing, one, settle, Does, ServiceMethod};
use crate::runtime::signal::ConnectionRef;
use crate::runtime::{OutputLevel, Shared};
use crate::values::{from_lua, json, script_type_name};

pub(super) const SERVICE: &str = "DataStoreService";
const ANY: &str = "GlobalDataStore";
pub(super) const STANDARD: &str = "DataStore";
pub(super) const ORDERED: &str = "OrderedDataStore";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "GetDataStore", Does::Answers(get_data_store)),
    (SERVICE, "GetGlobalDataStore", Does::Answers(get_global)),
    (SERVICE, "GetOrderedDataStore", Does::Answers(get_ordered)),
    (
        SERVICE,
        "GetRequestBudgetForRequestType",
        Does::Answers(budget_left),
    ),
    (
        SERVICE,
        "SetRateLimitForRequestType",
        Does::Answers(set_rate),
    ),
    (ANY, "GetAsync", Does::Waits(get)),
    (ANY, "BatchGetAsync", Does::Waits(batch_get)),
    (ANY, "SetAsync", Does::Waits(set)),
    (ANY, "UpdateAsync", Does::Waits(update)),
    (ANY, "IncrementAsync", Does::Waits(increment)),
    (ANY, "RemoveAsync", Does::Waits(remove)),
    (ANY, "OnUpdate", Does::Answers(on_update)),
    (STANDARD, "GetVersionAsync", Does::Waits(get_version)),
    (
        STANDARD,
        "GetVersionAtTimeAsync",
        Does::Waits(get_version_at),
    ),
    (STANDARD, "RemoveVersionAsync", Does::Waits(remove_version)),
];

/// The most characters a store's name, its scope or a key may have.
const MOST_NAME: usize = 50;

/// The most bytes a value may take, encoded: 4 MB.
const MOST_VALUE: usize = 4_194_304;

/// The scope a store has when none is given.
const DEFAULT_SCOPE: &str = "global";

/// The name and scope of what `GetGlobalDataStore` gives. No store a script names can
/// have this name.
const GLOBAL_NAME: &str = "";
const GLOBAL_SCOPE: &str = "u";

/// Seconds a value read is given again without asking.
const CACHE_SECONDS: f64 = 4.0;

/// Seconds between the reads that look for changes other servers made.
const LOOK_SECONDS: f64 = 60.0;

/// The most requests that wait in each queue.
const QUEUE_ROOM: usize = 30;

/// Bytes of one key that may be read and written in a minute.
const READ_PER_MINUTE: f64 = 25.0 * 1024.0 * 1024.0;
const WRITE_PER_MINUTE: f64 = 4.0 * 1024.0 * 1024.0;

/// The most keys one batch may read.
const MOST_IN_BATCH: usize = 100;

/// Milliseconds past now a time asked about may be.
const TIME_AHEAD_MS: u64 = 10 * 60 * 1000;

/// The queues requests wait in.
const SETS: usize = 0;
const ORDERED_SETS: usize = 1;
const GETS: usize = 2;
pub(super) const ORDERED_GETS: usize = 3;

/// A store as it was asked for. One of these is always the same instance.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Opened {
    pub(super) ordered: bool,
    pub(super) name: String,
    /// `None` for one whose keys carry their scope.
    pub(super) scope: Option<String>,
}

/// One request that waits for its budget.
pub(super) struct Ask {
    pub(super) request: DataRequest,
    pub(super) uses: Vec<(usize, f64)>,
    /// Whether the key must have room to be written, as an update's must.
    pub(super) writes: bool,
    /// The queue it may wait in, or `None` if it is refused at once.
    pub(super) queue: Option<usize>,
    /// What refusing it says.
    pub(super) dropped: &'static str,
    pub(super) then: Then<DataResult>,
}

/// A function told when a key changes.
struct Watcher {
    connection: u64,
    key: DataKey,
    callback: Function,
    run: Option<RunId>,
    /// The version last told of; `None` before the first look, and in it for no value.
    seen: Option<Option<Version>>,
    look_at: f64,
}

/// How much of one key may still be read and written.
struct Flow {
    read: Bucket,
    write: Bucket,
}

/// A value read or written here, and when.
struct Cached {
    entry: Option<Entry>,
    at: f64,
}

/// What is to happen with an answer, with the key it is about.
type Waiting = (Option<DataKey>, Then<DataResult>);

/// The state of the data stores in one runtime.
#[derive(Default)]
pub(crate) struct DataState {
    opened: RefCell<HashMap<Opened, InstanceId>>,
    holders: RefCell<HashMap<InstanceId, Opened>>,
    waiting: RefCell<HashMap<RequestId, Waiting>>,
    budgets: RefCell<Option<Budgets>>,
    queues: RefCell<[VecDeque<Ask>; 4]>,
    flows: RefCell<HashMap<DataKey, Flow>>,
    cache: RefCell<HashMap<(InstanceId, DataKey), Cached>>,
    watchers: RefCell<Vec<Watcher>>,
    tidy_at: Cell<f64>,
}

fn now(shared: &Shared) -> f64 {
    shared.scheduler.borrow().time()
}

/// The budgets, brought up to date.
fn with_budgets<R>(shared: &Shared, f: impl FnOnce(&mut Budgets) -> R) -> R {
    let now = now(shared);
    let players = shared.player_count();
    let mut budgets = shared.stores.data.budgets.borrow_mut();
    let budgets = budgets.get_or_insert_with(|| Budgets::new(now));
    budgets.fill(players, now);
    f(budgets)
}

// ----- Asking -----

/// The key a request is about, if it is about one.
fn key_of(request: &DataRequest) -> Option<&DataKey> {
    match request {
        DataRequest::Get(key)
        | DataRequest::Set(key, _)
        | DataRequest::Remove { key, .. }
        | DataRequest::WriteIf { key, .. }
        | DataRequest::GetVersion { key, .. }
        | DataRequest::GetVersionAt { key, .. }
        | DataRequest::RemoveVersion { key, .. } => Some(key),
        DataRequest::ListVersions(list) => Some(&list.key),
        DataRequest::ListKeys(_) | DataRequest::ListStores(_) | DataRequest::Sorted(_) => None,
    }
}

/// A size as it is counted: in whole kilobytes.
fn counted(bytes: usize) -> f64 {
    bytes.div_ceil(1024) as f64 * 1024.0
}

/// The key's flow, brought up to date.
fn flow<'a>(flows: &'a mut HashMap<DataKey, Flow>, key: &DataKey, now: f64) -> &'a mut Flow {
    let flow = flows.entry(key.clone()).or_insert_with(|| Flow {
        read: Bucket::new(READ_PER_MINUTE, now),
        write: Bucket::new(WRITE_PER_MINUTE, now),
    });
    flow.read.fill(READ_PER_MINUTE, now);
    flow.write.fill(WRITE_PER_MINUTE, now);
    flow
}

/// Whether the key has room for the request now.
fn has_room(flows: &mut HashMap<DataKey, Flow>, ask: &Ask, now: f64) -> bool {
    let Some(key) = key_of(&ask.request) else {
        return true;
    };
    let flow = flow(flows, key, now);
    match &ask.request {
        DataRequest::Set(_, write) => flow.write.left >= counted(write.value.len()),
        DataRequest::Remove { .. } => true,
        _ => flow.read.left > 0.0 && (!ask.writes || flow.write.left > 0.0),
    }
}

/// Counts bytes read or written against their key. A read is counted once its size is
/// known, so what is left may be less than nothing.
fn count_bytes(shared: &Shared, key: &DataKey, bytes: usize, written: bool) {
    let mut flows = shared.stores.data.flows.borrow_mut();
    let flow = flow(&mut flows, key, now(shared));
    let bucket = if written {
        &mut flow.write
    } else {
        &mut flow.read
    };
    bucket.left -= counted(bytes);
}

/// Hands a request over, and keeps what is to happen with the reply.
fn send(shared: &Rc<Shared>, request: DataRequest, then: Then<DataResult>) {
    let key = key_of(&request).cloned();
    match &request {
        DataRequest::Set(key, write) | DataRequest::WriteIf { key, write, .. } => {
            count_bytes(shared, key, write.value.len(), true);
        }
        _ => {}
    }
    match shared.stores.ask_data(request) {
        Ok(id) => {
            let mut waiting = shared.stores.data.waiting.borrow_mut();
            waiting.insert(id, (key, then));
        }
        Err(why) => {
            if let Some(lua) = shared.lua.try_upgrade() {
                then(shared, &lua, Err(DataError::Failed(why)));
            }
        }
    }
}

/// Makes a request, now or when its budget and its key have room for it.
pub(super) fn ask(shared: &Rc<Shared>, ask: Ask) -> mlua::Result<()> {
    let Some(queue) = ask.queue else {
        if !with_budgets(shared, |budgets| budgets.take(&ask.uses)) {
            return fail(ask.dropped);
        }
        send(shared, ask.request, ask.then);
        return Ok(());
    };
    let dropped = ask.dropped;
    let key = key_of(&ask.request).map(|key| key.key.clone());
    shared.stores.data.queues.borrow_mut()[queue].push_back(ask);
    let before = shared.stores.data.queues.borrow()[queue].len();
    let last_went = serve_queues(shared, Some(queue));
    if last_went {
        return Ok(());
    }
    let mut queues = shared.stores.data.queues.borrow_mut();
    if before > QUEUE_ROOM && queues[queue].len() > QUEUE_ROOM {
        queues[queue].pop_back();
        return fail(dropped);
    }
    drop(queues);
    shared.emit(
        OutputLevel::Warn,
        &format!(
            "DataStore request was added to queue. If request queue fills, further requests \
             will be dropped. Try sending fewer requests. Key = {}",
            key.unwrap_or_default()
        ),
    );
    Ok(())
}

/// Sends what waits and now has room, oldest first. A request does not pass an earlier
/// one of the same key. Returns whether the last of the queue `asked` went.
fn serve_queues(shared: &Rc<Shared>, asked: Option<usize>) -> bool {
    let data = &shared.stores.data;
    if data.queues.borrow().iter().all(VecDeque::is_empty) {
        return false;
    }
    let now = now(shared);
    let mut ready = Vec::new();
    let mut last_went = false;
    with_budgets(shared, |budgets| {
        let mut flows = data.flows.borrow_mut();
        let mut queues = data.queues.borrow_mut();
        for (number, queue) in queues.iter_mut().enumerate() {
            let mut held: HashSet<DataKey> = HashSet::new();
            let mut kept = VecDeque::new();
            while let Some(ask) = queue.pop_front() {
                let key = key_of(&ask.request);
                let goes = !key.is_some_and(|key| held.contains(key))
                    && has_room(&mut flows, &ask, now)
                    && budgets.take(&ask.uses);
                if asked == Some(number) {
                    last_went = goes;
                }
                if goes {
                    ready.push(ask);
                } else {
                    held.extend(key.cloned());
                    kept.push_back(ask);
                }
            }
            *queue = kept;
        }
    });
    for ask in ready {
        send(shared, ask.request, ask.then);
    }
    last_went
}

// ----- Arguments -----

/// A store's name or scope, in the words Roblox uses.
fn checked_name(what: &str, text: String) -> mlua::Result<String> {
    if text.is_empty() {
        return fail(format!("{what} can't be empty string"));
    }
    if text.chars().count() > MOST_NAME {
        return fail(format!("{what} is too long"));
    }
    Ok(text)
}

fn checked_key(key: &str) -> mlua::Result<()> {
    if key.is_empty() {
        return fail("101: Key name can't be empty.");
    }
    if key.chars().count() > MOST_NAME {
        return fail(format!(
            "102: Key name exceeds the {MOST_NAME} character limit."
        ));
    }
    Ok(())
}

pub(super) fn opened(shared: &Shared, id: InstanceId) -> mlua::Result<Opened> {
    let opened = shared.stores.data.holders.borrow().get(&id).cloned();
    opened.map_or_else(
        || fail("this data store was not given by DataStoreService"),
        Ok,
    )
}

/// The key a script names in a store.
fn named_key(shared: &Shared, store: &Opened, key: &str) -> mlua::Result<DataKey> {
    let (scope, key) = match &store.scope {
        Some(scope) => (scope.as_str(), key),
        None => match key.split_once('/') {
            Some((scope, key)) if !scope.is_empty() => (scope, key),
            _ => {
                return fail(
                    "a key of a data store opened with AllScopes is its scope and its name, \
                     as in scope/key",
                )
            }
        },
    };
    checked_key(key)?;
    let key = DataKey::new(shared.stores.game(), &*store.name, scope, key);
    Ok(if store.ordered { key.ordered() } else { key })
}

/// The store a method was called on and the key that is its first argument.
pub(super) fn store_and_key(
    shared: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<(Opened, DataKey)> {
    let store = opened(shared, id)?;
    let key = named_key(shared, &store, &args.cast_string(1)?)?;
    Ok((store, key))
}

pub(super) fn whole(value: &LuaValue) -> Option<i64> {
    let n = number_of(value)?;
    (n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_992.0).then_some(n as i64)
}

/// A value as it is kept, with its place in an ordered store. `returned` says that an
/// update's function gave it.
fn stored(
    store: &Opened,
    value: &LuaValue,
    returned: bool,
) -> mlua::Result<(Vec<u8>, Option<i64>)> {
    let refuse = |kind: &str| {
        fail(match returned {
            true => format!("103: Can't allow {kind} in DataStore."),
            false => format!("104: Can't store {kind} in DataStore."),
        })
    };
    if store.ordered {
        return match whole(value) {
            Some(n) => Ok((n.to_string().into_bytes(), Some(n))),
            None => refuse(&match number_of(value) {
                Some(n) => n.to_string(),
                None => script_type_name(value),
            }),
        };
    }
    let text = match json::encode_strict(value) {
        Ok(text) => text,
        Err(json::Refused::Type(kind)) => return refuse(&kind),
        Err(json::Refused::Why(why)) => {
            return fail(format!("104: Can't store this value in DataStore: {why}."))
        }
    };
    if text.len() > MOST_VALUE {
        return fail("105: Serialized value exceeds 4MB limit.");
    }
    Ok((text.into_bytes(), None))
}

// ----- Opening a store -----

fn open(shared: &Shared, lua: &Lua, store: Opened, shown: &str) -> mlua::Result<MultiValue> {
    let data = &shared.stores.data;
    let known = data.opened.borrow().get(&store).copied();
    let id = match known {
        Some(id) => id,
        None => {
            let class = if store.ordered { ORDERED } else { STANDARD };
            let id = make_instance(shared, class, shown)?;
            data.holders.borrow_mut().insert(id, store.clone());
            data.opened.borrow_mut().insert(store, id);
            id
        }
    };
    one(lua, shared.instance(lua, id)?)
}

fn scope_argument(args: &Args) -> mlua::Result<String> {
    match args.get(2) {
        LuaValue::Nil => Ok(DEFAULT_SCOPE.to_owned()),
        _ => args.cast_string(2),
    }
}

fn get_data_store(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    reachable(shared, SERVICE)?;
    let name = checked_name("DataStore name", args.cast_string(1)?)?;
    let scope = scope_argument(args)?;
    let all = match args.optional_instance(3)? {
        Some(options) => {
            let model = shared.model.borrow();
            if model.is_a(options, "DataStoreOptions") != Ok(true) {
                return args.bad(3, "DataStoreOptions");
            }
            model.read(options).flag("AllScopes", false)
        }
        None => false,
    };
    let scope = match all {
        true if scope.is_empty() => None,
        true => return fail("DataStore scope should be an empty string allScopes is set to true"),
        false => Some(checked_name("DataStore scope", scope)?),
    };
    let store = Opened {
        ordered: false,
        name: name.clone(),
        scope,
    };
    open(shared, lua, store, &name)
}

fn get_ordered(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    reachable(shared, SERVICE)?;
    let name = checked_name("DataStore name", args.cast_string(1)?)?;
    let scope = checked_name("DataStore scope", scope_argument(args)?)?;
    let store = Opened {
        ordered: true,
        name: name.clone(),
        scope: Some(scope),
    };
    open(shared, lua, store, &name)
}

fn get_global(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    reachable(shared, SERVICE)?;
    let store = Opened {
        ordered: false,
        name: GLOBAL_NAME.to_owned(),
        scope: Some(GLOBAL_SCOPE.to_owned()),
    };
    open(shared, lua, store, ANY)
}

// ----- Budgets -----

/// The type of request an argument names, and its name as a script writes it.
fn request_type(shared: &Shared, args: &Args) -> mlua::Result<(usize, String)> {
    let given = args.get(1);
    let model = shared.model.borrow();
    let classes = model.class_db();
    let item = match from_lua(given) {
        Ok(Value::Nil) => return missing(1),
        Ok(Value::Enum(item)) if &*item.enum_name == "DataStoreRequestType" => {
            classes.enum_item("DataStoreRequestType", item.value)
        }
        Ok(Value::Number(n)) if n.fract() == 0.0 && (0.0..1000.0).contains(&n) => {
            classes.enum_item("DataStoreRequestType", n as u32)
        }
        Ok(Value::String(name)) => classes.enum_item("DataStoreRequestType", &*name),
        _ => None,
    };
    match item {
        Some(item) if (item.value as usize) <= budget::ORDERED_REMOVE => Ok((
            item.value as usize,
            format!("DataStoreRequestType.{}", item.name),
        )),
        _ => args.bad(1, "DataStoreRequestType"),
    }
}

fn budget_left(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (kind, _) = request_type(shared, args)?;
    if shared.players.borrow().follows() {
        return one(lua, 0);
    }
    one(lua, with_budgets(shared, |budgets| budgets.left(kind)))
}

fn set_rate(_: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    reachable(shared, SERVICE)?;
    let (kind, name) = request_type(shared, args)?;
    let (server, each) = (args.cast_number(2)?, args.cast_number(3)?);
    or_fail(with_budgets(shared, |budgets| {
        budgets.set_rate(kind, &name, server, each)
    }))?;
    nothing()
}

// ----- Reading and writing one key -----

pub(super) fn failure(error: DataError) -> mlua::Error {
    mlua::Error::RuntimeError(match error {
        DataError::Conflict(_) => "the data store's key was written by someone else".to_owned(),
        DataError::Failed(why) => format!("the data store failed: {why}"),
        other => format!("the data store failed: {other}"),
    })
}

pub(super) fn unexpected<T>(reply: &DataReply) -> mlua::Result<T> {
    fail(format!(
        "the data store gave an answer that was not asked for: {reply:?}"
    ))
}

fn decoded(lua: &Lua, bytes: &[u8]) -> mlua::Result<LuaValue> {
    match json::decode(lua, bytes)? {
        Some(value) => Ok(value),
        None => fail("501: Can't parse response because data might be corrupted."),
    }
}

/// The entry a read or a removal found.
fn found(reply: DataResult) -> mlua::Result<Option<Entry>> {
    match reply.map_err(failure)? {
        DataReply::Got(entry) | DataReply::Removed(entry) => Ok(entry),
        other => unexpected(&other),
    }
}

/// An entry as a script gets it: its value, and the key info a standard store has.
fn given(
    shared: &Shared,
    lua: &Lua,
    ordered: bool,
    entry: Option<&Entry>,
) -> mlua::Result<Vec<LuaValue>> {
    let Some(entry) = entry else {
        return Ok(vec![LuaValue::Nil, LuaValue::Nil]);
    };
    let info = match ordered {
        true => LuaValue::Nil,
        false => notes::key_info(shared, lua, entry)?,
    };
    Ok(vec![decoded(lua, &entry.value)?, info])
}

/// Keeps what a key holds for the reads of the next seconds.
fn remember(shared: &Shared, holder: InstanceId, key: &DataKey, entry: Option<Entry>) {
    let at = now(shared);
    let mut cache = shared.stores.data.cache.borrow_mut();
    cache.insert((holder, key.clone()), Cached { entry, at });
}

fn read_uses(ordered: bool) -> usize {
    match ordered {
        true => budget::ORDERED_READ,
        false => budget::STANDARD_READ,
    }
}

fn write_uses(ordered: bool) -> usize {
    match ordered {
        true => budget::ORDERED_WRITE,
        false => budget::STANDARD_WRITE,
    }
}

fn get(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (store, key) = store_and_key(shared, id, args)?;
    let cached = match args.optional_instance(2)? {
        Some(options) => {
            let model = shared.model.borrow();
            if model.is_a(options, "DataStoreGetOptions") != Ok(true) {
                return args.bad(2, "DataStoreGetOptions");
            }
            model.read(options).flag("UseCache", true)
        }
        None => true,
    };
    if cached {
        let now = now(shared);
        let cache = shared.stores.data.cache.borrow();
        let fresh = cache
            .get(&(id, key.clone()))
            .filter(|cached| now - cached.at < CACHE_SECONDS)
            .map(|cached| cached.entry.clone());
        drop(cache);
        if let Some(entry) = fresh {
            let values = given(shared, lua, store.ordered, entry.as_ref());
            settle(shared, lua, thread, values);
            return Ok(());
        }
    }
    let ordered = store.ordered;
    let request = DataRequest::Get(key.clone());
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let values = found(reply).and_then(|entry| {
            let values = given(shared, lua, ordered, entry.as_ref());
            remember(shared, id, &key, entry);
            values
        });
        settle(shared, lua, thread, values);
    });
    ask(
        shared,
        Ask {
            request,
            uses: vec![(read_uses(ordered), 1.0)],
            writes: false,
            queue: Some(if ordered { ORDERED_GETS } else { GETS }),
            dropped: "301: GetAsync request dropped. Request was throttled but queue was full.",
            then,
        },
    )
}

fn batch_get(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let store = opened(shared, id)?;
    if !store.ordered {
        return fail("BatchGetAsync is only supported on OrderedDataStore");
    }
    let LuaValue::Table(list) = args.get(1) else {
        return args.bad(1, "Array");
    };
    let mut keys = Vec::new();
    for key in list.sequence_values::<LuaValue>() {
        let LuaValue::String(key) = key? else {
            return args.bad(1, "Array of strings");
        };
        let name = key.to_string_lossy();
        let key = named_key(shared, &store, &name)?;
        if !keys.iter().any(|(known, _)| *known == name) {
            keys.push((name, key));
        }
    }
    if keys.is_empty() || keys.len() > MOST_IN_BATCH {
        return fail(format!(
            "BatchGetAsync takes 1 to {MOST_IN_BATCH} keys, not {}",
            keys.len()
        ));
    }
    let uses = [(budget::ORDERED_READ, keys.len() as f64)];
    if !with_budgets(shared, |budgets| budgets.take(&uses)) {
        return fail("BatchGetAsync request dropped. Request was throttled.");
    }
    // One reply for each key; the last of them resumes the thread.
    let result = lua.create_table()?;
    let left = Rc::new(Cell::new(keys.len()));
    let failed = Rc::new(RefCell::new(None));
    for (name, key) in keys {
        let (result, left, failed) = (result.clone(), Rc::clone(&left), Rc::clone(&failed));
        let thread = thread.clone();
        let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
            let added = found(reply).and_then(|entry| {
                let Some(entry) = entry else { return Ok(()) };
                let row = lua.create_table()?;
                row.raw_set("value", decoded(lua, &entry.value)?)?;
                result.raw_set(name, row)
            });
            if let Err(error) = added {
                failed.borrow_mut().get_or_insert(error);
            }
            left.set(left.get() - 1);
            if left.get() == 0 {
                let outcome = match failed.take() {
                    Some(error) => Err(error),
                    None => Ok(vec![LuaValue::Table(result)]),
                };
                settle(shared, lua, thread, outcome);
            }
        });
        send(shared, DataRequest::Get(key), then);
    }
    Ok(())
}

fn set(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (store, key) = store_and_key(shared, id, args)?;
    if args.get(2).is_nil() {
        return missing(2);
    }
    let (value, rank) = stored(&store, args.get(2), false)?;
    let mut write = Write {
        value,
        rank,
        now_ms: shared.stores.unix_ms(),
        ..Write::default()
    };
    if !store.ordered {
        write.user_ids = notes::user_ids(args.get(3))?;
        write.metadata = notes::options(shared, args, 4)?.checked()?;
    }
    let request = DataRequest::Set(key.clone(), write.clone());
    let ordered = store.ordered;
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let version = match reply.map_err(failure) {
            Ok(DataReply::Stored(version, info)) => {
                let entry = Entry {
                    value: write.value,
                    version,
                    info,
                };
                written(shared, lua, id, &key, Some(entry));
                match ordered {
                    true => Ok(LuaValue::Nil),
                    false => lua
                        .create_string(version.0.to_string())
                        .map(LuaValue::String),
                }
            }
            Ok(other) => unexpected(&other),
            Err(error) => Err(error),
        };
        settle(shared, lua, thread, version.map(|version| vec![version]));
    });
    ask(
        shared,
        Ask {
            request,
            uses: vec![(write_uses(ordered), 1.0)],
            writes: true,
            queue: Some(if ordered { ORDERED_SETS } else { SETS }),
            dropped: "302: SetAsync request dropped. Request was throttled but queue was full.",
            then,
        },
    )
}

fn remove(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (store, key) = store_and_key(shared, id, args)?;
    let request = DataRequest::Remove {
        key: key.clone(),
        now_ms: shared.stores.unix_ms(),
    };
    let ordered = store.ordered;
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let values = found(reply).and_then(|entry| {
            written(shared, lua, id, &key, None);
            given(shared, lua, ordered, entry.as_ref())
        });
        settle(shared, lua, thread, values);
    });
    let (kind, queue) = match ordered {
        true => (budget::ORDERED_REMOVE, ORDERED_SETS),
        false => (budget::STANDARD_REMOVE, SETS),
    };
    ask(
        shared,
        Ask {
            request,
            uses: vec![(kind, 1.0)],
            writes: false,
            queue: Some(queue),
            dropped: "306: RemoveAsync request dropped. Request was throttled but queue was full.",
            then,
        },
    )
}

/// How an update makes the new value from the old.
enum Change {
    /// A script's function: it returns the value, the user ids and the metadata, or
    /// nil to leave the key as it is.
    Transform(Function),
    /// Adds a whole number to a whole number, or to nothing.
    Increment {
        delta: i64,
        user_ids: Vec<i64>,
        metadata: Option<Vec<u8>>,
    },
}

/// An update under way.
struct Updating {
    holder: InstanceId,
    store: Opened,
    key: DataKey,
    change: Change,
    thread: Thread,
    /// The checked write waited on; `None` while the read is.
    writing: Option<Write>,
}

fn start_update(
    shared: &Rc<Shared>,
    updating: Updating,
    dropped: &'static str,
) -> mlua::Result<()> {
    let ordered = updating.store.ordered;
    ask(
        shared,
        Ask {
            request: DataRequest::Get(updating.key.clone()),
            uses: vec![(read_uses(ordered), 1.0), (write_uses(ordered), 1.0)],
            writes: true,
            queue: Some(if ordered { ORDERED_SETS } else { SETS }),
            dropped,
            then: Box::new(move |shared, lua, reply| step_update(shared, lua, updating, reply)),
        },
    )
}

fn update(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (store, key) = store_and_key(shared, id, args)?;
    let updating = Updating {
        holder: id,
        store,
        key,
        change: Change::Transform(args.function(2)?),
        thread,
        writing: None,
    };
    start_update(
        shared,
        updating,
        "304: UpdateAsync request dropped. Request was throttled but queue was full.",
    )
}

fn increment(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (store, key) = store_and_key(shared, id, args)?;
    let delta = match args.get(2) {
        LuaValue::Nil => 1,
        given => match whole(given) {
            Some(delta) => delta,
            None => return fail("IncrementAsync's delta must be an integer"),
        },
    };
    let (user_ids, metadata) = match store.ordered {
        true => (Vec::new(), None),
        false => (
            notes::user_ids(args.get(3))?,
            notes::options(shared, args, 4)?.checked()?,
        ),
    };
    let updating = Updating {
        holder: id,
        store,
        key,
        change: Change::Increment {
            delta,
            user_ids,
            metadata,
        },
        thread,
        writing: None,
    };
    start_update(
        shared,
        updating,
        "303: IncrementAsync request dropped. Request was throttled but queue was full.",
    )
}

/// What to write in place of what the key holds, or `None` to leave it.
fn changed(
    shared: &Rc<Shared>,
    lua: &Lua,
    updating: &Updating,
    current: Option<&Entry>,
) -> mlua::Result<Option<Write>> {
    let now_ms = shared.stores.unix_ms();
    match &updating.change {
        Change::Increment {
            delta,
            user_ids,
            metadata,
        } => {
            let old = match current {
                None => Some(0),
                Some(entry) => whole(&decoded(lua, &entry.value)?),
            };
            let Some(old) = old else {
                return fail(
                    "the value under the key is not an integer, so it cannot be incremented",
                );
            };
            let sum = LuaValue::Number((old + delta) as f64);
            let (value, rank) = stored(&updating.store, &sum, false)?;
            Ok(Some(Write {
                value,
                rank,
                user_ids: user_ids.clone(),
                metadata: metadata.clone(),
                now_ms,
            }))
        }
        Change::Transform(function) => {
            let args = given(shared, lua, updating.store.ordered, current)?;
            let results = call_transform(shared, lua, function, args)?;
            let result = |n: usize| results.get(n).unwrap_or(&LuaValue::Nil);
            if result(0).is_nil() {
                return Ok(None);
            }
            let (value, rank) = stored(&updating.store, result(0), true)?;
            let mut write = Write {
                value,
                rank,
                now_ms,
                ..Write::default()
            };
            if !updating.store.ordered {
                write.user_ids = notes::user_ids(result(1))?;
                write.metadata = notes::returned(result(2))?.checked()?;
            }
            Ok(Some(write))
        }
    }
}

fn step_update(shared: &Rc<Shared>, lua: &Lua, mut updating: Updating, reply: DataResult) {
    let thread = updating.thread.clone();
    let current = match (reply, updating.writing.take()) {
        (Ok(DataReply::Got(current)), None) => current,
        (Ok(DataReply::Stored(version, info)), Some(write)) => {
            let entry = Entry {
                value: write.value,
                version,
                info,
            };
            let values = given(shared, lua, updating.store.ordered, Some(&entry));
            let only_value = matches!(updating.change, Change::Increment { .. });
            written(shared, lua, updating.holder, &updating.key, Some(entry));
            let values = values.map(|mut values| {
                values.truncate(if only_value { 1 } else { 2 });
                values
            });
            return settle(shared, lua, thread, values);
        }
        // The conflict holds what is there now: no need to read again.
        (Err(DataError::Conflict(current)), Some(_)) => current,
        (Err(error), _) => return settle(shared, lua, thread, Err(failure(error))),
        (Ok(other), _) => return settle(shared, lua, thread, unexpected(&other)),
    };
    let write = match changed(shared, lua, &updating, current.as_ref()) {
        Ok(Some(write)) => write,
        Ok(None) => return settle(shared, lua, thread, Ok(vec![LuaValue::Nil, LuaValue::Nil])),
        Err(error) => return settle(shared, lua, thread, Err(error)),
    };
    let request = DataRequest::WriteIf {
        key: updating.key.clone(),
        expected: current.map(|entry| entry.version),
        write: write.clone(),
    };
    updating.writing = Some(write);
    send(
        shared,
        request,
        Box::new(move |shared, lua, reply| step_update(shared, lua, updating, reply)),
    );
}

// ----- Changes -----

fn on_update(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (_, key) = store_and_key(shared, id, args)?;
    let callback = args.function(2)?;
    let connection = shared.stores.new_connection();
    let watcher = Watcher {
        connection,
        key,
        run: shared.running.of_function(&callback),
        callback,
        seen: None,
        look_at: now(shared),
    };
    shared.stores.data.watchers.borrow_mut().push(watcher);
    one(
        lua,
        lua.create_userdata(ConnectionRef::Subscription(connection))?,
    )
}

/// Disconnects what [`on_update`] gave.
pub(super) fn unwatch(shared: &Shared, connection: u64) {
    let mut watchers = shared.stores.data.watchers.borrow_mut();
    watchers.retain(|watcher| watcher.connection != connection);
}

pub(super) fn watches(shared: &Shared, connection: u64) -> bool {
    let watchers = shared.stores.data.watchers.borrow();
    watchers
        .iter()
        .any(|watcher| watcher.connection == connection)
}

/// A key was written here: what is there now is what the next reads give, and its
/// watchers are told.
fn written(shared: &Shared, lua: &Lua, holder: InstanceId, key: &DataKey, entry: Option<Entry>) {
    tell(shared, lua, key, entry.as_ref());
    remember(shared, holder, key, entry);
}

/// Tells the watchers of a key what it holds, if they were not told already.
fn tell(shared: &Shared, lua: &Lua, key: &DataKey, entry: Option<&Entry>) {
    let version = entry.map(|entry| entry.version);
    let mut calls = Vec::new();
    for watcher in shared.stores.data.watchers.borrow_mut().iter_mut() {
        if watcher.key != *key || watcher.seen == Some(version) {
            continue;
        }
        // The first look only says what was there already.
        let looked = watcher.seen.replace(version).is_some();
        if looked {
            calls.push((watcher.run, watcher.callback.clone()));
        }
    }
    for (run, callback) in calls {
        let value = match entry {
            Some(entry) => decoded(lua, &entry.value),
            None => Ok(LuaValue::Nil),
        };
        match value {
            Ok(value) => call_later(shared, lua, run, &callback, vec![value]),
            Err(error) => shared.report(&error),
        }
    }
}

/// Reads the watched keys that have not been looked at for a minute.
fn look(shared: &Rc<Shared>) {
    let now = now(shared);
    let mut keys = Vec::new();
    {
        let mut watchers = shared.stores.data.watchers.borrow_mut();
        watchers.retain(|watcher| !watcher.run.is_some_and(|run| shared.is_stopped(run)));
        for watcher in watchers.iter_mut() {
            if now >= watcher.look_at {
                watcher.look_at = now + LOOK_SECONDS;
                keys.push(watcher.key.clone());
            }
        }
    }
    for key in keys {
        if with_budgets(shared, |budgets| budgets.take(&[(budget::ON_UPDATE, 1.0)])) {
            let request = DataRequest::Get(key.clone());
            let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
                // A look that failed is made again in a minute.
                if let Ok(entry) = found(reply) {
                    tell(shared, lua, &key, entry.as_ref());
                }
            });
            send(shared, request, then);
        }
    }
}

// ----- Versions -----

/// The version an argument names.
fn version_argument(args: &Args, index: usize) -> mlua::Result<Version> {
    let text = args.cast_string(index)?;
    match text.parse() {
        Ok(version) => Ok(Version(version)),
        Err(_) => fail(format!("\"{text}\" is not a version of a key")),
    }
}

/// Asks for one version and gives it as a read does.
fn ask_version(
    shared: &Rc<Shared>,
    request: DataRequest,
    dropped: &'static str,
    thread: Thread,
) -> mlua::Result<()> {
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let values = found(reply).and_then(|entry| given(shared, lua, false, entry.as_ref()));
        settle(shared, lua, thread, values);
    });
    ask(
        shared,
        Ask {
            request,
            uses: vec![(budget::STANDARD_READ, 1.0)],
            writes: false,
            queue: None,
            dropped,
            then,
        },
    )?;
    with_budgets(shared, |budgets| budgets.count(budget::GET_VERSION));
    Ok(())
}

fn get_version(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (_, key) = store_and_key(shared, id, args)?;
    let request = DataRequest::GetVersion {
        key,
        version: version_argument(args, 2)?,
        now_ms: shared.stores.unix_ms(),
    };
    let dropped = "GetVersionAsync request dropped. Request was throttled.";
    ask_version(shared, request, dropped, thread)
}

fn get_version_at(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (_, key) = store_and_key(shared, id, args)?;
    let at = args.cast_number(2)?;
    let now_ms = shared.stores.unix_ms();
    if !(at > 0.0 && at <= (now_ms + TIME_AHEAD_MS) as f64) {
        return fail("Timestamp must be positive and not more than ten minutes in the future.");
    }
    let request = DataRequest::GetVersionAt {
        key,
        at_ms: at as u64,
        now_ms,
    };
    let dropped = "GetVersionAtTimeAsync request dropped. Request was throttled.";
    ask_version(shared, request, dropped, thread)
}

fn remove_version(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (_, key) = store_and_key(shared, id, args)?;
    let request = DataRequest::RemoveVersion {
        key: key.clone(),
        version: version_argument(args, 2)?,
    };
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        // It may have been the latest, which the next read is to find gone.
        shared.stores.data.cache.borrow_mut().remove(&(id, key));
        let done = reply.map_err(failure).map(|_| Vec::new());
        settle(shared, lua, thread, done);
    });
    ask(
        shared,
        Ask {
            request,
            uses: vec![(budget::REMOVE_VERSION, 1.0)],
            writes: false,
            queue: None,
            dropped: "RemoveVersionAsync request dropped. Request was throttled.",
            then,
        },
    )
}

// ----- Each step -----

/// Hands each reply to what waits for it, sends what had to wait and looks for the
/// changes other servers made.
pub(super) fn step(shared: &Rc<Shared>, lua: &Lua, replies: Vec<(RequestId, DataResult)>) {
    let data = &shared.stores.data;
    for (id, reply) in replies {
        let waiting = data.waiting.borrow_mut().remove(&id);
        let Some((key, then)) = waiting else { continue };
        let read = match &reply {
            Ok(DataReply::Got(Some(entry))) => Some(entry.value.len()),
            _ => None,
        };
        if let (Some(key), Some(bytes)) = (key, read) {
            count_bytes(shared, &key, bytes, false);
        }
        then(shared, lua, reply);
    }
    serve_queues(shared, None);
    if !data.watchers.borrow().is_empty() {
        look(shared);
    }
    let now = now(shared);
    if now >= data.tidy_at.get() {
        data.tidy_at.set(now + CACHE_SECONDS);
        data.cache
            .borrow_mut()
            .retain(|_, cached| now - cached.at < CACHE_SECONDS);
        data.flows.borrow_mut().retain(|_, flow| {
            flow.read.fill(READ_PER_MINUTE, now);
            flow.write.fill(WRITE_PER_MINUTE, now);
            flow.read.left < READ_PER_MINUTE || flow.write.left < WRITE_PER_MINUTE
        });
    }
}
