//! `ContentProvider`: assets fetched ahead of need, and how far each has come. The host
//! fetches them, and says how far with every asset it loads for whatever reason.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::value::asset::is_reference;
use placewright_core::{DataModel, InstanceId, Signal, Value};

use crate::runtime::call::{cannot_cast, fail, instance_of, missing, number_of, Args};
use crate::runtime::running::RunId;
use crate::runtime::services::{nothing, one, settle, Does, ServiceMethod};
use crate::runtime::signal::{fire, SignalRef};
use crate::runtime::Shared;
use crate::stores::call_later;
use crate::values::from_lua;

const SERVICE: &str = "ContentProvider";
const FAILED: &str = "AssetFetchFailed";

pub(super) const SIGNALS: (&str, &[&str]) = (SERVICE, &[FAILED]);

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "PreloadAsync", Does::Waits(preload)),
    (SERVICE, "Preload", Does::Answers(preload_one)),
    (SERVICE, "GetAssetFetchStatus", Does::Answers(status)),
    (
        SERVICE,
        "GetAssetFetchStatusChangedSignal",
        Does::Answers(status_changed),
    ),
    (SERVICE, "ListEncryptedAssets", Does::Answers(list_keys)),
    (SERVICE, "RegisterEncryptedAsset", Does::Answers(add_key)),
    (
        SERVICE,
        "RegisterSessionEncryptedAsset",
        Does::Answers(add_key),
    ),
    (SERVICE, "UnregisterEncryptedAsset", Does::Answers(drop_key)),
    (
        SERVICE,
        "RegisterDefaultEncryptionKey",
        Does::Answers(default_key),
    ),
    (
        SERVICE,
        "RegisterDefaultSessionKey",
        Does::Answers(default_key),
    ),
    (
        SERVICE,
        "UnregisterDefaultEncryptionKey",
        Does::Answers(|_, _, _, _| nothing()),
    ),
];

/// The numbers of `Enum.AssetFetchStatus`.
const SUCCESS: u32 = 0;
const FAILURE: u32 = 1;
const NONE: u32 = 2;
const LOADING: u32 = 3;

/// The classes whose images are made into others, which a preload does not fetch, as the
/// documentation says.
const LEFT_OUT: [&str; 2] = ["SurfaceAppearance", "MaterialVariant"];

/// One `PreloadAsync` under way.
struct Batch {
    thread: Thread,
    left: HashSet<String>,
    callback: Option<Function>,
    run: Option<RunId>,
}

#[derive(Default)]
pub(super) struct ContentState {
    /// Whether the host says how far each asset has come.
    fed: Cell<bool>,
    wanted: RefCell<Vec<String>>,
    states: RefCell<HashMap<String, u32>>,
    batches: RefCell<Vec<Batch>>,
    /// The assets that ended since the last step, in order.
    ended: RefCell<VecDeque<(String, u32)>>,
    /// The assets a script registered a key for.
    keys: RefCell<Vec<String>>,
}

pub(crate) fn fed(shared: &Shared) {
    shared.services.content.fed.set(true);
}

pub(crate) fn take_wanted(shared: &Shared) -> Vec<String> {
    std::mem::take(&mut shared.services.content.wanted.borrow_mut())
}

pub(crate) fn queue(shared: &Shared, count: usize) {
    let mut model = shared.model.borrow_mut();
    if let Some(service) = model.service(SERVICE) {
        let count = Value::Int(count as i64);
        if model.read(service).value("RequestQueueSize").as_ref() != Some(&count) {
            let _ = model.set_unchecked(service, "RequestQueueSize", count);
        }
    }
}

/// The signal of one asset's status. No event has a name like it.
fn signal_of(id: &str) -> Signal {
    Signal::named(format!("{id}AssetFetchStatusChanged"))
}

pub(crate) fn fetched(shared: &Shared, id: &str, came: Option<bool>) {
    let status = match came {
        None => LOADING,
        Some(true) => SUCCESS,
        Some(false) => FAILURE,
    };
    let state = &shared.services.content;
    if state.states.borrow_mut().insert(id.to_owned(), status) == Some(status) {
        return;
    }
    if came.is_some() {
        let mut ended = state.ended.borrow_mut();
        ended.push_back((id.to_owned(), status));
    }
    let service = shared.model.borrow().service(SERVICE);
    let Some(service) = service else {
        return;
    };
    let told = [Value::enum_item("AssetFetchStatus", status)];
    let _ = shared
        .model
        .borrow_mut()
        .fire(service, &signal_of(id), &told);
    if status == FAILURE {
        fire(shared, service, FAILED, &[Value::string(id)]);
    }
}

/// Goes on with the preloads whose assets have come. Runs at the start of each step.
pub(super) fn step(shared: &Rc<Shared>, lua: &Lua) {
    let state = &shared.services.content;
    loop {
        let Some((id, status)) = state.ended.borrow_mut().pop_front() else {
            return;
        };
        let mut done = Vec::new();
        let mut told = Vec::new();
        state.batches.borrow_mut().retain_mut(|batch| {
            if batch.left.remove(&id) {
                told.extend(batch.callback.clone().map(|callback| (callback, batch.run)));
            }
            if batch.left.is_empty() {
                done.push(batch.thread.clone());
            }
            !batch.left.is_empty()
        });
        for (callback, run) in told {
            tell(shared, lua, &callback, run, &id, status);
        }
        for thread in done {
            settle(shared, lua, thread, Ok(Vec::new()));
        }
    }
}

/// Calls the function of a preload with what became of one asset.
fn tell(
    shared: &Shared,
    lua: &Lua,
    callback: &Function,
    run: Option<RunId>,
    id: &str,
    status: u32,
) {
    let status = shared.to_lua(lua, &Value::enum_item("AssetFetchStatus", status));
    match status {
        Ok(status) => call_later(shared, lua, run, callback, vec![shared.text(id), status]),
        Err(error) => shared.report(&error),
    }
}

/// The content id a script gives.
fn content_id(given: &LuaValue, n: usize) -> mlua::Result<String> {
    match given {
        LuaValue::String(text) => Ok(text.to_string_lossy()),
        LuaValue::Nil => missing(n),
        LuaValue::Integer(_) | LuaValue::Number(_) => fail("Unable to cast double to ContentId"),
        other => match from_lua(other) {
            Ok(Value::Content(uri)) => Ok(uri.as_deref().unwrap_or_default().to_owned()),
            _ => cannot_cast(other, "ContentId"),
        },
    }
}

/// Whether a text names an asset, one of the game's own among them.
fn is_asset(text: &str) -> bool {
    is_reference(text) || text.starts_with("placewright://")
}

/// Whether a property is words, which name nothing even where they look as if they do.
fn is_words(property: &str) -> bool {
    matches!(property, "Value" | "Name" | "Source" | "PlaceholderText")
        || property.ends_with("Text")
}

/// The assets an instance and all under it name, each once.
fn assets_of(model: &DataModel, id: InstanceId, found: &mut Vec<String>) {
    let under = model.descendants(id).unwrap_or_default();
    for id in std::iter::once(id).chain(under) {
        let Ok(class) = model.class_name(id) else {
            continue;
        };
        if LEFT_OUT.contains(&&*class) {
            continue;
        }
        let Ok(properties) = model.properties(id) else {
            continue;
        };
        let mut named: Vec<(&str, &str)> = properties
            .filter_map(|(name, value)| match value {
                Value::Content(Some(uri)) => Some((name, &**uri)),
                Value::String(uri) if is_asset(uri) && !is_words(name) => Some((name, &**uri)),
                _ => None,
            })
            .filter(|(_, uri)| !uri.is_empty())
            .collect();
        named.sort_unstable();
        for (_, uri) in named {
            if !found.iter().any(|known| known == uri) {
                found.push(uri.to_owned());
            }
        }
    }
}

/// Has an asset fetched unless it has come or is on its way. Gives how it ended if it has.
fn want(shared: &Shared, id: &str) -> Option<u32> {
    let state = &shared.services.content;
    if id.is_empty() {
        return Some(FAILURE);
    }
    // What the running game made is at hand.
    if id.starts_with(placewright_core::made::SCHEME) {
        return Some(SUCCESS);
    }
    let known = state.states.borrow().get(id).copied();
    match known {
        Some(SUCCESS) => Some(SUCCESS),
        Some(LOADING) => None,
        _ if !state.fed.get() => {
            fetched(shared, id, Some(true));
            Some(SUCCESS)
        }
        _ => {
            fetched(shared, id, None);
            state.wanted.borrow_mut().push(id.to_owned());
            None
        }
    }
}

fn preload(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let list = match args.get(1) {
        LuaValue::Table(list) => list,
        LuaValue::Nil => return missing(1),
        other if number_of(other).is_some() => return fail("Unable to cast double to Array"),
        other => return cannot_cast(other, "Array"),
    };
    let callback = match args.get(2) {
        LuaValue::Nil => None,
        LuaValue::Function(callback) => Some(callback.clone()),
        other => return cannot_cast(other, "Function"),
    };
    let mut assets = Vec::new();
    for item in list.sequence_values::<LuaValue>() {
        let item = item?;
        match instance_of(&item) {
            Some(id) => assets_of(&shared.model.borrow(), id, &mut assets),
            None => {
                let id = content_id(&item, 1)?;
                if !assets.contains(&id) {
                    assets.push(id);
                }
            }
        }
    }
    let run = callback
        .as_ref()
        .and_then(|callback| shared.running.of_function(callback));
    let mut left = HashSet::new();
    for id in assets {
        match (want(shared, &id), &callback) {
            (Some(status), Some(callback)) => tell(shared, lua, callback, run, &id, status),
            (Some(_), None) => {}
            (None, _) => {
                left.insert(id);
            }
        }
    }
    if left.is_empty() {
        settle(shared, lua, thread, Ok(Vec::new()));
    } else {
        shared.services.content.batches.borrow_mut().push(Batch {
            thread,
            left,
            callback,
            run,
        });
    }
    Ok(())
}

fn preload_one(
    _: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    want(shared, &content_id(args.get(1), 1)?);
    nothing()
}

fn status(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let id = content_id(args.get(1), 1)?;
    let status = match shared.services.content.states.borrow().get(&id) {
        _ if id.is_empty() => FAILURE,
        Some(status) => *status,
        None => NONE,
    };
    let status = Value::enum_item("AssetFetchStatus", status);
    one(lua, shared.to_lua(lua, &status)?)
}

fn status_changed(
    lua: &Lua,
    _: &Rc<Shared>,
    service: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let signal = signal_of(&content_id(args.get(1), 1)?);
    one(
        lua,
        SignalRef {
            id: service,
            signal,
        },
    )
}

/// The number of an asset, which only one that has it may have a key for.
fn asset_number(given: &LuaValue) -> mlua::Result<String> {
    let id = content_id(given, 1)?;
    let number = id.rsplit(['/', '=']).next().unwrap_or_default();
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return fail(format!("{id} is not a valid asset ID"));
    }
    Ok(id)
}

fn list_keys(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let keys = shared.services.content.keys.borrow().clone();
    one(lua, lua.create_sequence_from(keys)?)
}

/// Notes that a script has a key for an asset. A game's pack holds its assets as they
/// are, so no key is ever used.
fn add_key(_: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let id = asset_number(args.get(1))?;
    args.cast_string(2)?;
    let mut keys = shared.services.content.keys.borrow_mut();
    if !keys.contains(&id) {
        keys.push(id);
    }
    nothing()
}

fn drop_key(_: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let id = content_id(args.get(1), 1)?;
    let mut keys = shared.services.content.keys.borrow_mut();
    keys.retain(|known| *known != id);
    nothing()
}

fn default_key(_: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    args.cast_string(1)?;
    nothing()
}
