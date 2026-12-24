//! What scripts make of content: a part of a mesh, a `SurfaceAppearance`, and content
//! of the running game. `MeshPart:ApplyMesh` takes what the first of them makes.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_solid::{apply_mesh, mesh_part};

use super::{add_waiting, options, Try, ASSETS};
use crate::runtime::call::{add_methods, cannot_cast, instance_of, or_fail, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const METHODS: &[(&str, &str)] = &[
    ("ApplyMesh", "MeshPart"),
    ("CreateMeshPartAsync", ASSETS),
    ("CreateSurfaceAppearanceAsync", ASSETS),
];

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let own = &[ASSETS];
    add_waiting(lua, shared, raw, "CreateMeshPartAsync", own, create_part)?;
    add_waiting(
        lua,
        shared,
        raw,
        "CreateSurfaceAppearanceAsync",
        own,
        create_appearance,
    )?;
    add_methods(lua, shared, raw, "MeshPart", &[("ApplyMesh", apply)])
}

/// The name of the file an argument that is a `Content` names. A text is taken for one.
fn named(given: &LuaValue) -> mlua::Result<Option<Rc<str>>> {
    match from_lua(given) {
        Ok(Value::Nil | Value::Content(None)) => Ok(None),
        Ok(Value::Content(Some(name)) | Value::String(name)) => Ok(Some(
            placewright_core::value::asset::canonical(&name).into(),
        )),
        _ => cannot_cast(given, "Content"),
    }
}

fn create_part(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let Some(name) = named(args.get(1))? else {
        return cannot_cast(args.get(1), "Content");
    };
    let options = options(s, args.get(2))?;
    Ok(Box::new(move |lua, s| {
        let made = or_fail(mesh_part(&mut s.model.borrow_mut(), &name, &options))?;
        made.map(|part| s.instance(lua, part)).transpose()
    }))
}

/// The maps a `SurfaceAppearance` is made with, and the property each is.
const MAPS: [(&str, &str); 5] = [
    ("ColorMap", "ColorMapContent"),
    ("MetalnessMap", "MetalnessMapContent"),
    ("NormalMap", "NormalMapContent"),
    ("RoughnessMap", "RoughnessMapContent"),
    ("EmissiveMask", "EmissiveMaskContent"),
];

fn create_appearance(_: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let LuaValue::Table(given) = args.get(1) else {
        return cannot_cast(args.get(1), "Dictionary");
    };
    let mut maps = Vec::new();
    for (key, property) in MAPS {
        if let Some(name) = named(&given.raw_get(key)?)? {
            maps.push((property, name));
        }
    }
    Ok(Box::new(move |lua, s| {
        let made = {
            let mut model = s.model.borrow_mut();
            let made = or_fail(model.create("SurfaceAppearance"))?;
            for (property, name) in &maps {
                let content = Value::Content(Some(name.clone()));
                or_fail(model.set_unchecked(made, property, content))?;
            }
            made
        };
        s.instance(lua, made).map(Some)
    }))
}

fn apply(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let Some(source) = instance_of(args.get(1)) else {
        return cannot_cast(args.get(1), "Instance");
    };
    or_fail(apply_mesh(&mut s.model.borrow_mut(), id, source))?;
    flush_if_immediate(s);
    ().into_lua_multi(lua)
}
