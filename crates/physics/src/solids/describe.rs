//! Reading one part of the tree: what it is made of, its shape and its flags.

use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::value::CustomPhysicalProperties;
use placewright_core::{collision, material as variants, DataModel, InstanceId, Value};

use super::{Mesh, Solids, PART_CLASS, TERRAIN_CLASS};
use crate::assembly::Part;
use crate::material;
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

impl From<Surface> for CustomPhysicalProperties {
    fn from(surface: Surface) -> CustomPhysicalProperties {
        CustomPhysicalProperties {
            density: surface.density,
            friction: surface.friction,
            elasticity: surface.elasticity,
            friction_weight: surface.friction_weight,
            elasticity_weight: surface.elasticity_weight,
        }
    }
}

/// What a part is made of, and whether `MaterialService` has a say in it: its own
/// `CustomPhysicalProperties`, then those of the `MaterialVariant` it names, then
/// those of the variant that overrides its material, then its material's.
pub(crate) fn surface_of(model: &DataModel, id: InstanceId) -> (Surface, bool) {
    if let Ok(Value::PhysicalProperties(Some(custom))) = model.get(id, "CustomPhysicalProperties") {
        return (custom.into(), false);
    }
    let part = model.read(id);
    let name = part.item_name("Material");
    let plain = name.as_deref().map_or(Surface::PLASTIC, material::surface);
    let base = part.item("Material", 256);
    let named = part.text("MaterialVariant").unwrap_or_default();
    let over = || variants::override_of(model, name.as_deref()?);
    let variant = Some(named)
        .filter(|name| !name.is_empty())
        .or_else(over)
        .and_then(|name| variants::find_variant(model, base, &name));
    let custom = variant.and_then(
        |variant| match model.get(variant, "CustomPhysicalProperties") {
            Ok(Value::PhysicalProperties(custom)) => custom,
            _ => None,
        },
    );
    (custom.map_or(plain, Surface::from), true)
}

impl Solids {
    /// A part, or nothing for an instance that is not a solid one.
    pub(super) fn describe(&mut self, model: &DataModel, id: InstanceId) -> Option<Part> {
        if !model.is_a(id, PART_CLASS).ok()? || model.is_a(id, TERRAIN_CLASS).ok()? {
            return None;
        }
        let read = model.read(id);
        let (surface, varied) = surface_of(model, id);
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
            group: number,
        };
        Some(Part {
            desc,
            massless: read.flag("Massless", false),
            priority: read.whole("RootPriority", 0) as i32,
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
            FIDELITY_BOX => return None,
            FIDELITY_HULL => Fit::Hull,
            FIDELITY_PRECISE => Fit::Close,
            _ => Fit::Cut,
        };
        match self.meshes.entry((content, fit)).or_insert(Mesh::Wanted) {
            Mesh::Wanted => None,
            Mesh::Told(hulls) => *hulls,
        }
    }
}
