//! The methods of `EditableMesh` that do many things in one call.
//!
//! A batch stops at the first id that is wrong, and what came before it has been done,
//! as the public reference has it; removing faces and adding things does all or none.

use mlua::{IntoLuaMulti, Lua, MultiValue, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_mesh::{EditMesh, Given, Id, Kind};

use super::editable::{ask, change};
use super::editing::{each, each_in, given_of, id_of, list, plain, value_of};
use super::item;
use crate::runtime::call::{cannot_cast, fail, missing, or_fail, Args, Method};
use crate::runtime::Shared;

pub(super) const METHODS: &[(&str, Method)] = &[
    ("BatchAdd", add),
    ("BatchRemove", remove),
    ("BatchGetValues", get_values),
    ("BatchSetValues", set_values),
    ("BatchGetFaceAttributes", get_of_faces),
    ("BatchSetFaceAttributes", set_of_faces),
    ("BatchGetVertexAttributes", get_of_vertices),
    ("BatchGetVertexFaceAttributes", get_of_corners),
    ("BatchSetVertexFaceAttributes", set_of_corners),
];

/// The kind of thing an argument that is a `MeshAttribute` names.
fn kind(s: &Shared, args: &Args, n: usize) -> mlua::Result<Kind> {
    let Some(Value::Enum(item)) = item(s, args.get(n), "MeshAttribute")? else {
        return missing(n);
    };
    let found = Kind::ALL.get(item.value as usize);
    found
        .copied()
        .map_or_else(|| cannot_cast(args.get(n), "MeshAttribute"), Ok)
}

fn as_long(a: usize, b: usize) -> mlua::Result<()> {
    if a == b {
        Ok(())
    } else {
        fail("the arrays must be of the same length")
    }
}

/// The one kind every id is of.
fn one_kind(ids: &[Id]) -> mlua::Result<Option<Kind>> {
    let first = ids.first().and_then(|id| id.kind());
    if ids.iter().any(|id| id.kind() != first) {
        return fail("the ids must all be of one kind");
    }
    Ok(first)
}

fn lists(lua: &Lua, all: &[Vec<Id>]) -> mlua::Result<MultiValue> {
    let out = lua.create_table()?;
    for ids in all {
        out.raw_push(list(lua, ids)?)?;
    }
    out.into_lua_multi(lua)
}

fn id_lists(args: &Args, n: usize) -> mlua::Result<Vec<Vec<Id>>> {
    each(args, n, |inner| match inner {
        LuaValue::Table(inner) => each_in(inner, id_of),
        other => cannot_cast(other, "Array"),
    })
}

fn add(lua: &Lua, s: &Shared, this: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let kind = kind(s, args, 1)?;
    let mut made = Vec::new();
    // Tried on a copy, so that one that cannot be added leaves none.
    let mut tried = ask(s, this, EditMesh::clone)?;
    if kind == Kind::Face {
        for ids in id_lists(args, 2)? {
            made.push(or_fail(tried.add_face(&ids))?);
        }
    } else {
        let values = each(args, 2, given_of)?;
        let alphas = match args.get(3) {
            LuaValue::Nil => vec![1.0; values.len()],
            _ => each(args, 3, plain)?,
        };
        as_long(values.len(), alphas.len())?;
        for (value, alpha) in values.into_iter().zip(alphas) {
            made.push(or_fail(match (kind, value) {
                (Kind::Vertex, Given::Vector(at)) => tried.add_vertex(at),
                (Kind::Normal, Given::Vector(normal)) => tried.add_normal(Some(normal)),
                (Kind::Uv, Given::Uv(uv)) => tried.add_uv(uv),
                (Kind::Color, Given::Color(color)) => tried.add_color(color, alpha),
                _ => Err("the values are not of the kind to add".to_owned()),
            })?);
        }
    }
    change(s, this, |mesh| {
        *mesh = tried;
        Ok(())
    })?;
    list(lua, &made)?.into_lua_multi(lua)
}

fn remove(lua: &Lua, s: &Shared, this: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let faces = each(args, 1, id_of)?;
    change(s, this, |mesh| mesh.remove_faces(&faces))?;
    ().into_lua_multi(lua)
}

fn get_values(lua: &Lua, s: &Shared, this: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let ids = each(args, 1, id_of)?;
    let kind = one_kind(&ids)?;
    let values = ask(s, this, |mesh| {
        ids.iter()
            .map(|id| mesh.value(*id))
            .collect::<Result<Vec<_>, _>>()
    })?;
    let out = lua.create_table()?;
    for value in or_fail(values)? {
        out.raw_push(s.to_lua(lua, &value_of(value))?)?;
    }
    if kind != Some(Kind::Color) {
        return out.into_lua_multi(lua);
    }
    let alphas = ask(s, this, |mesh| {
        ids.iter()
            .map(|id| mesh.alpha(*id))
            .collect::<Result<Vec<_>, _>>()
    })?;
    (out, or_fail(alphas)?).into_lua_multi(lua)
}

fn set_values(lua: &Lua, s: &Shared, this: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let ids = each(args, 1, id_of)?;
    let kind = one_kind(&ids)?;
    let values = match args.get(2) {
        LuaValue::Nil if ids.is_empty() || kind == Some(Kind::Normal) => {
            vec![Given::Auto; ids.len()]
        }
        _ => each(args, 2, given_of)?,
    };
    as_long(ids.len(), values.len())?;
    let same =
        |pair: &[Given]| std::mem::discriminant(&pair[0]) == std::mem::discriminant(&pair[1]);
    if !values.windows(2).all(same) {
        return fail("the values must all be of one type");
    }
    change(s, this, |mesh| {
        let mut pairs = ids.iter().zip(values);
        pairs.try_for_each(|(id, value)| mesh.set_value(*id, value))
    })?;
    ().into_lua_multi(lua)
}

/// What a batch asks of each id, for the kind its first argument names.
fn get_each(
    lua: &Lua,
    s: &Shared,
    this: InstanceId,
    args: &Args,
    of: fn(&EditMesh, Id, Kind) -> Result<Vec<Id>, String>,
) -> mlua::Result<MultiValue> {
    let (kind, ids) = (kind(s, args, 1)?, each(args, 2, id_of)?);
    let found = ask(s, this, |mesh| {
        ids.iter()
            .map(|id| of(mesh, *id, kind))
            .collect::<Result<Vec<_>, _>>()
    })?;
    lists(lua, &or_fail(found)?)
}

fn get_of_faces(lua: &Lua, s: &Shared, this: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    get_each(lua, s, this, args, EditMesh::face_ids)
}

fn get_of_vertices(
    lua: &Lua,
    s: &Shared,
    this: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    get_each(lua, s, this, args, EditMesh::vertex_ids)
}

fn set_of_faces(lua: &Lua, s: &Shared, this: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (faces, given) = (each(args, 1, id_of)?, id_lists(args, 2)?);
    as_long(faces.len(), given.len())?;
    one_kind(&given.concat())?;
    change(s, this, |mesh| {
        let mut pairs = faces.iter().zip(&given);
        pairs.try_for_each(|(face, ids)| mesh.set_face_ids(*face, ids))
    })?;
    ().into_lua_multi(lua)
}

fn get_of_corners(
    lua: &Lua,
    s: &Shared,
    this: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let kind = kind(s, args, 1)?;
    let (vertices, faces) = (each(args, 2, id_of)?, each(args, 3, id_of)?);
    as_long(vertices.len(), faces.len())?;
    let found = ask(s, this, |mesh| {
        let pairs = vertices.iter().zip(&faces);
        let found = pairs.map(|(vertex, face)| mesh.corner_id(*vertex, *face, kind));
        found.collect::<Result<Vec<_>, _>>()
    })?;
    list(lua, &or_fail(found)?)?.into_lua_multi(lua)
}

fn set_of_corners(
    lua: &Lua,
    s: &Shared,
    this: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (vertices, faces) = (each(args, 1, id_of)?, each(args, 2, id_of)?);
    let given = each(args, 3, id_of)?;
    as_long(vertices.len(), faces.len())?;
    as_long(vertices.len(), given.len())?;
    let kind = one_kind(&given)?.unwrap_or(Kind::Normal);
    change(s, this, |mesh| {
        let mut corners = vertices.iter().zip(&faces).zip(&given);
        corners.try_for_each(|((vertex, face), id)| mesh.set_corner_id(*vertex, *face, kind, *id))
    })?;
    ().into_lua_multi(lua)
}
