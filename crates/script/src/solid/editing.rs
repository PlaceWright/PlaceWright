//! The methods of `EditableMesh`. What each does to the mesh is
//! [`EditMesh`](placewright_mesh::EditMesh)'s; here, what they take and give.

use std::rc::Rc;

use mlua::{IntoLua, IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_mesh::{EditMesh, Frame, Given, Id, Kind, NewBone, Spot};

use super::batches;
use super::editable::{ask, change, CLASS};
use super::{facs, flag, number};
use crate::runtime::call::{add_methods, cannot_cast, fail, missing, or_fail, Args, Method};
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let all = METHODS.iter().chain(batches::METHODS).chain(facs::METHODS);
    all.map(|(name, _)| (*name, CLASS))
}

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, CLASS, METHODS)?;
    add_methods(lua, shared, raw, CLASS, batches::METHODS)?;
    add_methods(lua, shared, raw, CLASS, facs::METHODS)
}

// ----- What methods take and give -----

pub(super) fn id_of(given: &LuaValue) -> mlua::Result<Id> {
    match given {
        LuaValue::Integer(n) if *n >= 0 => Ok(Id(*n as u64)),
        LuaValue::Number(n) if *n >= 0.0 => Ok(Id(*n as u64)),
        _ => cannot_cast(given, "int64"),
    }
}

pub(super) fn id(args: &Args, n: usize) -> mlua::Result<Id> {
    match args.get(n) {
        LuaValue::Nil => missing(n),
        given => id_of(given),
    }
}

/// The bone an argument names, `None` for 0.
fn parent(given: &LuaValue) -> mlua::Result<Option<Id>> {
    match given {
        LuaValue::Nil => Ok(None),
        given => id_of(given).map(|id| (id.0 != 0).then_some(id)),
    }
}

/// Each value of an argument that is an array.
pub(super) fn each<T>(
    args: &Args,
    n: usize,
    of: impl Fn(&LuaValue) -> mlua::Result<T>,
) -> mlua::Result<Vec<T>> {
    match args.get(n) {
        LuaValue::Nil => missing(n),
        LuaValue::Table(table) => each_in(table, of),
        given => cannot_cast(given, "Array"),
    }
}

pub(super) fn each_in<T>(
    table: &Table,
    of: impl Fn(&LuaValue) -> mlua::Result<T>,
) -> mlua::Result<Vec<T>> {
    let values = table.sequence_values::<LuaValue>();
    values.map(|value| of(&value?)).collect()
}

pub(super) fn plain(given: &LuaValue) -> mlua::Result<f32> {
    match given {
        LuaValue::Integer(n) => Ok(*n as f32),
        LuaValue::Number(n) => Ok(*n as f32),
        _ => cannot_cast(given, "float"),
    }
}

/// What a script gives a vertex or an attribute: a place, coordinates, a colour or how
/// solid one is.
pub(super) fn given_of(given: &LuaValue) -> mlua::Result<Given> {
    match from_lua(given) {
        Ok(Value::Vector3(v)) => Ok(Given::Vector(v)),
        Ok(Value::Vector2(uv)) => Ok(Given::Uv(uv)),
        Ok(Value::Color3(color)) => Ok(Given::Color(color)),
        Ok(Value::Number(alpha)) => Ok(Given::Alpha(alpha as f32)),
        _ => fail("a Vector3, a Vector2, a Color3 or a number was expected"),
    }
}

fn color(args: &Args, n: usize) -> mlua::Result<[f32; 3]> {
    match from_lua(args.get(n)) {
        Ok(Value::Color3(color)) => Ok(color),
        Ok(Value::Nil) => missing(n),
        _ => cannot_cast(args.get(n), "Color3"),
    }
}

fn uv(args: &Args, n: usize) -> mlua::Result<[f32; 2]> {
    match from_lua(args.get(n)) {
        Ok(Value::Vector2(uv)) => Ok(uv),
        Ok(Value::Nil) => missing(n),
        _ => cannot_cast(args.get(n), "Vector2"),
    }
}

pub(super) fn frame(frame: CFrame) -> Frame {
    Frame {
        position: frame.position,
        rotation: frame.rotation,
    }
}

pub(super) fn cframe(frame: Frame) -> CFrame {
    CFrame {
        position: frame.position,
        rotation: frame.rotation,
    }
}

pub(super) fn value_of(given: Given) -> Value {
    match given {
        Given::Vector(v) => Value::Vector3(v),
        Given::Uv(uv) => Value::Vector2(uv),
        Given::Color(color) => Value::Color3(color),
        Given::Alpha(alpha) => Value::Number(f64::from(alpha)),
        Given::Auto => Value::Nil,
    }
}

pub(super) fn told(id: Id) -> f64 {
    id.0 as f64
}

pub(super) fn list(lua: &Lua, ids: &[Id]) -> mlua::Result<LuaValue> {
    lua.create_sequence_from(ids.iter().map(|id| told(*id)))?
        .into_lua(lua)
}

pub(super) fn none(lua: &Lua) -> mlua::Result<MultiValue> {
    ().into_lua_multi(lua)
}

/// A method that changes one thing by its id.
macro_rules! sets {
    (|$mesh:ident, $id:ident, $args:ident| $work:expr) => {
        |lua, s, this, $args| {
            let $id = id($args, 1)?;
            change(s, this, |$mesh| $work)?;
            none(lua)
        }
    };
}

/// A method that gives a list of ids.
macro_rules! lists {
    (|$mesh:ident| $work:expr) => {
        |lua, s, this, _| {
            let found: Vec<Id> = ask(s, this, |$mesh| $work)?;
            list(lua, &found)?.into_lua_multi(lua)
        }
    };
    (|$mesh:ident, $id:ident| $work:expr) => {
        |lua, s, this, args| {
            let $id = id(args, 1)?;
            let found: Vec<Id> = or_fail(ask(s, this, |$mesh| $work)?)?;
            list(lua, &found)?.into_lua_multi(lua)
        }
    };
}

/// A method that reads what a vertex or an attribute of one kind is.
macro_rules! reads {
    ($kind:expr) => {
        |lua, s, this, args| {
            let id = of_kind(id(args, 1)?, $kind)?;
            let given = or_fail(ask(s, this, |mesh| mesh.value(id))?)?;
            s.to_lua(lua, &value_of(given))?.into_lua_multi(lua)
        }
    };
}

/// A method that gives one corner's attribute.
macro_rules! corner {
    ($kind:expr) => {
        |lua, s, this, args| {
            let (vertex, face) = (id(args, 1)?, id(args, 2)?);
            let found = or_fail(ask(s, this, |mesh| mesh.corner_id(vertex, face, $kind))?)?;
            told(found).into_lua_multi(lua)
        }
    };
}

/// A method that gives one corner another attribute.
macro_rules! set_corner {
    ($kind:expr) => {
        |lua, s, this, args| {
            let (vertex, face, to) = (id(args, 1)?, id(args, 2)?, id(args, 3)?);
            change(s, this, |mesh| mesh.set_corner_id(vertex, face, $kind, to))?;
            none(lua)
        }
    };
}

/// A method that gives every corner of a face another vertex or attribute.
macro_rules! set_face {
    ($kind:expr) => {
        |lua, s, this, args| {
            let (face, ids) = (id(args, 1)?, each(args, 2, id_of)?);
            change(s, this, |mesh| mesh.set_face_ids_of(face, $kind, &ids))?;
            none(lua)
        }
    };
}

fn of_kind(id: Id, kind: Kind) -> mlua::Result<Id> {
    if id.kind() == Some(kind) {
        Ok(id)
    } else {
        fail(format!("{} is not an id of that kind", id.told()))
    }
}

/// What a point of the surface is told as: its face, the place, how much of it is each
/// of three vertices, and those.
fn spot(lua: &Lua, s: &Shared, spot: Option<Spot>) -> mlua::Result<MultiValue> {
    let Some(spot) = spot else {
        return LuaValue::Nil.into_lua_multi(lua);
    };
    let at = s.to_lua(lua, &Value::Vector3(spot.at))?;
    let shares = s.to_lua(lua, &Value::Vector3(spot.shares))?;
    (told(spot.face), at, shares, list(lua, &spot.vertices)?).into_lua_multi(lua)
}

fn add_face(mesh: &mut EditMesh, ids: &[Id]) -> Result<f64, String> {
    mesh.add_face(ids).map(told)
}

fn new_bone(given: &LuaValue) -> mlua::Result<NewBone> {
    let LuaValue::Table(given) = given else {
        return cannot_cast(given, "Dictionary");
    };
    let name: LuaValue = given.raw_get("Name")?;
    let LuaValue::String(name) = &name else {
        return cannot_cast(&name, "string");
    };
    let rest: LuaValue = given.raw_get("CFrame")?;
    let rest = match from_lua(&rest) {
        Ok(Value::Nil) => Frame::IDENTITY,
        Ok(Value::CFrame(rest)) => frame(rest),
        _ => return cannot_cast(&rest, "CoordinateFrame"),
    };
    // As a number, a bone's id is whole.
    let above = number(given, "ParentId")?.map(|n| Id(n.max(0.0) as u64));
    Ok(NewBone {
        name: name.to_string_lossy(),
        parent: above.filter(|id| id.0 != 0),
        rest,
        is_virtual: flag(given, "Virtual", false)?,
    })
}

const METHODS: &[(&str, Method)] = &[
    // Adding.
    ("AddVertex", |lua, s, this, args| {
        let at = args.cast_vector3(1)?;
        told(change(s, this, |mesh| mesh.add_vertex(at))?).into_lua_multi(lua)
    }),
    ("AddNormal", |lua, s, this, args| {
        let normal = match args.get(1) {
            LuaValue::Nil => None,
            _ => Some(args.cast_vector3(1)?),
        };
        told(change(s, this, |mesh| mesh.add_normal(normal))?).into_lua_multi(lua)
    }),
    ("AddColor", |lua, s, this, args| {
        let (color, alpha) = (color(args, 1)?, args.cast_number(2)? as f32);
        told(change(s, this, |mesh| mesh.add_color(color, alpha))?).into_lua_multi(lua)
    }),
    ("AddUV", |lua, s, this, args| {
        let uv = uv(args, 1)?;
        told(change(s, this, |mesh| mesh.add_uv(uv))?).into_lua_multi(lua)
    }),
    ("AddTriangle", |lua, s, this, args| {
        let ids = [id(args, 1)?, id(args, 2)?, id(args, 3)?];
        change(s, this, |mesh| add_face(mesh, &ids))?.into_lua_multi(lua)
    }),
    ("AddFace", |lua, s, this, args| {
        let ids: mlua::Result<Vec<Id>> = args.rest(1).iter().map(id_of).collect();
        let ids = ids?;
        change(s, this, |mesh| add_face(mesh, &ids))?.into_lua_multi(lua)
    }),
    // Each value.
    ("GetPosition", reads!(Kind::Vertex)),
    ("GetNormal", reads!(Kind::Normal)),
    ("GetUV", reads!(Kind::Uv)),
    ("GetColor", reads!(Kind::Color)),
    ("GetColorAlpha", |lua, s, this, args| {
        let id = id(args, 1)?;
        or_fail(ask(s, this, |mesh| mesh.alpha(id))?)?.into_lua_multi(lua)
    }),
    ("SetPosition", |lua, s, this, args| {
        let (id, at) = (of_kind(id(args, 1)?, Kind::Vertex)?, args.cast_vector3(2)?);
        change(s, this, |mesh| mesh.set_value(id, Given::Vector(at)))?;
        none(lua)
    }),
    ("SetNormal", |lua, s, this, args| {
        let (id, normal) = (of_kind(id(args, 1)?, Kind::Normal)?, args.cast_vector3(2)?);
        change(s, this, |mesh| mesh.set_value(id, Given::Vector(normal)))?;
        none(lua)
    }),
    ("SetUV", |lua, s, this, args| {
        let (id, uv) = (id(args, 1)?, uv(args, 2)?);
        change(s, this, |mesh| mesh.set_value(id, Given::Uv(uv)))?;
        none(lua)
    }),
    ("SetColor", |lua, s, this, args| {
        let (id, color) = (id(args, 1)?, color(args, 2)?);
        change(s, this, |mesh| mesh.set_value(id, Given::Color(color)))?;
        none(lua)
    }),
    ("SetColorAlpha", |lua, s, this, args| {
        let (id, alpha) = (id(args, 1)?, args.cast_number(2)? as f32);
        change(s, this, |mesh| mesh.set_value(id, Given::Alpha(alpha)))?;
        none(lua)
    }),
    (
        "ResetNormal",
        sets!(|mesh, id, _args| mesh.set_value(id, Given::Auto)),
    ),
    // All of a kind.
    ("GetVertices", lists!(|mesh| mesh.ids(Kind::Vertex))),
    ("GetNormals", lists!(|mesh| mesh.ids(Kind::Normal))),
    ("GetUVs", lists!(|mesh| mesh.ids(Kind::Uv))),
    ("GetColors", lists!(|mesh| mesh.ids(Kind::Color))),
    ("GetFaces", lists!(|mesh| mesh.ids(Kind::Face))),
    ("GetBones", lists!(|mesh| mesh.ids(Kind::Bone))),
    // What each corner of a face has.
    (
        "GetFaceVertices",
        lists!(|mesh, id| mesh.face_ids(id, Kind::Vertex)),
    ),
    (
        "GetFaceNormals",
        lists!(|mesh, id| mesh.face_ids(id, Kind::Normal)),
    ),
    ("GetFaceUVs", lists!(|mesh, id| mesh.face_ids(id, Kind::Uv))),
    (
        "GetFaceColors",
        lists!(|mesh, id| mesh.face_ids(id, Kind::Color)),
    ),
    ("SetFaceVertices", set_face!(Kind::Vertex)),
    ("SetFaceNormals", set_face!(Kind::Normal)),
    ("SetFaceUVs", set_face!(Kind::Uv)),
    ("SetFaceColors", set_face!(Kind::Color)),
    ("GetVertexFaceNormal", corner!(Kind::Normal)),
    ("GetVertexFaceUV", corner!(Kind::Uv)),
    ("GetVertexFaceColor", corner!(Kind::Color)),
    ("SetVertexFaceNormal", set_corner!(Kind::Normal)),
    ("SetVertexFaceUV", set_corner!(Kind::Uv)),
    ("SetVertexFaceColor", set_corner!(Kind::Color)),
    // What has what.
    (
        "GetVertexFaces",
        lists!(|mesh, id| mesh.vertex_ids(id, Kind::Face)),
    ),
    (
        "GetVertexNormals",
        lists!(|mesh, id| mesh.vertex_ids(id, Kind::Normal)),
    ),
    (
        "GetVertexUVs",
        lists!(|mesh, id| mesh.vertex_ids(id, Kind::Uv)),
    ),
    (
        "GetVertexColors",
        lists!(|mesh, id| mesh.vertex_ids(id, Kind::Color)),
    ),
    (
        "GetFacesWithAttribute",
        lists!(|mesh, id| mesh.faces_with(id)),
    ),
    ("GetFacesWithNormal", lists!(|mesh, id| mesh.faces_with(id))),
    ("GetFacesWithUV", lists!(|mesh, id| mesh.faces_with(id))),
    ("GetFacesWithColor", lists!(|mesh, id| mesh.faces_with(id))),
    (
        "GetVerticesWithAttribute",
        lists!(|mesh, id| mesh.vertices_with(id)),
    ),
    (
        "GetVerticesWithNormal",
        lists!(|mesh, id| mesh.vertices_with(id)),
    ),
    (
        "GetVerticesWithUV",
        lists!(|mesh, id| mesh.vertices_with(id)),
    ),
    (
        "GetVerticesWithColor",
        lists!(|mesh, id| mesh.vertices_with(id)),
    ),
    (
        "GetAdjacentFaces",
        lists!(|mesh, id| mesh.adjacent_faces(id)),
    ),
    (
        "GetAdjacentVertices",
        lists!(|mesh, id| mesh.adjacent_vertices(id)),
    ),
    // The whole of it.
    ("GetSize", |lua, s, this, _| {
        let (_, size) = ask(s, this, EditMesh::extents)?;
        s.to_lua(lua, &Value::Vector3(size))?.into_lua_multi(lua)
    }),
    ("GetCenter", |lua, s, this, _| {
        let (middle, _) = ask(s, this, EditMesh::extents)?;
        s.to_lua(lua, &Value::Vector3(middle))?.into_lua_multi(lua)
    }),
    (
        "RemoveFace",
        sets!(|mesh, id, _args| mesh.remove_faces(&[id])),
    ),
    ("RemoveUnused", |lua, s, this, _| {
        let gone = change(s, this, EditMesh::remove_unused)?;
        list(lua, &gone)?.into_lua_multi(lua)
    }),
    ("Clear", |lua, s, this, _| {
        change(s, this, EditMesh::clear)?;
        none(lua)
    }),
    ("Triangulate", |lua, s, this, _| {
        change(s, this, EditMesh::triangulate)?;
        none(lua)
    }),
    ("MergeVertices", |lua, s, this, args| {
        let within = args.cast_number(1)? as f32;
        let gone = change(s, this, |mesh| mesh.merge_vertices(within))?;
        let map = lua.create_table()?;
        for (old, new) in gone {
            map.raw_set(told(old), told(new))?;
        }
        map.into_lua_multi(lua)
    }),
    ("IdDebugString", |lua, _, _, args| {
        id(args, 1)?.told().into_lua_multi(lua)
    }),
    // Where things are.
    ("FindClosestPointOnSurface", |lua, s, this, args| {
        let point = args.cast_vector3(1)?;
        spot(lua, s, ask(s, this, |mesh| mesh.closest_on_surface(point))?)
    }),
    ("RaycastLocal", |lua, s, this, args| {
        let (from, along) = (args.cast_vector3(1)?, args.cast_vector3(2)?);
        spot(lua, s, ask(s, this, |mesh| mesh.raycast(from, along))?)
    }),
    ("FindClosestVertex", |lua, s, this, args| {
        let point = args.cast_vector3(1)?;
        let found = ask(s, this, |mesh| mesh.closest_vertex(point))?;
        found.map(told).into_lua_multi(lua)
    }),
    ("FindVerticesWithinSphere", |lua, s, this, args| {
        let (middle, radius) = (args.cast_vector3(1)?, args.cast_number(2)? as f32);
        let found = ask(s, this, |mesh| mesh.vertices_within(middle, radius))?;
        list(lua, &found)?.into_lua_multi(lua)
    }),
    // The skeleton.
    ("AddBone", |lua, s, this, args| {
        let bone = new_bone(args.get(1))?;
        told(change(s, this, |mesh| mesh.add_bone(bone))?).into_lua_multi(lua)
    }),
    ("RemoveBone", sets!(|mesh, id, _args| mesh.remove_bone(id))),
    ("GetBoneByName", |lua, s, this, args| {
        let name = args.cast_string(1)?;
        told(or_fail(ask(s, this, |mesh| mesh.bone_named(&name))?)?).into_lua_multi(lua)
    }),
    ("GetBoneName", |lua, s, this, args| {
        let id = id(args, 1)?;
        or_fail(ask(s, this, |mesh| mesh.bone_name(id))?)?.into_lua_multi(lua)
    }),
    ("SetBoneName", |lua, s, this, args| {
        let (id, name) = (id(args, 1)?, args.cast_string(2)?);
        change(s, this, |mesh| mesh.set_bone_name(id, &name))?;
        none(lua)
    }),
    ("GetBoneParent", |lua, s, this, args| {
        let id = id(args, 1)?;
        let above = or_fail(ask(s, this, |mesh| mesh.bone_parent(id))?)?;
        above.map_or(0.0, told).into_lua_multi(lua)
    }),
    ("SetBoneParent", |lua, s, this, args| {
        let (id, above) = (id(args, 1)?, parent(args.get(2))?);
        change(s, this, |mesh| mesh.set_bone_parent(id, above))?;
        none(lua)
    }),
    ("GetBoneCFrame", |lua, s, this, args| {
        let id = id(args, 1)?;
        let rest = or_fail(ask(s, this, |mesh| mesh.bone_rest(id))?)?;
        s.to_lua(lua, &Value::CFrame(cframe(rest)))?
            .into_lua_multi(lua)
    }),
    ("SetBoneCFrame", |lua, s, this, args| {
        let (id, rest) = (id(args, 1)?, frame(args.cast_cframe(2)?));
        change(s, this, |mesh| mesh.set_bone_rest(id, rest))?;
        none(lua)
    }),
    ("GetBoneIsVirtual", |lua, s, this, args| {
        let id = id(args, 1)?;
        or_fail(ask(s, this, |mesh| mesh.bone_is_virtual(id))?)?.into_lua_multi(lua)
    }),
    ("SetBoneIsVirtual", |lua, s, this, args| {
        let (id, is) = (id(args, 1)?, matches!(args.get(2), LuaValue::Boolean(true)));
        change(s, this, |mesh| mesh.set_bone_is_virtual(id, is))?;
        none(lua)
    }),
    ("GetVertexBones", lists!(|mesh, id| mesh.vertex_bones(id))),
    ("GetVertexBoneWeights", |lua, s, this, args| {
        let id = id(args, 1)?;
        let weights = or_fail(ask(s, this, |mesh| mesh.vertex_weights(id))?)?;
        weights.into_lua_multi(lua)
    }),
    ("SetVertexBones", |lua, s, this, args| {
        let (id, bones) = (id(args, 1)?, each(args, 2, id_of)?);
        change(s, this, |mesh| mesh.set_vertex_bones(id, &bones))?;
        none(lua)
    }),
    ("SetVertexBoneWeights", |lua, s, this, args| {
        let (id, weights) = (id(args, 1)?, each(args, 2, plain)?);
        change(s, this, |mesh| mesh.set_vertex_weights(id, &weights))?;
        none(lua)
    }),
];
