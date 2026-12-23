//! `Enum`, the enums and their items as script values.

use std::rc::Rc;

use mlua::Value as LuaValue;
use mlua::{AnyUserData, Lua, Table, UserData, UserDataFields, UserDataMethods};
use placewright_core::value::EnumValue;
use placewright_core::{EnumKey, Value};

use crate::runtime::call::{fail, guard, key_text, not_its_method, Args};
use crate::runtime::Shared;
use crate::values::{glue_meta, library, ValueData};

/// `Enum` itself (`None`), or one enum such as `Enum.Material`.
pub(crate) struct EnumRef(pub(crate) Option<Rc<str>>);

impl UserData for EnumRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "enum", "Enum", &["__index"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_function("__eq", |_, (a, b): (AnyUserData, AnyUserData)| {
            Ok(match (a.borrow::<EnumRef>(), b.borrow::<EnumRef>()) {
                (Ok(a), Ok(b)) => a.0 == b.0,
                _ => false,
            })
        });
        methods.add_meta_method("__tostring", |_, this, ()| {
            Ok(this.0.as_deref().unwrap_or("Enums").to_owned())
        });
    }
}

/// An enum's item as scripts hold it: the same object each time, so that a table can be
/// keyed by it.
pub(crate) fn enum_item(shared: &Shared, lua: &Lua, item: &EnumValue) -> mlua::Result<AnyUserData> {
    let of_enum = match shared.enum_cache.raw_get(&*item.enum_name)? {
        LuaValue::Table(of_enum) => of_enum,
        _ => {
            let of_enum = lua.create_table()?;
            shared.enum_cache.raw_set(&*item.enum_name, &of_enum)?;
            of_enum
        }
    };
    if let LuaValue::UserData(held) = of_enum.raw_get(item.value)? {
        return Ok(held);
    }
    let made = lua.create_userdata(ValueData(Value::Enum(item.clone())))?;
    of_enum.raw_set(item.value, &made)?;
    Ok(made)
}

/// An enum as scripts hold it: the same object each time, as its items are.
pub(crate) fn enum_node(shared: &Shared, lua: &Lua, name: &Rc<str>) -> mlua::Result<AnyUserData> {
    // No enum's name has a space in it.
    let key = format!("{name} itself");
    if let LuaValue::UserData(held) = shared.enum_cache.raw_get(key.as_str())? {
        return Ok(held);
    }
    let made = lua.create_userdata(EnumRef(Some(name.clone())))?;
    shared.enum_cache.raw_set(key, &made)?;
    Ok(made)
}

/// The enum a method was called on: the name of one, or none for `Enum` itself.
fn node_of(args: &Args, method: &str) -> mlua::Result<Option<Rc<str>>> {
    if let LuaValue::UserData(data) = args.get(0) {
        if let Ok(node) = data.borrow::<EnumRef>() {
            return Ok(node.0.clone());
        }
    }
    not_its_method(method)
}

fn list(lua: &Lua, items: Vec<AnyUserData>) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(items.len(), 0)?;
    for item in items {
        table.raw_push(item)?;
    }
    Ok(table)
}

/// The methods of an enum, and of `Enum` itself.
fn methods(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let s = shared.clone();
    let enums = guard(lua, "GetEnums", move |lua, args| {
        if node_of(&args, "GetEnums")?.is_some() {
            return not_its_method("GetEnums");
        }
        let names: Vec<Rc<str>> = {
            let model = s.model.borrow();
            let all = model.class_db().enums();
            all.map(|info| info.name().clone()).collect()
        };
        let nodes = names.iter().map(|name| enum_node(&s, lua, name));
        list(lua, nodes.collect::<mlua::Result<_>>()?)
    })?;
    let s = shared.clone();
    let items = guard(lua, "GetEnumItems", move |lua, args| {
        let Some(name) = node_of(&args, "GetEnumItems")? else {
            return not_its_method("GetEnumItems");
        };
        let mut numbers: Vec<u32> = {
            let model = s.model.borrow();
            let info = model.class_db().enum_info(&name);
            let items = info.into_iter().flat_map(|info| info.items());
            items.map(|item| item.value).collect()
        };
        // Two names of one number are one item.
        numbers.sort_unstable();
        numbers.dedup();
        let made = numbers.into_iter().map(|value| {
            let item = EnumValue {
                enum_name: name.clone(),
                value,
            };
            enum_item(&s, lua, &item)
        });
        list(lua, made.collect::<mlua::Result<_>>()?)
    })?;
    let find = |method: &'static str| {
        let s = shared.clone();
        guard(lua, method, move |lua, args| {
            let Some(name) = node_of(&args, method)? else {
                return not_its_method(method);
            };
            let number = {
                let model = s.model.borrow();
                let classes = model.class_db();
                let item = if method == "FromName" {
                    classes.enum_item(&name, EnumKey::Name(&args.string(1)?))
                } else {
                    let number = args.number(1)?;
                    let whole =
                        number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&number);
                    let key = whole.then_some(EnumKey::Number(number as u32));
                    key.and_then(|key| classes.enum_item(&name, key))
                };
                item.map(|item| item.value)
            };
            Ok(match number {
                Some(value) => LuaValue::UserData(enum_item(
                    &s,
                    lua,
                    &EnumValue {
                        enum_name: name,
                        value,
                    },
                )?),
                None => LuaValue::Nil,
            })
        })
    };
    library(
        lua,
        vec![
            ("GetEnums", enums),
            ("GetEnumItems", items),
            ("FromName", find("FromName")?),
            ("FromValue", find("FromValue")?),
        ],
    )
}

/// Adds what the glue makes the enums of.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    raw.raw_set("enum_methods", methods(lua, shared)?)?;
    let s = shared.clone();
    raw.raw_set(
        "enum_index",
        guard(lua, "index", move |lua, args| {
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value that is not an enum");
            };
            let node = data.borrow::<EnumRef>()?.0.clone();
            let key = key_text(args.get(1));
            let model = s.model.borrow();
            let classes = model.class_db();
            match node {
                None => match classes.enum_info(&key) {
                    Some(info) => enum_node(&s, lua, info.name()),
                    None => fail(format!("{key} is not a valid member of \"Enum\"")),
                },
                Some(name) => match classes.enum_item(&name, EnumKey::Name(&key)) {
                    Some(item) => {
                        let item = EnumValue {
                            enum_name: name,
                            value: item.value,
                        };
                        enum_item(&s, lua, &item)
                    }
                    None => fail(format!("{key} is not a valid member of \"Enum.{name}\"")),
                },
            }
        })?,
    )
}
