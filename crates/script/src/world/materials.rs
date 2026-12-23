//! `MaterialService`'s methods: which `MaterialVariant` overrides each base material,
//! and finding a variant by its name and base material.
//!
//! An override is kept in the service's `…Name` property for the material, such as
//! `GrassName`, as a place stores it. A material with no such property cannot be
//! overridden.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{EnumKey, InstanceId, Value};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

const CLASS: &str = "MaterialService";
const MATERIAL_ENUM: &str = "Material";

/// The methods this module adds, and the class each belongs to.
pub(crate) const METHODS: [(&str, &str); 3] = [
    ("GetBaseMaterialOverride", CLASS),
    ("SetBaseMaterialOverride", CLASS),
    ("GetMaterialVariant", CLASS),
];

/// The `Enum.Material` item an argument names: an item, its number or its name. Its
/// number and name.
fn material(s: &Shared, args: &Args, n: usize) -> mlua::Result<(u32, Rc<str>)> {
    let given = args.get(n);
    let model = s.model.borrow();
    let db = model.class_db();
    let item = match from_lua(given) {
        Ok(Value::Nil) => return fail(format!("Argument {n} missing or nil")),
        Ok(Value::Enum(item)) if &*item.enum_name == MATERIAL_ENUM => {
            db.enum_item(MATERIAL_ENUM, EnumKey::Number(item.value))
        }
        Ok(Value::Number(x)) if x >= 0.0 => db.enum_item(MATERIAL_ENUM, EnumKey::Number(x as u32)),
        Ok(Value::String(name)) => db.enum_item(MATERIAL_ENUM, EnumKey::Name(&name)),
        _ => {
            return fail(format!(
                "Unable to cast {} to Material",
                script_type_name(given)
            ))
        }
    };
    match item {
        Some(item) => Ok((item.value, item.name.clone())),
        None => fail("Unable to cast value to Material"),
    }
}

fn string(args: &Args, n: usize) -> mlua::Result<String> {
    match args.get(n) {
        LuaValue::String(text) => Ok(text.to_string_lossy()),
        LuaValue::Integer(i) => Ok(i.to_string()),
        LuaValue::Number(x) => Ok(x.to_string()),
        LuaValue::Nil => fail(format!("Argument {n} missing or nil")),
        other => fail(format!(
            "Unable to cast {} to string",
            script_type_name(other)
        )),
    }
}

/// The property that holds a material's override, if the material has one.
fn override_property(s: &Shared, method: &str, name: &str) -> mlua::Result<String> {
    let property = format!("{name}Name");
    if s.model
        .borrow()
        .class_db()
        .property(CLASS, &property)
        .is_none()
    {
        return fail(format!(
            "{method} failed: Material '{name}' is not supported."
        ));
    }
    Ok(property)
}

/// The `MaterialVariant` of a name and base material under `MaterialService`: the
/// first found, as Studio uses only one of several alike.
pub(crate) fn find_variant(
    model: &placewright_core::DataModel,
    base: u32,
    name: &str,
) -> Option<InstanceId> {
    if name.is_empty() {
        return None;
    }
    let service = model.service(CLASS)?;
    model.descendants(service).ok()?.into_iter().find(|&id| {
        model.is_a(id, "MaterialVariant").unwrap_or(false)
            && model.name(id).is_ok_and(|n| &*n == name)
            && matches!(model.get(id, "BaseMaterial"), Ok(Value::Enum(item)) if item.value == base)
    })
}

type Method = fn(&Lua, &Shared, InstanceId, &Args) -> mlua::Result<MultiValue>;

fn get_base_material_override(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (_, name) = material(s, args, 1)?;
    let property = override_property(s, "GetBaseMaterialOverride", &name)?;
    let held = match s.model.borrow().get(id, &property) {
        Ok(Value::String(text)) => text.to_string(),
        _ => name.to_string(),
    };
    held.into_lua_multi(lua)
}

fn set_base_material_override(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (_, name) = material(s, args, 1)?;
    let variant = string(args, 2)?;
    let property = override_property(s, "SetBaseMaterialOverride", &name)?;
    let value = Value::string(variant.as_str());
    let mut model = s.model.borrow_mut();
    if model.set(id, &property, value.clone()).is_err() {
        model
            .set_unchecked(id, &property, value)
            .map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
    }
    drop(model);
    ().into_lua_multi(lua)
}

fn get_material_variant(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (number, _) = material(s, args, 1)?;
    let name = string(args, 2)?;
    let found = find_variant(&s.model.borrow(), number, &name);
    match found {
        Some(variant) => s
            .to_lua(lua, &Value::Instance(Some(variant)))?
            .into_lua_multi(lua),
        None => LuaValue::Nil.into_lua_multi(lua),
    }
}

/// Adds the service's methods to the method table.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let list: [(&'static str, Method); 3] = [
        ("GetBaseMaterialOverride", get_base_material_override),
        ("SetBaseMaterialOverride", set_base_material_override),
        ("GetMaterialVariant", get_material_variant),
    ];
    for (name, method) in list {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            let id = args.this()?;
            if !s.model.borrow().is_a(id, CLASS).unwrap_or(false) {
                return fail(format!(
                    "Expected ':' not '.' calling member function {name}"
                ));
            }
            method(lua, &s, id, &args)
        })?;
        methods.raw_set(name, function)?;
    }
    Ok(())
}
