//! `SerializationService:SerializeValue` and `DeserializeValue`: a value as a buffer, in
//! the bytes Studio's own makes of it. The bytes of one value are
//! [`placewright_classdata::serialized`]'s; the tables are here.

use std::ffi::c_void;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_classdata::serialized::{read, write, Fault, BUFFER, LIST, MAP, NIL, TEXT};
use placewright_core::{EnumKey, InstanceId, Value};

use crate::runtime::call::{cannot_cast, fail, missing, Args};
use crate::runtime::services::{one, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::value_types::enum_number;
use crate::values::{from_lua, EnumRef};

const SERVICE: &str = "SerializationService";
const FORMAT: &str = "SerializationFormat";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "SerializeValue", Does::Answers(serialize)),
    (SERVICE, "DeserializeValue", Does::Answers(deserialize)),
    (SERVICE, "SerializeInstancesAsync", Does::Answers(refused)),
    (SERVICE, "DeserializeInstancesAsync", Does::Answers(refused)),
];

/// How deep tables may be in tables, how much they may hold in all, and how many bytes of
/// text, buffers and keys there may be.
const DEEPEST: usize = 100;
const MOST_ENTRIES: usize = 250_000;
const MOST_BYTES: usize = 4 * 1024 * 1024;

/// What one call has come across, which has its limits.
struct Tally {
    method: &'static str,
    entries: usize,
    bytes: usize,
}

impl Tally {
    fn new(method: &'static str) -> Tally {
        Tally {
            method,
            entries: 0,
            bytes: 0,
        }
    }

    fn fail<T>(&self, why: impl std::fmt::Display) -> mlua::Result<T> {
        fail(format!("{SERVICE}:{}: {why}", self.method))
    }

    fn deep(&self, depth: usize) -> mlua::Result<()> {
        if depth > DEEPEST {
            return self.fail(format!(
                "value has tables nested deeper than the maximum of {DEEPEST}"
            ));
        }
        Ok(())
    }

    fn entry(&mut self) -> mlua::Result<()> {
        self.entries += 1;
        if self.entries > MOST_ENTRIES {
            return self.fail(format!(
                "value has more than the maximum of {MOST_ENTRIES} table entries"
            ));
        }
        Ok(())
    }

    fn long(&mut self, bytes: usize) -> mlua::Result<()> {
        self.bytes += bytes;
        if self.bytes > MOST_BYTES {
            return self.fail(format!(
                "value has more than the maximum of {MOST_BYTES} bytes of strings, buffers and keys"
            ));
        }
        Ok(())
    }
}

/// Only the binary format is there, as on Roblox.
fn format(shared: &Shared, args: &Args, method: &str) -> mlua::Result<()> {
    if args.get(2).is_nil() {
        return Ok(());
    }
    let name = match enum_number(shared, args.get(2), FORMAT) {
        Some(0) => return Ok(()),
        Some(number) => {
            let model = shared.model.borrow();
            let item = model
                .class_db()
                .enum_item(FORMAT, EnumKey::Number(number))
                .map(|item| item.name.to_string());
            item.unwrap_or_default()
        }
        None => return cannot_cast(args.get(2), FORMAT),
    };
    fail(format!(
        "{SERVICE}:{method}: {FORMAT}.{name} is not yet implemented"
    ))
}

fn serialize(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    format(shared, args, "SerializeValue")?;
    let mut out = Vec::new();
    let mut tally = Tally::new("SerializeValue");
    put(&mut out, args.get(1), &mut Vec::new(), &mut tally)?;
    one(lua, lua.create_buffer(out)?)
}

fn put_length(out: &mut Vec<u8>, length: usize) {
    // A length is held to a few million before it is written.
    out.extend((length as u32).to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8], tally: &mut Tally) -> mlua::Result<()> {
    tally.long(bytes.len())?;
    put_length(out, bytes.len());
    out.extend_from_slice(bytes);
    Ok(())
}

/// Writes one value. `above` is the tables it is in.
fn put(
    out: &mut Vec<u8>,
    value: &LuaValue,
    above: &mut Vec<*const c_void>,
    tally: &mut Tally,
) -> mlua::Result<()> {
    match value {
        // What stands for a whole enum, and a thread, are written as nothing.
        LuaValue::Nil | LuaValue::Thread(_) => out.push(NIL),
        LuaValue::UserData(data) if data.is::<EnumRef>() => out.push(NIL),
        LuaValue::String(text) => {
            out.push(TEXT);
            put_bytes(out, &text.as_bytes(), tally)?;
        }
        LuaValue::Buffer(buffer) => {
            out.push(BUFFER);
            put_bytes(out, &buffer.to_vec(), tally)?;
        }
        LuaValue::Table(table) => {
            let here = table.to_pointer();
            if above.contains(&here) {
                return fail("tables cannot be cyclic");
            }
            above.push(here);
            tally.deep(above.len())?;
            put_table(out, table, above, tally)?;
            above.pop();
        }
        value => {
            let held = from_lua(value).ok();
            if let Some(Value::Font(font)) = &held {
                tally.long(font.family.len())?;
            }
            let Some((kind, bytes)) = held.as_ref().and_then(write) else {
                return tally.fail("value contains a type that cannot be serialized");
            };
            out.push(kind);
            out.extend(bytes);
        }
    }
    Ok(())
}

/// A table with something at 1 is a list, and only what is in the list is kept. One with
/// nothing in it is a list too.
fn put_table(
    out: &mut Vec<u8>,
    table: &Table,
    above: &mut Vec<*const c_void>,
    tally: &mut Tally,
) -> mlua::Result<()> {
    if !table.raw_get::<LuaValue>(1)?.is_nil() || table.is_empty() {
        let count = table.raw_len();
        out.push(LIST);
        put_length(out, count);
        for index in 1..=count {
            tally.entry()?;
            put(out, &table.raw_get(index)?, above, tally)?;
        }
        return Ok(());
    }
    let mut entries: Vec<(Vec<u8>, LuaValue)> = Vec::new();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        let key = match &key {
            LuaValue::String(text) => text.as_bytes().to_vec(),
            LuaValue::Integer(number) => number.to_string().into_bytes(),
            LuaValue::Number(number) => crate::values::json::number_text(*number).into_bytes(),
            _ => return fail("Invalid table key type used"),
        };
        tally.entry()?;
        entries.push((key, value));
    }
    // So that equal tables are equal bytes.
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    out.push(MAP);
    put_length(out, entries.len());
    for (key, value) in entries {
        put_bytes(out, &key, tally)?;
        put(out, &value, above, tally)?;
    }
    Ok(())
}

fn deserialize(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let bytes = match args.get(1) {
        LuaValue::Buffer(buffer) => buffer.to_vec(),
        LuaValue::Nil => return missing(1),
        other => return cannot_cast(other, "buffer"),
    };
    format(shared, args, "DeserializeValue")?;
    let mut reader = Reader {
        lua,
        shared,
        rest: &bytes,
        tally: Tally::new("DeserializeValue"),
    };
    let value = reader.value(0)?;
    if !reader.rest.is_empty() {
        return reader
            .tally
            .fail("buffer has data after the serialized value");
    }
    one(lua, value)
}

struct Reader<'a> {
    lua: &'a Lua,
    shared: &'a Shared,
    rest: &'a [u8],
    tally: Tally,
}

fn faulty<T>(fault: Fault) -> mlua::Result<T> {
    fail(match fault {
        Fault::Short => "Unexpected end of file while reading bytes",
        Fault::Unknown => "Unknown serialization type",
    })
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> mlua::Result<&'a [u8]> {
        let Some((taken, rest)) = self.rest.split_at_checked(count) else {
            return faulty(Fault::Short);
        };
        self.rest = rest;
        Ok(taken)
    }

    fn count(&mut self) -> mlua::Result<usize> {
        let bytes = self.take(4)?.iter().rev();
        Ok(bytes.fold(0, |all, byte| all << 8 | usize::from(*byte)))
    }

    fn bytes(&mut self) -> mlua::Result<&'a [u8]> {
        let count = self.count()?;
        let bytes = self.take(count)?;
        self.tally.long(count)?;
        Ok(bytes)
    }

    /// The next value, in as many tables as `depth`.
    fn value(&mut self, depth: usize) -> mlua::Result<LuaValue> {
        let kind = self.take(1)?[0];
        Ok(match kind {
            NIL => LuaValue::Nil,
            TEXT => LuaValue::String(self.lua.create_string(self.bytes()?)?),
            BUFFER => LuaValue::Buffer(self.lua.create_buffer(self.bytes()?)?),
            LIST | MAP => {
                self.tally.deep(depth + 1)?;
                let table = self.lua.create_table()?;
                for index in 1..=self.count()? {
                    self.tally.entry()?;
                    if kind == LIST {
                        table.raw_set(index, self.value(depth + 1)?)?;
                    } else {
                        let key = self.lua.create_string(self.bytes()?)?;
                        table.raw_set(key, self.value(depth + 1)?)?;
                    }
                }
                LuaValue::Table(table)
            }
            kind => match read(kind, self.rest) {
                Ok((value, rest)) => {
                    self.rest = rest;
                    if let Value::Enum(item) = &value {
                        let model = self.shared.model.borrow();
                        let key = EnumKey::Number(item.value);
                        if model.class_db().enum_item(&item.enum_name, key).is_none() {
                            return faulty(Fault::Unknown);
                        }
                    }
                    self.shared.to_lua(self.lua, &value)?
                }
                Err(fault) => return faulty(fault),
            },
        })
    }
}

/// Instances are for plugins and Open Cloud alone on Roblox.
fn refused(_: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    fail(format!(
        "The current thread cannot call '{}' (lacking capability PluginOrOpenCloud)",
        args.name()
    ))
}
