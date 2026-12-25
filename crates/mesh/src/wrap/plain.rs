//! Bodies whose surface shares no image with any garment, as our own default character's
//! does: a garment is laid on them by where it is and not by its image.
//!
//! The image coordinates garments are made with are those of a body that is not ours to
//! copy. So a plain body's cage has some of its own, beyond the edge of any image, and
//! each point of a garment's inner cage goes to the nearest place of the limb it is at,
//! by the way the garment faces there: the inside of a sleeve is nearer to the arm than
//! to the chest beside it.

use super::cage::Known;
use super::near::Near;
use super::Vector;
use crate::edit::near::{apart, mixed};
use crate::math::{dot, sub, unit};
use crate::{Mesh, Vertex};

/// Where the image coordinates of a plain cage begin.
const BEYOND: f32 = 10.0;

/// How many squares are along each side of a plain cage.
const SQUARES: u32 = 8;

/// How far a plain cage stands off the box it is round, as a share of its size, so that
/// cloth that cuts across a corner stays outside it.
const OFF: f32 = 0.03;

/// What it costs, in studs, that a garment faces the other way than the limb does.
const TURNED: f32 = 0.4;

/// How many steps a point inside a limb takes to its surface at most.
const STEPS: usize = 8;

/// A cage round a box one stud a side, its edges rounded by this share of half of it.
pub fn plain_cage(rounded: f32) -> Mesh {
    let mut mesh = Mesh::default();
    let straight = 1.0 - rounded.clamp(0.01, 1.0);
    for face in 0..6_u32 {
        let (axis, side) = ((face / 2) as usize, if face % 2 == 0 { 1.0 } else { -1.0 });
        let first = mesh.vertices.len() as u32;
        for row in 0..=SQUARES {
            for column in 0..=SQUARES {
                let share = [column, row].map(|n| n as f32 / SQUARES as f32);
                let mut on = [0.0; 3];
                on[axis] = side;
                on[(axis + 1) % 3] = share[0] * 2.0 - 1.0;
                on[(axis + 2) % 3] = side * (share[1] * 2.0 - 1.0);
                let within = on.map(|n: f32| n.clamp(-straight, straight));
                let normal = unit([0, 1, 2].map(|n| on[n] - within[n]));
                mesh.vertices.push(Vertex {
                    position: [0, 1, 2]
                        .map(|n| (within[n] + normal[n] * (1.0 - straight)) * 0.5 * (1.0 + OFF)),
                    normal,
                    uv: [BEYOND + face as f32 + share[0] * 0.9, BEYOND + share[1]],
                    color: [255; 4],
                });
            }
        }
        let across = SQUARES + 1;
        for row in 0..SQUARES {
            for column in 0..SQUARES {
                let a = first + row * across + column;
                let (b, up) = (a + 1, across);
                mesh.triangles.extend([[a, b, b + up], [a, b + up, a + up]]);
            }
        }
    }
    mesh
}

/// Whether a cage is a [plain](plain_cage) one. It is made for a box one stud a side, so a
/// part that has no mesh of its own stretches it by its size.
pub fn is_plain(mesh: &Mesh) -> bool {
    mesh.vertices.iter().all(|vertex| vertex.uv[0] >= BEYOND)
}

/// The surface of one plain limb.
pub(super) struct Plain {
    known: Vec<Known>,
    faces: Vec<Vector>,
    near: Near,
}

impl Plain {
    pub fn new(known: Vec<Known>, triangles: &[[u32; 3]]) -> Plain {
        let points: Vec<Vector> = known.iter().map(|known| known.at).collect();
        Plain {
            faces: super::cage::faces(&points, triangles),
            near: Near::new(&points, triangles),
            known,
        }
    }

    /// The place a point that faces that way belongs on, and how ill it does.
    fn find(&self, at: Vector, faces: Vector) -> Option<(Known, f32)> {
        let on = |at: Vector| {
            let (corners, shares) = self.near.find(at)?;
            let corners = corners.map(|n| n as usize);
            let place = mixed(corners.map(|n| self.known[n].at), shares);
            let way = unit(mixed(corners.map(|n| self.faces[n]), shares));
            Some((corners, place, way))
        };
        let (mut corners, mut place, mut way) = on(at)?;
        let away = apart(at, place).sqrt();
        // A garment made over a slighter body is inside this limb: it comes out the way it
        // faces.
        let mut out = at;
        for _ in 0..STEPS {
            let deep = dot(sub(place, out), way);
            if deep <= 1e-3 {
                break;
            }
            let step = deep / dot(faces, way).max(0.25);
            out = [0, 1, 2].map(|n| out[n] + faces[n] * step);
            (corners, place, way) = on(out)?;
        }
        let known = Known {
            at: place,
            base: place,
            skin: self.known[corners[0]].skin,
        };
        Some((known, away + TURNED * (1.0 - dot(way, faces))))
    }
}

/// The place on the plain limbs that a point of a garment belongs on.
pub(super) fn place(limbs: &[Plain], at: Vector, faces: Vector) -> Option<Known> {
    let each = limbs.iter().filter_map(|limb| limb.find(at, faces));
    each.min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(known, _)| known)
}
