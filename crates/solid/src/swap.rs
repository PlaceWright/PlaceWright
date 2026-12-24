//! Giving a part the mesh of another, and a mesh a part.

use placewright_core::made::{mesh_of, Made as Store};
use placewright_core::{union, DataModel, InstanceId, Value};
use placewright_mesh::Mesh;

use crate::{Options, Outcome};

/// What a file says a mesh weighs, which goes where the mesh does.
const WEIGHT: [&str; 4] = [
    "UnscaledCofm",
    "UnscaledVolInertiaDiags",
    "UnscaledVolInertiaOffDiags",
    "UnscaledVolume",
];

fn copy(model: &mut DataModel, from: InstanceId, to: InstanceId, names: &[&str]) {
    // Both are of the class that has them.
    for name in names {
        if let Some(value) = model.read(from).value(name) {
            let _ = model.set_unchecked(to, name, value);
        }
    }
    for name in WEIGHT {
        let _ = match model.read(from).stored(name) {
            Some(value) => model.set_unchecked(to, name, value),
            // As Studio writes one it has not worked out.
            None if name == "UnscaledVolume" => {
                model.set_unchecked(to, name, Value::Number(f64::NAN))
            }
            None => Ok(()),
        };
    }
}

/// `PartOperation:SubstituteGeometry`: gives a union the solid of another, and its size,
/// and leaves the rest of it.
pub fn substitute_geometry(
    model: &mut DataModel,
    to: InstanceId,
    from: InstanceId,
) -> Result<(), String> {
    if !model.read(from).is(union::CLASS) {
        return Err("the source has to be a PartOperation".to_owned());
    }
    copy(
        model,
        from,
        to,
        &[union::MESH, "TriangleCount", "InitialSize", "Size"],
    );
    Ok(())
}

/// `MeshPart:ApplyMesh`: gives a `MeshPart` the mesh and the image of another and how
/// they are to be drawn and collided with, and leaves its size.
pub fn apply_mesh(model: &mut DataModel, to: InstanceId, from: InstanceId) -> Result<(), String> {
    if !model.read(from).is("MeshPart") {
        return Err("the source has to be a MeshPart".to_owned());
    }
    copy(
        model,
        from,
        to,
        &[
            "MeshContent",
            "TextureContent",
            "RenderFidelity",
            "CollisionFidelity",
            "FluidFidelity",
            "InitialSize",
        ],
    );
    Ok(())
}

/// The mesh of a file, made as the game runs or of its pack. `None` while it has still
/// to come.
pub fn read_mesh(model: &DataModel, content: &str) -> Outcome<Mesh> {
    let store = Store::of(model);
    let came = store.file(content).map(Ok);
    let bytes = match came.or_else(|| store.from_pack(content)) {
        None => return Ok(None),
        Some(came) => came.map_err(|why| format!("the mesh {content} is not here: {why}"))?,
    };
    let mesh = placewright_mesh::read(&bytes);
    let wrong = |why| format!("the mesh {content} cannot be read: {why}");
    mesh.map(Some).map_err(wrong)
}

/// `AssetService:CreateMeshPartAsync`: a part of a mesh, as large as the mesh is.
pub fn mesh_part(model: &mut DataModel, content: &str, options: &Options) -> Outcome<InstanceId> {
    let Some(mesh) = read_mesh(model, content)? else {
        return Ok(None);
    };
    let (low, high) = mesh.bounds();
    let size = [0, 1, 2].map(|axis| high[axis] - low[axis]);
    let failed = |why: placewright_core::Error| why.to_string();
    let part = model.create("MeshPart").map_err(failed)?;
    let mut set = |name: &str, value: Value| model.set_unchecked(part, name, value).map_err(failed);
    set("MeshContent", Value::Content(Some(content.into())))?;
    set("InitialSize", Value::Vector3(size))?;
    set("Size", Value::Vector3(size))?;
    options.give(&mut set)?;
    Ok(Some(part))
}

/// The size a part's mesh was made at: `MeshSize`. `None` for a part of no mesh.
pub fn mesh_size(model: &DataModel, part: InstanceId) -> Option<[f32; 3]> {
    let of = model.read(part);
    mesh_of(of)?;
    of.stored("InitialSize")?;
    of.finite_vector("InitialSize")
}
