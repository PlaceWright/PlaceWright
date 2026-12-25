//! What is kept beside a value: the user ids it is about and the metadata, with the
//! objects that give and take them.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_roles::{Entry, Info};

use crate::runtime::call::{cannot_cast, fail, missing, number_of, or_fail, Args};
use crate::runtime::services::{make_loose, nothing, one, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::json;

const SET_OPTIONS: &str = "DataStoreSetOptions";
const INCREMENT_OPTIONS: &str = "DataStoreIncrementOptions";
const KEY_INFO: &str = "DataStoreKeyInfo";
const OPTIONS: &str = "DataStoreOptions";

/// The most characters of one metadata name, of one value and of all of it, encoded.
const MOST_NAME: usize = 50;
const MOST_VALUE: usize = 250;
const MOST_NOTES: usize = 300;

pub(super) const METHODS: &[ServiceMethod] = &[
    (SET_OPTIONS, "SetMetadata", Does::Answers(set_metadata)),
    (SET_OPTIONS, "GetMetadata", Does::Answers(get_metadata)),
    (
        INCREMENT_OPTIONS,
        "SetMetadata",
        Does::Answers(set_metadata),
    ),
    (
        INCREMENT_OPTIONS,
        "GetMetadata",
        Does::Answers(get_metadata),
    ),
    (KEY_INFO, "GetMetadata", Does::Answers(info_metadata)),
    (KEY_INFO, "GetUserIds", Does::Answers(info_user_ids)),
    (
        OPTIONS,
        "SetExperimentalFeatures",
        Does::Answers(set_features),
    ),
];

/// Metadata as it is kept, and the limit it breaks, if it breaks one.
#[derive(Clone, Default)]
pub(super) struct Notes {
    json: Option<Vec<u8>>,
    over: Option<usize>,
}

impl Notes {
    /// The metadata to keep with a value; none for an empty table.
    pub(super) fn checked(self) -> mlua::Result<Option<Vec<u8>>> {
        match self.over {
            Some(most) => fail(format!(
                "511: Metadata attribute size exceeds {most} limit."
            )),
            None => Ok(self.json),
        }
    }

    fn of(table: &Table) -> Result<Notes, json::Refused> {
        let text = json::encode_strict(&LuaValue::Table(table.clone()))?;
        if text == "[]" {
            return Ok(Notes::default());
        }
        let mut over = (text.chars().count() > MOST_NOTES).then_some(MOST_NOTES);
        for pair in table.pairs::<LuaValue, LuaValue>().flatten() {
            let size = |value: &LuaValue| {
                let text = json::encode(value).unwrap_or_default();
                let quotes = if value.is_string() { 2 } else { 0 };
                text.chars().count() - quotes
            };
            if size(&pair.0) > MOST_NAME {
                over = Some(MOST_NAME);
            } else if size(&pair.1) > MOST_VALUE {
                over = Some(MOST_VALUE);
            }
        }
        Ok(Notes {
            json: Some(text.into_bytes()),
            over,
        })
    }
}

/// The metadata an update's function returned.
pub(super) fn returned(value: &LuaValue) -> mlua::Result<Notes> {
    let notes = match value {
        LuaValue::Nil => return Ok(Notes::default()),
        LuaValue::Table(table) if table.raw_len() == 0 => Notes::of(table).ok(),
        _ => None,
    };
    notes.map_or_else(|| fail("513: Attribute metadata format is invalid."), Ok)
}

/// The user ids a script gives with a value.
pub(super) fn user_ids(value: &LuaValue) -> mlua::Result<Vec<i64>> {
    let wrong = || fail("513: Attribute userId format is invalid.");
    let table = match value {
        LuaValue::Nil => return Ok(Vec::new()),
        LuaValue::Table(table) => table,
        _ => return wrong(),
    };
    let mut ids = Vec::new();
    for id in table.sequence_values::<LuaValue>() {
        match number_of(&id?) {
            Some(id) if id.fract() == 0.0 && id.abs() < 9.0e15 => ids.push(id as i64),
            _ => return wrong(),
        }
    }
    Ok(ids)
}

/// The metadata of the options at an argument, which may be nil.
pub(super) fn options(shared: &Shared, args: &Args, index: usize) -> mlua::Result<Notes> {
    let Some(id) = args.optional_instance(index)? else {
        return Ok(Notes::default());
    };
    let model = shared.model.borrow();
    if !["DataStoreSetOptions", "DataStoreIncrementOptions"]
        .iter()
        .any(|class| model.is_a(id, class) == Ok(true))
    {
        return args.bad(index, SET_OPTIONS);
    }
    let kept = or_fail(model.attached::<RefCell<Notes>>(id))?;
    let notes = kept.borrow().clone();
    Ok(notes)
}

fn set_metadata(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let table = match args.get(1) {
        LuaValue::Nil => return missing(1),
        LuaValue::Table(table) if table.raw_len() == 0 => table,
        LuaValue::Table(_) => return fail("Unable to cast Array to Dictionary"),
        LuaValue::Number(_) | LuaValue::Integer(_) => {
            return fail("Unable to cast double to Dictionary")
        }
        other => return cannot_cast(other, "Dictionary"),
    };
    let notes = match Notes::of(table) {
        Ok(notes) => notes,
        Err(json::Refused::Type(kind)) => {
            return fail(format!("104: Can't store {kind} in DataStore."))
        }
        Err(json::Refused::Why(why)) => return fail(format!("metadata cannot be kept: {why}")),
    };
    let kept = or_fail(shared.model.borrow().attached::<RefCell<Notes>>(id))?;
    *kept.borrow_mut() = notes;
    nothing()
}

/// A copy of metadata as a table; an empty one if there is none.
fn table_of(lua: &Lua, notes: Option<&Vec<u8>>) -> mlua::Result<MultiValue> {
    let table = match notes {
        Some(notes) => json::decode(lua, notes)?,
        None => None,
    };
    match table {
        Some(table) => one(lua, table),
        None => one(lua, lua.create_table()?),
    }
}

fn get_metadata(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let kept = or_fail(shared.model.borrow().attached::<RefCell<Notes>>(id))?;
    let notes = kept.borrow().json.clone();
    table_of(lua, notes.as_ref())
}

/// The older choice of what was then new. It is all there now, so it changes nothing.
fn set_features(_: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    match args.get(1) {
        LuaValue::Table(_) => nothing(),
        LuaValue::Nil => missing(1),
        other => cannot_cast(other, "Dictionary"),
    }
}

/// The key info of an entry, as a script gets it.
pub(super) fn key_info(shared: &Shared, lua: &Lua, entry: &Entry) -> mlua::Result<LuaValue> {
    let ms = |ms: u64| Value::Number(ms as f64);
    let id = make_loose(
        shared,
        KEY_INFO,
        [
            ("CreatedTime", ms(entry.info.created_ms)),
            ("UpdatedTime", ms(entry.info.updated_ms)),
            ("Version", Value::string(entry.version.0.to_string())),
        ],
    )?;
    let kept = or_fail(shared.model.borrow().attached::<RefCell<Info>>(id))?;
    *kept.borrow_mut() = entry.info.clone();
    shared.instance(lua, id)
}

fn info_metadata(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let info = or_fail(shared.model.borrow().attached::<RefCell<Info>>(id))?;
    let notes = info.borrow().metadata.clone();
    table_of(lua, notes.as_ref())
}

fn info_user_ids(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let info = or_fail(shared.model.borrow().attached::<RefCell<Info>>(id))?;
    let ids = info.borrow().user_ids.clone();
    one(
        lua,
        lua.create_sequence_from(ids.iter().map(|id| *id as f64))?,
    )
}
