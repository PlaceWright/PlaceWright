//! `Translator`: the texts of some tables in one language.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use super::format::{Filling, Given};
use super::{and_above, canonical, of_service, Looking, DEFAULT, TRANSLATOR};
use crate::runtime::call::{fail, instance_of, missing, number_of, or_fail, Args};
use crate::runtime::services::{make_loose, one};
use crate::runtime::Shared;

/// The tables a translator looks in.
#[derive(Clone, Copy, Debug, Default)]
pub(super) enum Tables {
    /// Those under `LocalizationService`.
    #[default]
    Service,
    /// One, and those it is in.
    From(InstanceId),
}

pub(super) fn make(shared: &Shared, locale: &str, tables: Tables) -> mlua::Result<InstanceId> {
    let id = make_loose(shared, TRANSLATOR, [("LocaleId", Value::string(locale))])?;
    let model = shared.model.borrow();
    let kept = or_fail(model.attached::<RefCell<Tables>>(id))?;
    kept.replace(tables);
    Ok(id)
}

/// Does something with where a translator looks.
fn looking<T>(
    (lua, shared, id): (&Lua, &Shared, InstanceId),
    does: impl FnOnce(&Looking) -> mlua::Result<T>,
) -> mlua::Result<T> {
    let model = shared.model.borrow();
    let kept = or_fail(model.attached::<RefCell<Tables>>(id))?;
    let tables = match *kept.borrow() {
        Tables::Service => of_service(&model),
        Tables::From(table) => and_above(&model, table),
    };
    let locale = model.read(id).text("LocaleId");
    let locale = canonical(locale.as_deref().unwrap_or(DEFAULT));
    does(&Looking {
        shared,
        lua,
        model: &model,
        tables,
        locale: &locale,
    })
}

pub(super) fn format_by_key(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let key = args.cast_string(1)?;
    let given = match args.get(2) {
        LuaValue::Nil => Given::Nothing,
        LuaValue::Table(table) => read(lua, shared, table)?,
        _ => Given::NotTable,
    };
    let text = looking((lua, shared, id), |looking| {
        let Some(pattern) = looking.key(&key)? else {
            let locale = looking.locale;
            return fail(format!("Key {key} not found for locale {locale}"));
        };
        match looking.fill(&pattern, &given, "") {
            Ok(text) => Ok(text),
            Err(why) => fail(why),
        }
    })?;
    one(lua, text)
}

/// What fills a text's parameters: a list, or named.
fn read(lua: &Lua, shared: &Shared, table: &Table) -> mlua::Result<Given> {
    if table.raw_len() > 0 {
        let mut all = Vec::with_capacity(table.raw_len());
        for value in table.sequence_values::<LuaValue>() {
            all.push(filling(lua, shared, &value?));
        }
        return Ok(Given::List(all));
    }
    let mut all = Vec::new();
    table.for_each(|name: LuaValue, value: LuaValue| {
        if let LuaValue::String(name) = &name {
            all.push((name.to_string_lossy(), filling(lua, shared, &value)));
        }
        Ok(())
    })?;
    Ok(match all.is_empty() {
        true => Given::List(Vec::new()),
        false => Given::Named(all),
    })
}

/// A value as Studio writes it where no way to is named.
fn filling(lua: &Lua, _: &Shared, value: &LuaValue) -> Filling {
    if let Some(number) = number_of(value) {
        return Filling::Number(number);
    }
    Filling::Text(match value {
        LuaValue::String(text) => text.to_string_lossy(),
        LuaValue::Boolean(is) => u8::from(*is).to_string(),
        LuaValue::Table(_) => "{}".to_owned(),
        LuaValue::Nil => String::new(),
        given if instance_of(given).is_some() => "Instance".to_owned(),
        given => match lua.globals().get::<mlua::Function>("tostring") {
            Ok(tostring) => tostring.call(given.clone()).unwrap_or_default(),
            Err(_) => String::new(),
        },
    })
}

pub(super) fn translate(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let Some(context) = instance_of(args.get(1)) else {
        return fail("Context must be an Instance.");
    };
    if args.get(2).is_nil() {
        return missing(2);
    }
    let text = args.cast_string(2)?;
    let place = or_fail(shared.model.borrow().full_name(context))?;
    let found = looking((lua, shared, id), |looking| Ok(looking.text(&text, &place)))?;
    one(lua, found.unwrap_or(text))
}
