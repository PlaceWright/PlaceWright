//! `BaseWrap` and those below it: where their cages are in the world, and what a
//! `WrapDeformer` makes of its part. What draws them is `placewright-scene`'s.

use std::rc::Rc;
use std::sync::Arc;

use mlua::{Lua, MultiValue, Table};
use placewright_classdata::Record;
use placewright_core::value::CFrame;
use placewright_core::{made, DataModel, InstanceId, Value};
use placewright_mesh::{Cage, EditMesh, Frame, Mesh, Reshape, Stretch};
use placewright_solid::read_mesh;

use super::{nothing, Methods};
use crate::runtime::call::{cannot_cast, fail, or_fail, Args};
use crate::runtime::Shared;
use crate::solid::assets::{source, Source, NO_MESH};
use crate::solid::{add_waiting, editable, single, Try};
use crate::values::from_lua;

pub(crate) const DEFORMER: &str = "WrapDeformer";
pub(crate) const CAGE: &str = "CageMeshContent";
pub(crate) const ORIGIN: &str = "CageOrigin";

pub(super) const METHODS: Methods = (DEFORMER, &[("SetCageMeshContent", set_cage)]);

/// The methods that wait.
pub(crate) const WAITING: [(&str, &str); 2] = [
    ("CreateEditableMeshAsync", DEFORMER),
    ("GetDeformedCFrameAsync", DEFORMER),
];

/// Where a cage is in the world: where its part is, and it on that.
pub(super) fn worked_out(model: &DataModel, id: InstanceId, property: &str) -> Option<Value> {
    let origin = match property {
        "CageOriginWorld" => ORIGIN,
        "ImportOriginWorld" => "ImportOrigin",
        "ReferenceOriginWorld" => "ReferenceOrigin",
        _ => return None,
    };
    let own = model.read(id).cframe(origin)?;
    let part = model.parent(id).ok()?;
    let part = part.and_then(|part| model.read(part).cframe("CFrame"));
    Some(Value::CFrame(part.map_or(own, |part| part * own)))
}

/// What a property that names a cage is set to by the content of an `EditableMesh`.
/// `None` for any other property or value.
pub(crate) fn mesh_shown(
    s: &Shared,
    property: &str,
    given: &mlua::Value,
) -> mlua::Result<Option<Value>> {
    let cages = [CAGE, "ReferenceMeshContent", "ReferenceCageMeshContent"];
    if !cages.contains(&property) {
        return Ok(None);
    }
    let editor = match from_lua(given).as_ref().ok().and_then(Record::of) {
        Some(Record::ContentObject(id)) => *id,
        _ => return Ok(None),
    };
    Ok(Some(Value::Content(Some(editable::show(s, editor)?))))
}

/// `WrapDeformer:SetCageMeshContent(content, cageOrigin?)`.
fn set_cage(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let content = match source(s, args.get(1))? {
        None => None,
        Some(Source::File(name)) => Some(name),
        Some(Source::Edited(editor)) => Some(editable::show(s, editor)?),
        Some(Source::Drawn(_)) => return fail(NO_MESH),
    };
    let origin = match from_lua(args.get(2)) {
        Ok(Value::Nil) => None,
        Ok(Value::CFrame(at)) => Some(at),
        _ => return cannot_cast(args.get(2), "CoordinateFrame"),
    };
    let mut model = s.model.borrow_mut();
    or_fail(model.set_unchecked(id, CAGE, Value::Content(content)))?;
    if let Some(at) = origin {
        or_fail(model.set_unchecked(id, ORIGIN, Value::CFrame(at)))?;
    }
    nothing()
}

/// Adds the method that waits and that no other class has. That of the other is
/// `AssetService`'s too, which adds it for both.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let [_, (name, _)] = WAITING;
    add_waiting(lua, shared, raw, name, &[DEFORMER], deformed)
}

/// `WrapDeformer:CreateEditableMeshAsync()`.
pub(crate) fn deformed_mesh(id: InstanceId) -> Try {
    single(move |lua, s| {
        let Some(deformed) = Deformed::of(s, id)? else {
            return Ok(None);
        };
        let mut mesh = match &deformed.reshape {
            Some(reshape) => reshape.mesh(&deformed.mesh, deformed.stretch),
            None => {
                let mut mesh = (*deformed.mesh).clone();
                for vertex in &mut mesh.vertices {
                    vertex.position = deformed.stretch.point(vertex.position);
                    vertex.normal = deformed.stretch.normal(vertex.normal);
                }
                mesh
            }
        };
        mesh.bones.clear();
        mesh.weights.clear();
        mesh.face.clear();
        let mut made = or_fail(EditMesh::of_mesh(&mesh))?;
        made.set_fixed(true);
        s.instance(lua, editable::create(s, made)?).map(Some)
    })
}

/// `WrapDeformer:GetDeformedCFrameAsync(originalCFrame)`.
fn deformed(_: &Shared, id: InstanceId, args: &Args) -> mlua::Result<Try> {
    let Ok(Value::CFrame(at)) = from_lua(args.get(1)) else {
        return cannot_cast(args.get(1), "CoordinateFrame");
    };
    Ok(single(move |lua, s| {
        let Some(deformed) = Deformed::of(s, id)? else {
            return Ok(None);
        };
        let reshape = deformed.reshape.as_ref();
        let to = reshape.map_or(at.position, |reshape| reshape.point(at.position));
        s.to_lua(lua, &Value::CFrame(at.with_position(to)))
            .map(Some)
    }))
}

/// The mesh of the part a deformer is in, and what is done to it.
struct Deformed {
    mesh: Arc<Mesh>,
    stretch: Stretch,
    /// `None` where a cage is missing, which leaves the mesh as it is.
    reshape: Option<Reshape>,
}

impl Deformed {
    /// `None` while a mesh has still to come.
    fn of(s: &Shared, id: InstanceId) -> mlua::Result<Option<Deformed>> {
        let (content, size, wraps) = {
            let model = s.model.borrow();
            let part = model.parent(id).ok().flatten();
            let part = part.filter(|part| model.is_a(*part, "MeshPart") == Ok(true));
            let read = part.map(|part| model.read(part));
            let Some((part, content)) = part.zip(read.and_then(|of| of.content("MeshContent")))
            else {
                return fail("a WrapDeformer has to be in a MeshPart that has a mesh");
            };
            let target = model.find_first_child_of_class(part, "WrapTarget");
            let of = |wrap: InstanceId| {
                let read = model.read(wrap);
                let origin = read.cframe(ORIGIN).unwrap_or(CFrame::IDENTITY);
                let content = read.content(CAGE).filter(|name| !name.is_empty())?;
                Some((content, origin))
            };
            let wraps = target.ok().flatten().and_then(of).zip(of(id));
            let size = model.read(part).finite_vector("Size");
            (content, size.unwrap_or([1.0; 3]), wraps)
        };
        let Some(mesh) = mesh(s, &content)? else {
            return Ok(None);
        };
        let stretch = stretched(&content, &mesh, size);
        let mut reshape = None;
        if let Some((from, to)) = wraps {
            let (Some(from), Some(to)) = (cage(s, from, stretch)?, cage(s, to, stretch)?) else {
                return Ok(None);
            };
            reshape = Reshape::new(&from, &to);
        }
        Ok(Some(Deformed {
            mesh: Arc::new(mesh),
            stretch,
            reshape,
        }))
    }
}

/// How a mesh lies in a part of this size.
pub(crate) fn stretched(content: &str, mesh: &Mesh, size: [f32; 3]) -> Stretch {
    match made::edited(content) {
        Some(was) => Stretch {
            by: [0, 1, 2].map(|axis| match was.size[axis] {
                0.0 => 1.0,
                long => size[axis] / long,
            }),
            middle: was.middle,
        },
        None => Stretch::to_fill(mesh, size),
    }
}

/// A cage of the mesh a part so stretched has. `None` while it has still to come.
pub(crate) fn cage(
    s: &Shared,
    of: (Rc<str>, CFrame),
    stretch: Stretch,
) -> mlua::Result<Option<Cage>> {
    let (content, origin) = of;
    Ok(mesh(s, &content)?.map(|mesh| Cage {
        mesh: Arc::new(mesh),
        origin: Frame {
            position: origin.position,
            rotation: origin.rotation,
        },
        by: stretch.by,
    }))
}

/// The mesh of a content as it is now. `None` while it has still to come.
pub(crate) fn mesh(s: &Shared, content: &str) -> mlua::Result<Option<Mesh>> {
    if let Some(editor) = editable::editor_of(s, content) {
        return Ok(Some(editable::copy_of(s, editor)?.to_mesh()));
    }
    or_fail(read_mesh(&s.model.borrow(), content))
}
