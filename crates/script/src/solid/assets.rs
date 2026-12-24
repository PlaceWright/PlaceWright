//! What scripts make of content: a part of a mesh, a `SurfaceAppearance`, and content
//! of the running game, which an `EditableMesh` changes. `MeshPart:ApplyMesh` takes what the first of them makes.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_classdata::Record;
use placewright_core::{InstanceId, Value};
use placewright_mesh::EditMesh;
use placewright_solid::{apply_mesh, mesh_part, read_mesh};

use super::editable;
use super::{add_waiting, flag, options, single, table, Try, ASSETS};
use crate::characters::wraps::{deformed_mesh, DEFORMER};
use crate::runtime::call::{add_methods, cannot_cast, fail, instance_of, or_fail, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const METHODS: &[(&str, &str)] = &[
    ("ApplyMesh", "MeshPart"),
    ("CreateMeshPartAsync", ASSETS),
    ("CreateEditableMesh", ASSETS),
    ("CreateEditableMeshAsync", ASSETS),
    ("CreateDataModelContentAsync", ASSETS),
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
    add_waiting(
        lua,
        shared,
        raw,
        "CreateEditableMeshAsync",
        &[ASSETS, DEFORMER],
        create_editable,
    )?;
    add_waiting(
        lua,
        shared,
        raw,
        "CreateDataModelContentAsync",
        own,
        create_content,
    )?;
    add_methods(
        lua,
        shared,
        raw,
        ASSETS,
        &[("CreateEditableMesh", create_blank)],
    )?;
    add_methods(lua, shared, raw, "MeshPart", &[("ApplyMesh", apply)])
}

/// Where the mesh an argument that is a `Content` stands for is.
#[derive(Clone)]
pub(crate) enum Source {
    File(Rc<str>),
    /// The `EditableMesh` that edits it.
    Edited(InstanceId),
}

/// What an argument that is a `Content` stands for. A text is taken for one.
pub(crate) fn source(s: &Shared, given: &LuaValue) -> mlua::Result<Option<Source>> {
    match from_lua(given) {
        Ok(Value::Nil | Value::Content(None)) => Ok(None),
        Ok(Value::Content(Some(name)) | Value::String(name)) => {
            let editor = editable::editor_of(s, &name);
            Ok(Some(editor.map_or_else(
                || Source::File(placewright_core::value::asset::canonical(&name).into()),
                Source::Edited,
            )))
        }
        Ok(value) => match Record::of(&value) {
            Some(Record::ContentObject(id)) => Ok(Some(Source::Edited(*id))),
            _ => cannot_cast(given, "Content"),
        },
        Err(_) => cannot_cast(given, "Content"),
    }
}

/// The name of the file an argument that is a `Content` names.
fn named(s: &Shared, given: &LuaValue) -> mlua::Result<Option<Rc<str>>> {
    match source(s, given)? {
        None => Ok(None),
        Some(Source::File(name)) => Ok(Some(name)),
        Some(Source::Edited(_)) => fail("content that is an object cannot be used here yet"),
    }
}

fn create_part(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let Some(source) = source(s, args.get(1))? else {
        return cannot_cast(args.get(1), "Content");
    };
    let options = options(s, args.get(2))?;
    Ok(single(move |lua, s| {
        let name = match &source {
            Source::File(name) => name.clone(),
            Source::Edited(editor) => editable::show(s, *editor)?,
        };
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

fn create_blank(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let made = editable::create(s, EditMesh::default())?;
    s.instance(lua, made)?.into_lua_multi(lua)
}

fn create_editable(s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<Try> {
    if s.model.borrow().is_a(id, DEFORMER) == Ok(true) {
        return Ok(deformed_mesh(id));
    }
    let Some(source) = source(s, args.get(1))? else {
        return cannot_cast(args.get(1), "Content");
    };
    let is_fixed = match table(args.get(2))? {
        Some(options) => flag(options, "FixedSize", true)?,
        None => true,
    };
    Ok(single(move |lua, s| {
        let taken = match &source {
            Source::Edited(editor) => Some(editable::copy_of(s, *editor)?),
            Source::File(name) => {
                let mesh = or_fail(read_mesh(&s.model.borrow(), name))?;
                let taken = mesh.map(|mesh| EditMesh::of_mesh(&mesh));
                or_fail(taken.transpose())?
            }
        };
        let Some(mut mesh) = taken else {
            return Ok(None);
        };
        mesh.set_fixed(is_fixed);
        let made = editable::create(s, mesh)?;
        s.instance(lua, made).map(Some)
    }))
}

/// `CreateContentResult.Success`.
const SUCCESS: u32 = 1;

fn create_content(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let Some(Source::Edited(editor)) = source(s, args.get(1))? else {
        return fail("the content has to be of an EditableMesh");
    };
    Ok(Box::new(move |lua, s| {
        let name = editable::freeze(s, editor)?;
        let result = Value::enum_item("CreateContentResult", SUCCESS);
        let made = [result, Value::Content(Some(name))];
        let made: mlua::Result<_> = made.iter().map(|value| s.to_lua(lua, value)).collect();
        made.map(Some)
    }))
}

fn create_appearance(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let LuaValue::Table(given) = args.get(1) else {
        return cannot_cast(args.get(1), "Dictionary");
    };
    let mut maps = Vec::new();
    for (key, property) in MAPS {
        if let Some(name) = named(s, &given.raw_get(key)?)? {
            maps.push((property, name));
        }
    }
    Ok(single(move |lua, s| {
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
