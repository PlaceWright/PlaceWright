//! The encoding of the values the store services keep and send: JSON text.
//!
//! What crosses is what Roblox's stores take: nil, booleans, finite numbers, UTF-8
//! strings, and tables that are either a sequence from 1 (an array) or keyed only
//! by strings (a dictionary), nested. Anything else is refused in plain words.

use mlua::{Lua, Table, Value as LuaValue};
use serde_json::{Map, Number, Value as Json};

use crate::values::script_type_name;

/// How deep tables may nest. A table that holds itself reaches it too.
const MAX_DEPTH: usize = 100;

/// The largest whole number a double holds exactly, written without a fraction.
const EXACT: f64 = 9_007_199_254_740_992.0;

/// Encodes a script value as JSON text. `place` names where it goes, for errors:
/// "DataStore", "MemoryStore", "a message".
pub(crate) fn encode(value: &LuaValue, place: &str) -> Result<Vec<u8>, String> {
    let json = to_json(value, place, 0)?;
    serde_json::to_vec(&json).map_err(|error| format!("cannot encode the value: {error}"))
}

fn to_json(value: &LuaValue, place: &str, depth: usize) -> Result<Json, String> {
    Ok(match value {
        LuaValue::Nil => Json::Null,
        LuaValue::Boolean(b) => Json::Bool(*b),
        LuaValue::Integer(n) => Json::Number(Number::from(*n)),
        LuaValue::Number(n) => number(*n, place)?,
        LuaValue::String(text) => match text.to_str() {
            Ok(text) => Json::String(text.to_string()),
            Err(_) => {
                return Err(format!(
                    "Can't store a string that is not valid UTF-8 in {place}."
                ))
            }
        },
        LuaValue::Table(table) => {
            if depth >= MAX_DEPTH {
                return Err(format!(
                    "Can't store tables nested more than {MAX_DEPTH} deep in {place}."
                ));
            }
            table_json(table, place, depth + 1)?
        }
        other => {
            return Err(format!(
                "Can't store {} in {place}.",
                script_type_name(other)
            ))
        }
    })
}

fn number(n: f64, place: &str) -> Result<Json, String> {
    if !n.is_finite() {
        return Err(format!("Can't store NaN or infinity in {place}."));
    }
    // A whole number is written as one, so it reads back the same.
    if n.fract() == 0.0 && n.abs() < EXACT {
        return Ok(Json::Number(Number::from(n as i64)));
    }
    Number::from_f64(n)
        .map(Json::Number)
        .ok_or_else(|| format!("Can't store NaN or infinity in {place}."))
}

/// A whole number from 1 up, as a sequence's key.
fn index_of(key: &LuaValue) -> Option<usize> {
    match key {
        LuaValue::Integer(n) if *n >= 1 => usize::try_from(*n).ok(),
        LuaValue::Number(n) if *n >= 1.0 && n.fract() == 0.0 && *n < EXACT => Some(*n as usize),
        _ => None,
    }
}

fn table_json(table: &Table, place: &str, depth: usize) -> Result<Json, String> {
    let mut items = Vec::new();
    let mut fields = Map::new();
    let mut pairs = Vec::new();
    table
        .for_each(|key: LuaValue, value: LuaValue| {
            pairs.push((key, value));
            Ok(())
        })
        .map_err(|error| error.to_string())?;
    for (key, value) in pairs {
        match &key {
            LuaValue::String(name) => {
                let Ok(name) = name.to_str() else {
                    return Err(format!(
                        "Can't store a string that is not valid UTF-8 in {place}."
                    ));
                };
                fields.insert(name.to_string(), to_json(&value, place, depth)?);
            }
            other => match index_of(other) {
                Some(index) => items.push((index, to_json(&value, place, depth)?)),
                None => {
                    return Err(format!(
                        "Can't store a table keyed by {} in {place}: keys are strings, or a \
                         sequence from 1.",
                        script_type_name(other)
                    ))
                }
            },
        }
    }
    if !items.is_empty() && !fields.is_empty() {
        return Err(format!(
            "Can't store a table with both array and dictionary keys in {place}."
        ));
    }
    if fields.is_empty() {
        items.sort_by_key(|(index, _)| *index);
        let whole = items
            .iter()
            .enumerate()
            .all(|(at, (index, _))| at + 1 == *index);
        if !whole {
            return Err(format!(
                "Can't store an array with gaps in {place}: its keys are a sequence from 1."
            ));
        }
        return Ok(Json::Array(
            items.into_iter().map(|(_, value)| value).collect(),
        ));
    }
    Ok(Json::Object(fields))
}

/// Decodes JSON text into a script value.
pub(crate) fn decode(lua: &Lua, bytes: &[u8]) -> Result<LuaValue, String> {
    let json: Json = serde_json::from_slice(bytes)
        .map_err(|error| format!("the stored value cannot be read: {error}"))?;
    from_json(lua, &json).map_err(|error| error.to_string())
}

fn from_json(lua: &Lua, json: &Json) -> mlua::Result<LuaValue> {
    Ok(match json {
        Json::Null => LuaValue::Nil,
        Json::Bool(b) => LuaValue::Boolean(*b),
        Json::Number(n) => LuaValue::Number(n.as_f64().unwrap_or(0.0)),
        Json::String(text) => LuaValue::String(lua.create_string(text)?),
        Json::Array(items) => {
            let table = lua.create_table_with_capacity(items.len(), 0)?;
            for (at, item) in items.iter().enumerate() {
                table.raw_set(at + 1, from_json(lua, item)?)?;
            }
            LuaValue::Table(table)
        }
        Json::Object(fields) => {
            let table = lua.create_table_with_capacity(0, fields.len())?;
            for (name, item) in fields {
                table.raw_set(name.as_str(), from_json(lua, item)?)?;
            }
            LuaValue::Table(table)
        }
    })
}
