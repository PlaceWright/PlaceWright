//! What scripts make of content: a part of a mesh, an `EditableMesh`, an
//! `EditableImage`, and content of the running game. `MeshPart:ApplyMesh` takes what the
//! first of them makes. Decals and surfaces are in `decals`.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_classdata::Record;
use placewright_core::made::DRAWN;
use placewright_core::{InstanceId, Value};
use placewright_mesh::EditMesh;
use placewright_solid::{apply_mesh, mesh_part, read_mesh, Options};

use super::image::{self, pair_of};
use super::{add_waiting, editable, flag, item, options, single, table, Try, ASSETS, INSERTS};
use crate::characters::wraps::{deformed_mesh, DEFORMER};
use crate::runtime::call::{add_methods, cannot_cast, fail, instance_of, or_fail, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const METHODS: &[(&str, &str)] = &[
    ("ApplyMesh", "MeshPart"),
    ("CreateMeshPartAsync", ASSETS),
    ("CreateMeshPartAsync", INSERTS),
    ("CreateEditableMesh", ASSETS),
    ("CreateEditableMeshAsync", ASSETS),
    ("CreateDataModelContentAsync", ASSETS),
    ("CreateEditableImage", ASSETS),
    ("CreateEditableImageAsync", ASSETS),
];

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let own = &[ASSETS];
    add_waiting(
        lua,
        shared,
        raw,
        "CreateMeshPartAsync",
        &[ASSETS, INSERTS],
        create_part,
    )?;
    add_waiting(
        lua,
        shared,
        raw,
        "CreateEditableImageAsync",
        own,
        create_image,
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
        &[
            ("CreateEditableMesh", create_blank),
            ("CreateEditableImage", create_blank_image),
        ],
    )?;
    add_methods(lua, shared, raw, "MeshPart", &[("ApplyMesh", apply)])
}

/// Where what an argument that is a `Content` stands for is.
#[derive(Clone)]
pub(crate) enum Source {
    File(Rc<str>),
    /// The `EditableMesh` that edits it.
    Edited(InstanceId),
    /// The `EditableImage` that draws it.
    Drawn(InstanceId),
}

impl Source {
    /// The image it is, or the failure that it is none.
    pub(super) fn image(self) -> mlua::Result<image::From> {
        match self {
            Source::File(name) => Ok(image::From::File(name)),
            Source::Drawn(id) => Ok(image::From::Drawn(id)),
            Source::Edited(_) => fail("the content is of an object that is no image"),
        }
    }
}

/// What an argument that is a `Content` stands for. A text is taken for one.
pub(crate) fn source(s: &Shared, given: &LuaValue) -> mlua::Result<Option<Source>> {
    match from_lua(given) {
        Ok(Value::Nil | Value::Content(None)) => Ok(None),
        Ok(Value::Content(Some(name)) | Value::String(name)) => {
            Ok(Some(match editable::editor_of(s, &name) {
                Some(editor) if name.starts_with(DRAWN) => Source::Drawn(editor),
                Some(editor) => Source::Edited(editor),
                None => Source::File(placewright_core::value::asset::canonical(&name).into()),
            }))
        }
        Ok(value) => match Record::of(&value) {
            Some(Record::ContentObject(id)) => Ok(Some(Source::Edited(*id))),
            _ => cannot_cast(given, "Content"),
        },
        Err(_) => cannot_cast(given, "Content"),
    }
}

fn create_part(s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<Try> {
    let Some(source) = source(s, args.get(1))? else {
        return cannot_cast(args.get(1), "Content");
    };
    let options = if s.model.borrow().is_a(id, INSERTS) == Ok(true) {
        // `InsertService` takes the two apart from any table.
        Options {
            collision: item(s, args.get(2), "CollisionFidelity")?,
            render: item(s, args.get(3), "RenderFidelity")?,
            ..Options::default()
        }
    } else {
        options(s, args.get(2))?
    };
    Ok(single(move |lua, s| {
        let name = match &source {
            Source::File(name) => name.clone(),
            Source::Edited(editor) => editable::show(s, *editor)?,
            Source::Drawn(_) => return fail(NO_MESH),
        };
        let made = or_fail(mesh_part(&mut s.model.borrow_mut(), &name, &options))?;
        made.map(|part| s.instance(lua, part)).transpose()
    }))
}

pub(crate) const NO_MESH: &str = "the content is of an object that is no mesh";

fn create_blank_image(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let size = match table(args.get(1))? {
        Some(options) => match options.raw_get("Size")? {
            LuaValue::Nil => None,
            given => Some(pair_of(&given)?),
        },
        None => None,
    };
    let made = image::create_blank(s, size)?;
    s.instance(lua, made)?.into_lua_multi(lua)
}

fn create_image(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let Some(source) = source(s, args.get(1))? else {
        return fail("the content is of no image");
    };
    let from = source.image()?;
    table(args.get(2))?;
    Ok(single(move |lua, s| {
        let made = image::copy(s, &from)?;
        made.map(|made| s.instance(lua, made)).transpose()
    }))
}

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
            Source::Drawn(_) => return fail(NO_MESH),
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
    let Some(source @ (Source::Edited(_) | Source::Drawn(_))) = source(s, args.get(1))? else {
        return fail("the content has to be of an EditableMesh or an EditableImage");
    };
    Ok(Box::new(move |lua, s| {
        let name = match source {
            Source::Drawn(id) => image::freeze(s, id)?,
            Source::Edited(id) => editable::freeze(s, id)?,
            Source::File(_) => return Ok(None),
        };
        let result = Value::enum_item("CreateContentResult", SUCCESS);
        let made = [result, Value::Content(Some(name))];
        let made: mlua::Result<_> = made.iter().map(|value| s.to_lua(lua, value)).collect();
        made.map(Some)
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
