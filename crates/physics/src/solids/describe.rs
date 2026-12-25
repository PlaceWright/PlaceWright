//! Reading one part of the tree: what it is made of, its shape and its flags.

use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::value::CustomPhysicalProperties;
use placewright_core::{collision, material as variants, union, DataModel, InstanceId, Value};

use super::{Mesh, Solids, PART_CLASS, TERRAIN_CLASS};
use crate::assembly::Part;
use crate::bulk::Bulk;
use crate::shape::{Fit, HullId};
use crate::sync::{ANGULAR_VELOCITY, LINEAR_VELOCITY};
use crate::world::{BoxDesc, Motion, Surface};

/// The number of `CollisionFidelity.Box`, and of the others that say how closely.
const FIDELITY_HULL: u32 = 1;
const FIDELITY_BOX: u32 = 2;
const FIDELITY_PRECISE: u32 = 3;

/// The mesh a part is made from.
pub(super) fn mesh_of(model: &DataModel, id: InstanceId) -> Option<Rc<str>> {
    let part = model.read(id);
    if part.is(union::CLASS) {
        return part.content(union::MESH);
    }
    if !part.is("MeshPart") {
        return None;
    }
    part.content("MeshContent").filter(|name| !name.is_empty())
}

impl From<CustomPhysicalProperties> for Surface {
    fn from(custom: CustomPhysicalProperties) -> Surface {
        Surface {
            density: custom.density,
            friction: custom.friction,
            elasticity: custom.elasticity,
            friction_weight: custom.friction_weight,
            elasticity_weight: custom.elasticity_weight,
        }
    }
}

/// The `CustomPhysicalProperties` of a base material's `MaterialVariant` of a name, if
/// there is one and it has any.
pub(crate) fn of_variant(
    model: &DataModel,
    base: u32,
    name: &str,
) -> Option<CustomPhysicalProperties> {
    let variant = variants::find_variant(model, base, name)?;
    match model.get(variant, "CustomPhysicalProperties") {
        Ok(Value::PhysicalProperties(custom)) => custom,
        _ => None,
    }
}

/// What a part is made of, and whether `MaterialService` has a say in it: its own
/// `CustomPhysicalProperties`, then those of the `MaterialVariant` it names, then
/// those of the variant that overrides its material, then its material's. One with none
/// of its own passes the question on.
pub(crate) fn surface_of(model: &DataModel, id: InstanceId) -> (CustomPhysicalProperties, bool) {
    if let Ok(Value::PhysicalProperties(Some(custom))) = model.get(id, "CustomPhysicalProperties") {
        return (custom, false);
    }
    let part = model.read(id);
    let name = part.item_name("Material");
    let base = part.item("Material", 256);
    let named = part.text("MaterialVariant").unwrap_or_default();
    let over = || {
        of_variant(
            model,
            base,
            &variants::override_of(model, name.as_deref()?)?,
        )
    };
    let custom = of_variant(model, base, &named).or_else(over);
    let plain = || variants::physical(name.as_deref().unwrap_or("Plastic"));
    (custom.unwrap_or_else(plain), true)
}

impl Solids {
    /// A part, or nothing for an instance that is not a solid one.
    pub(super) fn describe(&mut self, model: &DataModel, id: InstanceId) -> Option<Part> {
        if !model.is_a(id, PART_CLASS).ok()? || model.is_a(id, TERRAIN_CLASS).ok()? {
            return None;
        }
        let read = model.read(id);
        let (made_of, varied) = surface_of(model, id);
        let surface = Surface::from(made_of);
        let group = collision::group_of(model, id);
        let grouped = &*group != collision::DEFAULT;
        // Asked only of parts that say another group than the usual.
        let number = if grouped {
            self.groups.number(&group)
        } else {
            Some(0)
        };
        let meshed = read.is("TriangleMeshPart");
        let anchored = read.flag("Anchored", false);
        let belt = [LINEAR_VELOCITY, ANGULAR_VELOCITY].map(|name| {
            let moves = read.finite_vector(name).filter(|_| anchored);
            moves.unwrap_or_default()
        });
        let desc = BoxDesc {
            cframe: read.cframe("CFrame")?,
            size: read.vector("Size")?,
            shape: PartShape::of(model, id),
            motion: if anchored {
                Motion::Fixed
            } else {
                Motion::Dynamic
            },
            collides: read.flag("CanCollide", true),
            surface,
            hulls: if meshed {
                self.hulls_of(model, id)
            } else {
                None
            },
            bulk: meshed.then(|| Bulk::stored(read)).flatten(),
            group: number,
        };
        Some(Part {
            desc,
            massless: read.flag("Massless", false),
            priority: read.whole("RootPriority", 0) as i32,
            seat: read.is("Seat") || read.is("VehicleSeat"),
            queries: read.flag("CanQuery", true),
            touches: read.flag("CanTouch", true),
            grouped,
            varied,
            meshed,
            belt,
        })
    }

    /// The hulls a mesh part collides as, if its mesh has come. One whose mesh has
    /// not is wanted from then on.
    fn hulls_of(&mut self, model: &DataModel, id: InstanceId) -> Option<HullId> {
        let content = mesh_of(model, id)?;
        let fit = match model.read(id).item("CollisionFidelity", 0) {
            FIDELITY_BOX => Fit::Box,
            FIDELITY_HULL => Fit::Hull,
            FIDELITY_PRECISE => Fit::Close,
            _ => Fit::Cut,
        };
        if let Some(made) = self.made_hulls(model, &content, fit) {
            return made;
        }
        match self.meshes.entry((content, fit)).or_insert(Mesh::Wanted) {
            Mesh::Wanted => None,
            Mesh::Told(hulls) => *hulls,
        }
    }
}
