//! Fitting a garment to what it is worn over: layered clothing.
//!
//! A cage is a mesh nobody sees round a mesh that is seen. A body has one, its surface as
//! a garment feels it, and a garment two: the surface it was made over and its own
//! outside. Cages pair by their image coordinates, as [the public
//! guide](https://create.roblox.com/docs/art/modeling/cage-meshes) says: a corner of one
//! belongs on the point of the other that has the same. So a garment's inner cage is laid
//! on the body's, or on the outer cage of the garment beneath, and the garment is carried
//! along. How it is carried is our own:
//!
//! - Each point of the garment keeps to the nearest point of its inner cage, and stands
//!   off it as far as it did, turned as the cage there was turned ([`cage`]).
//! - The point it keeps to says which bones move it, those of the body there ([`skin`]).
//!
//! A body with a [plain](plain_cage) surface has garments laid on it by where they are.
//!
//! Everything is in the space of the garment's own part, in studs, with the body at rest.

mod cage;
mod maps;
mod near;
mod plain;
mod skin;
mod transfer;

use std::sync::Arc;

pub use maps::{FitMap, Keeps};
pub use plain::{is_plain, plain_cage};
pub use transfer::Transfer;

use crate::read::unit;
use crate::{Bone, Frame, Mesh};
use cage::{Inner, Known, Outside};
use skin::Skins;

type Vector = [f32; 3];

/// A mesh as it lies in a part: each point less `middle`, stretched along each axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub by: [f32; 3],
    pub middle: [f32; 3],
}

impl Stretch {
    /// The mesh made to fill a part of this size.
    pub fn to_fill(mesh: &Mesh, size: [f32; 3]) -> Stretch {
        let (low, high) = mesh.bounds();
        Stretch {
            by: [0, 1, 2].map(|axis| {
                let long = high[axis] - low[axis];
                if long > 1e-6 {
                    size[axis] / long
                } else {
                    1.0
                }
            }),
            middle: [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0),
        }
    }

    /// Where a point of the mesh is in the part.
    pub fn point(&self, at: Vector) -> Vector {
        [0, 1, 2].map(|axis| (at[axis] - self.middle[axis]) * self.by[axis])
    }

    /// The way a normal of the mesh looks in the part.
    pub fn normal(&self, normal: Vector) -> Vector {
        unit([0, 1, 2].map(|axis| normal[axis] / nonzero(self.by[axis])))
    }

    /// Where a bone that rests so in the mesh rests in the part.
    fn frame(&self, rest: &Frame) -> Frame {
        Frame {
            position: [0, 1, 2].map(|axis| rest.position[axis] * self.by[axis]),
            rotation: rest.rotation,
        }
    }
}

fn nonzero(n: f32) -> f32 {
    if n.abs() > 1e-9 {
        n
    } else {
        1.0
    }
}

/// A cage as a part has it.
#[derive(Clone, Debug)]
pub struct Cage {
    pub mesh: Arc<Mesh>,
    /// Where the cage's own space is in the part, before the part was stretched.
    pub origin: Frame,
    /// How much the part is stretched.
    pub by: [f32; 3],
}

impl Cage {
    /// The cage's corners as a part at `part` has them.
    fn corners(&self, part: &Frame) -> Vec<Vector> {
        let vertices = self.mesh.vertices.iter();
        let placed = vertices.map(|vertex| {
            let at = self.origin.place(vertex.position);
            part.place([0, 1, 2].map(|axis| at[axis] * self.by[axis]))
        });
        placed.collect()
    }
}

/// One part of the body a garment is worn on.
#[derive(Clone, Debug)]
pub struct Limb {
    /// What a garment's own bones call it.
    pub name: String,
    /// Where it is seen from the garment's part, at rest, and how large it is.
    pub rest: Frame,
    pub size: [f32; 3],
    /// Its surface, if it has one that garments fit.
    pub cage: Option<Cage>,
    /// Its mesh, for the bones that bend it.
    pub mesh: Option<(Arc<Mesh>, Stretch)>,
    /// Which of the mesh's bones something can move.
    pub bones: Vec<String>,
}

/// One garment as those over it feel it.
#[derive(Clone, Debug)]
pub struct Layer {
    /// Where its part is seen from that of the garment that is fitted.
    pub at: Frame,
    pub inner: Cage,
    pub outer: Cage,
    /// How much what is beneath it lifts it: 1 whole; 0 not at all, and it presses the
    /// layers beneath it flat; -1 and it is pressed flat itself.
    pub puffiness: f32,
}

/// Whether a garment takes its bones from the body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutoSkin {
    #[default]
    Off,
    /// If it has none of its own.
    Preserve,
    Override,
}

/// The garment to fit.
#[derive(Clone, Debug)]
pub struct Garment {
    pub mesh: Arc<Mesh>,
    pub stretch: Stretch,
    /// Which of the layers it is.
    pub layer: usize,
    /// Moves it within its cages first.
    pub bind: Frame,
    /// Brings it nearer to what is beneath: from 1, onto it, to -1, twice as far off.
    pub shrink: f32,
    pub auto_skin: AutoSkin,
    /// Which of its bones something can move by themselves.
    pub bones: Vec<String>,
    /// Where it may keep its shape.
    pub maps: Vec<FitMap>,
    /// How much of its own size it keeps there, from 0 to 1.
    pub shaping: f32,
}

/// The name a fitted garment's bones have for the limb of that number.
pub fn limb_bone(limb: usize) -> String {
    format!("#{limb}")
}

/// The name a fitted garment's bones have for a bone in the limb of that number.
pub fn bone_in_limb(limb: usize, bone: &str) -> String {
    format!("#{limb}/{bone}")
}

/// How flat a layer that is pressed is left, so that the layers keep their order.
const FLATTEST: f32 = 0.03;

/// How far a garment's cages are apart, in studs, where it counts as there.
const THERE: f32 = 0.05;

/// Fits a garment to the body it is worn on and the garments beneath it. `layers` is all
/// that are worn, the lowest first. The mesh is in the space of the garment's part, in
/// studs. Its bones are the [limbs](limb_bone), the [bones in them](bone_in_limb) and its
/// own; it has none where nothing is to bend it. `None` if its cages have no surface.
pub fn fit(limbs: &[Limb], layers: &[Layer], garment: &Garment) -> Option<Mesh> {
    let skins = Skins::of(limbs, garment);
    let (mut beneath, plain) = skins.surfaces(limbs);
    let mut own = None;
    for (number, layer) in layers.iter().enumerate() {
        let part = &layer.at;
        let puffiness = layer.puffiness.clamp(-1.0, 1.0);
        let made = Inner::new(&layer.inner, part).map(|inner| {
            let known = inner.lay_on(&beneath, puffiness.max(0.0), &plain, |at| {
                // Off every surface there is, it stays, and moves with what is near.
                Known::still(at, skins.near(limbs, at))
            });
            inner.carried(known)
        });
        let Some(mut inner) = made else {
            if number == garment.layer {
                return None;
            }
            continue;
        };
        inner.press(1.0 + puffiness.min(0.0));
        if number == garment.layer {
            own = Some(inner);
            // Those over it only press on it.
            break;
        }
        beneath.push(inner.outside(&layer.outer, part));
    }
    let mut own = own?;
    for over in layers.iter().skip(garment.layer + 1) {
        let presses = over.puffiness.clamp(0.0, 1.0);
        if presses < 1.0 {
            own.press_under(&over.inner, &over.outer, &over.at, presses);
        }
    }
    own.floor(FLATTEST);
    Some(carry(&own, &skins, garment))
}

fn carry(own: &Inner, skins: &Skins, garment: &Garment) -> Mesh {
    let mesh = &garment.mesh;
    let from: Vec<(Vector, Vector)> = mesh
        .vertices
        .iter()
        .map(|vertex| {
            let at = garment.bind.place(garment.stretch.point(vertex.position));
            let normal = garment.stretch.normal(vertex.normal);
            (at, garment.bind.turn(normal))
        })
        .collect();
    let shrink = garment.shrink.clamp(-1.0, 1.0);
    let mut out = Mesh {
        triangles: mesh.triangles.clone(),
        lesser: mesh.lesser.clone(),
        ..Mesh::default()
    };
    let transfers = match garment.auto_skin {
        AutoSkin::Off => false,
        AutoSkin::Preserve => mesh.bones.is_empty(),
        AutoSkin::Override => true,
    };
    let mut weights = Vec::new();
    for (vertex, (at, normal)) in mesh.vertices.iter().zip(&from) {
        let moved = own.carry(*at, *normal, shrink);
        if transfers {
            weights.push(moved.skin);
        }
        out.vertices.push(crate::Vertex {
            position: moved.at,
            normal: moved.normal,
            ..*vertex
        });
    }
    maps::keep_shape(
        &garment.maps,
        garment.shaping,
        mesh,
        &from,
        &mut out.vertices,
    );
    if transfers {
        skin::follow_leaders(mesh, &mut weights);
    } else if !mesh.bones.is_empty() {
        weights = skins.own_weights(mesh);
    }
    if !weights.is_empty() {
        out.bones = skins.bones();
        out.weights = weights;
    }
    out
}

/// What reshapes a mesh from the cage it was made with to another, as a `WrapDeformer`
/// does.
pub struct Reshape(Inner);

impl Reshape {
    /// `None` if the first cage has no surface or the two share no image coordinates.
    pub fn new(from: &Cage, to: &Cage) -> Option<Reshape> {
        let inner = Inner::new(from, &Frame::IDENTITY)?;
        let to = [Outside::of_cage(to, &Frame::IDENTITY)];
        if !inner.meets(&to) {
            return None;
        }
        let known = inner.lay_on(&to, 1.0, &[], |at| Known::still(at, Default::default()));
        Some(Reshape(inner.carried(known)))
    }

    /// Where a point of the part comes to.
    pub fn point(&self, at: [f32; 3]) -> [f32; 3] {
        self.0.carry(at, [0.0, 1.0, 0.0], 0.0).at
    }

    /// The mesh as a part stretches it, reshaped, in the part's space and in studs. It
    /// keeps its bones.
    pub fn mesh(&self, mesh: &Mesh, stretch: Stretch) -> Mesh {
        let mut out = mesh.clone();
        for vertex in &mut out.vertices {
            let at = stretch.point(vertex.position);
            let moved = self.0.carry(at, stretch.normal(vertex.normal), 0.0);
            (vertex.position, vertex.normal) = (moved.at, moved.normal);
        }
        for bone in &mut out.bones {
            *bone = Bone {
                rest: stretch.frame(&bone.rest),
                ..bone.clone()
            };
        }
        out
    }
}

#[cfg(test)]
mod tests;
