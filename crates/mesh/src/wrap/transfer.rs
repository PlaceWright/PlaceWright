//! A mesh with the image coordinates of the cage round it: what a `WrapTextureTransfer`
//! lays an image drawn for a cage on. See [`Transfer`].

use std::collections::HashSet;

use super::near::Near;
use super::{Cage, Stretch};
use crate::math::unit;
use crate::{Bone, Frame, Mesh, Vertex};

type Pair = [f32; 2];
type Weights = [(u16, f32); 4];

/// A mesh laid out as its cage is. Each corner has the image coordinates of the nearest
/// point of the cage, with the bounds that were asked for at 0 and 1; what is outside
/// them is cut off. No two triangles share a corner, as the cage may part where the mesh
/// does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transfer {
    /// In the space of the part, in studs.
    pub mesh: Mesh,
    /// The image coordinates each corner has in the mesh itself.
    pub own: Vec<Pair>,
    /// How far each corner is from the cage.
    pub off: Vec<f32>,
}

/// One corner while its triangle is cut.
#[derive(Clone, Copy)]
struct Corner {
    vertex: Vertex,
    own: Pair,
    off: f32,
    weights: Weights,
}

/// How far a corner is moved to the middle of its triangle before the cage is asked, as
/// a share: on a seam of the cage it is then on the side its triangle is on.
const INWARD: f32 = 0.02;

/// How many times as far from its triangle's middle as the cage there says a corner may
/// be laid, and how far it may always be, before it counts as over a seam.
const SEAM: f32 = 2.0;
const NEAR: f32 = 0.02;

/// How finely image coordinates are told apart where cages are compared.
const FINE: f32 = 4096.0;

impl Transfer {
    /// Lays out `mesh`. `reference` is the cage the image was drawn for: what of `cage`
    /// it does not have is left out. A bound that is not finite is that of the cage.
    pub fn new(
        mesh: &Mesh,
        stretch: Stretch,
        cage: &Cage,
        reference: Option<&Mesh>,
        [low, high]: [Pair; 2],
    ) -> Result<Transfer, &'static str> {
        let known = reference.map(Known::new);
        let uv = |corner: u32| cage.mesh.vertices[corner as usize].uv;
        let triangles = cage.mesh.triangles.iter().copied();
        let kept: HashSet<[u32; 3]> = triangles
            .filter(|corners| known.as_ref().is_none_or(|of| of.has(corners.map(uv))))
            .collect();
        if kept.is_empty() {
            return Err(match reference {
                Some(_) => "the cage shares no image coordinates with the reference cage",
                None => "the cage has no surface",
            });
        }
        let edge = |axis: usize, start: f32, further: fn(f32, f32) -> f32| {
            let all = kept.iter().flatten().map(|corner| uv(*corner)[axis]);
            all.fold(start, further)
        };
        let bound = |given: Pair, start: f32, further: fn(f32, f32) -> f32| {
            [0, 1].map(|axis| match given[axis] {
                asked if asked.is_finite() => asked,
                _ => edge(axis, start, further),
            })
        };
        let low = bound(low, f32::INFINITY, f32::min);
        let high = bound(high, f32::NEG_INFINITY, f32::max);
        if (0..2).any(|axis| high[axis] - low[axis] < 1e-6) {
            return Err("the image coordinates asked for have no width or height");
        }
        let laid = Laid {
            near: Near::new(&cage.corners(&Frame::IDENTITY), &cage.mesh.triangles),
            points: cage.corners(&Frame::IDENTITY),
            uvs: cage.mesh.vertices.iter().map(|vertex| vertex.uv).collect(),
            kept,
        };
        let into = |uv: Pair| [0, 1].map(|axis| (uv[axis] - low[axis]) / (high[axis] - low[axis]));
        let mut made = Transfer::default();
        for corners in &mesh.triangles {
            let placed = corners.map(|corner| {
                let vertex = mesh.vertices[corner as usize];
                Vertex {
                    position: stretch.point(vertex.position),
                    normal: stretch.normal(vertex.normal),
                    ..vertex
                }
            });
            let Some(found) = laid.find(placed.map(|vertex| vertex.position)) else {
                continue;
            };
            let mut ring: Vec<Corner> = (0..3)
                .map(|n| Corner {
                    vertex: Vertex {
                        uv: into(found[n].0),
                        ..placed[n]
                    },
                    own: placed[n].uv,
                    off: found[n].1,
                    weights: mesh.weights.get(corners[n] as usize).copied().unwrap_or(
                        // A mesh that does not bend has none.
                        [(0, 0.0); 4],
                    ),
                })
                .collect();
            for axis in 0..2 {
                ring = cut(&ring, |corner| corner.vertex.uv[axis]);
                ring = cut(&ring, |corner| 1.0 - corner.vertex.uv[axis]);
            }
            made.add(&ring, !mesh.weights.is_empty());
        }
        if made.mesh.triangles.is_empty() {
            return Err("nothing of the mesh is within the image coordinates asked for");
        }
        let bones = mesh.bones.iter().map(|bone| Bone {
            rest: stretch.frame(&bone.rest),
            ..bone.clone()
        });
        made.mesh.bones = bones.collect();
        made.mesh.face.clone_from(&mesh.face);
        for (_, to) in made.mesh.face.iter_mut().flat_map(|pose| &mut pose.bones) {
            *to = stretch.frame(to);
        }
        Ok(made)
    }

    fn add(&mut self, ring: &[Corner], bends: bool) {
        for n in 2..ring.len() {
            let first = self.mesh.vertices.len() as u32;
            for corner in [ring[0], ring[n - 1], ring[n]] {
                self.mesh.vertices.push(corner.vertex);
                self.own.push(corner.own);
                self.off.push(corner.off);
                if bends {
                    self.mesh.weights.push(corner.weights);
                }
            }
            self.mesh.triangles.push([first, first + 1, first + 2]);
        }
    }

    /// The mesh to draw over the one it was made of: so many studs off it, and white.
    pub fn lifted(mut self, by: f32) -> Mesh {
        for vertex in &mut self.mesh.vertices {
            for axis in 0..3 {
                vertex.position[axis] += vertex.normal[axis] * by;
            }
            vertex.color = [255; 4];
        }
        self.mesh
    }
}

/// The part of a ring of corners where `inside` is not below 0.
fn cut(ring: &[Corner], inside: impl Fn(&Corner) -> f32) -> Vec<Corner> {
    let mut left = Vec::with_capacity(ring.len() + 1);
    for (n, corner) in ring.iter().enumerate() {
        let next = &ring[(n + 1) % ring.len()];
        let (here, there) = (inside(corner), inside(next));
        if here >= 0.0 {
            left.push(*corner);
        }
        if (here > 0.0 && there < 0.0) || (here < 0.0 && there > 0.0) {
            left.push(corner.toward(next, here / (here - there)));
        }
    }
    left
}

fn mix<const N: usize>(a: [f32; N], b: [f32; N], share: f32) -> [f32; N] {
    std::array::from_fn(|n| a[n] + (b[n] - a[n]) * share)
}

impl Corner {
    fn toward(&self, other: &Corner, share: f32) -> Corner {
        let (a, b) = (&self.vertex, &other.vertex);
        let mut weights: Vec<(u16, f32)> = Vec::with_capacity(8);
        for (of, by) in [(self, 1.0 - share), (other, share)] {
            for (bone, weight) in of.weights {
                match weights.iter_mut().find(|(known, _)| *known == bone) {
                    Some((_, sum)) => *sum += weight * by,
                    None => weights.push((bone, weight * by)),
                }
            }
        }
        weights.sort_by(|a, b| b.1.total_cmp(&a.1));
        weights.resize(4, (0, 0.0));
        let whole: f32 = weights.iter().map(|(_, weight)| weight).sum();
        let whole = if whole > 0.0 { whole } else { 1.0 };
        Corner {
            vertex: Vertex {
                position: mix(a.position, b.position, share),
                normal: unit(mix(a.normal, b.normal, share)),
                uv: mix(a.uv, b.uv, share),
                color: a.color,
            },
            own: mix(self.own, other.own, share),
            off: self.off + (other.off - self.off) * share,
            weights: std::array::from_fn(|n| (weights[n].0, weights[n].1 / whole)),
        }
    }
}

/// A cage to lay triangles on.
struct Laid {
    near: Near,
    points: Vec<[f32; 3]>,
    uvs: Vec<Pair>,
    /// The triangles that count.
    kept: HashSet<[u32; 3]>,
}

impl Laid {
    fn mixed<const N: usize>(all: &[[f32; N]], of: [u32; 3], shares: [f32; 3]) -> [f32; N] {
        std::array::from_fn(|n| {
            let each = of.iter().zip(shares);
            each.map(|(corner, share)| all[*corner as usize][n] * share)
                .sum()
        })
    }

    /// Where on the cage's image each corner of a triangle belongs, and how far from the
    /// cage it is. `None` where the cage does not count.
    fn find(&self, corners: [[f32; 3]; 3]) -> Option<[(Pair, f32); 3]> {
        let middle = [0, 1, 2].map(|axis| corners.iter().map(|at| at[axis]).sum::<f32>() / 3.0);
        let (under, shares) = self.near.find(middle)?;
        if !self.kept.contains(&under) {
            return None;
        }
        let centre = Laid::mixed(&self.uvs, under, shares);
        let mut found = [([0.0; 2], 0.0); 3];
        for (corner, found) in corners.into_iter().zip(&mut found) {
            let at = mix(corner, middle, INWARD);
            let (of, shares) = self.near.find(at)?;
            let on = Laid::mixed(&self.points, of, shares);
            // Of the corner itself, on the side of a seam that was found.
            let (uv, to, from) = (
                Laid::mixed(&self.uvs, of, shares),
                self.along(of, corner),
                self.along(of, at),
            );
            let uv = [0, 1].map(|axis| uv[axis] + to[axis] - from[axis]);
            let flat = self.along(under, corner);
            let apart = |uv: Pair| (uv[0] - centre[0]).hypot(uv[1] - centre[1]);
            let is_over = apart(uv) > apart(flat) * SEAM + NEAR;
            let off = [0, 1, 2].map(|axis| at[axis] - on[axis]);
            *found = (
                if is_over { flat } else { uv },
                off.iter().map(|n| n * n).sum::<f32>().sqrt(),
            );
        }
        Some(found)
    }

    /// The image coordinates a point has if the triangle goes on for ever.
    fn along(&self, of: [u32; 3], at: [f32; 3]) -> Pair {
        let [a, b, c] = of.map(|corner| self.points[corner as usize]);
        let from = |p: [f32; 3]| [0, 1, 2].map(|axis| p[axis] - a[axis]);
        let dot = |p: [f32; 3], q: [f32; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
        let (one, two, to) = (from(b), from(c), from(at));
        let (oo, ot, tt) = (dot(one, one), dot(one, two), dot(two, two));
        let whole = oo * tt - ot * ot;
        if whole.abs() < 1e-12 {
            return self.uvs[of[0] as usize];
        }
        let along = (dot(to, one) * tt - dot(to, two) * ot) / whole;
        let across = (dot(to, two) * oo - dot(to, one) * ot) / whole;
        Laid::mixed(&self.uvs, of, [1.0 - along - across, along, across])
    }
}

/// What image coordinates a reference cage has.
struct Known {
    corners: HashSet<[i32; 2]>,
    triangles: Vec<[Pair; 3]>,
}

fn key(uv: Pair) -> [i32; 2] {
    uv.map(|n| (n * FINE).round() as i32)
}

impl Known {
    fn new(mesh: &Mesh) -> Known {
        let uv = |corner: u32| mesh.vertices[corner as usize].uv;
        let triangles: Vec<_> = mesh.triangles.iter().map(|of| of.map(uv)).collect();
        Known {
            corners: triangles.iter().flatten().map(|uv| key(*uv)).collect(),
            triangles,
        }
    }

    /// Whether it has these corners, with a face between them.
    fn has(&self, corners: [Pair; 3]) -> bool {
        // A corner may be rounded to either side.
        let has = |uv: Pair| {
            let [x, y] = key(uv);
            let mut beside = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| [x + dx, y + dy]));
            beside.any(|key| self.corners.contains(&key))
        };
        let middle = [0, 1].map(|axis| corners.iter().map(|uv| uv[axis]).sum::<f32>() / 3.0);
        corners.into_iter().all(has) && self.triangles.iter().any(|of| holds(of, middle))
    }
}

fn holds([a, b, c]: &[Pair; 3], at: Pair) -> bool {
    let side = |p: &Pair, q: &Pair| (q[0] - p[0]) * (at[1] - p[1]) - (q[1] - p[1]) * (at[0] - p[0]);
    let sides = [side(a, b), side(b, c), side(c, a)];
    sides.iter().all(|n| *n >= -1e-7) || sides.iter().all(|n| *n <= 1e-7)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// A flat square in x and y, of so many cells each way, whose image fills it.
    fn sheet(cells: u32, side: f32, z: f32) -> Mesh {
        let mut mesh = Mesh::default();
        for y in 0..=cells {
            for x in 0..=cells {
                let at = [x, y].map(|n| n as f32 / cells as f32);
                mesh.vertices.push(Vertex {
                    position: [(at[0] - 0.5) * side, (0.5 - at[1]) * side, z],
                    normal: [0.0, 0.0, 1.0],
                    uv: at,
                    color: [10, 20, 30, 255],
                });
            }
        }
        for y in 0..cells {
            for x in 0..cells {
                let at = y * (cells + 1) + x;
                let under = at + cells + 1;
                mesh.triangles.push([at, under, under + 1]);
                mesh.triangles.push([at, under + 1, at + 1]);
            }
        }
        mesh
    }

    const PLAIN: Stretch = Stretch {
        by: [1.0; 3],
        middle: [0.0; 3],
    };
    const WHOLE: [Pair; 2] = [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]];

    fn caged(mesh: Mesh) -> Cage {
        Cage {
            mesh: Arc::new(mesh),
            origin: Frame::IDENTITY,
            by: [1.0; 3],
        }
    }

    /// Every corner's image coordinates are where on the cage's square it is.
    fn is_laid(made: &Transfer, side: f32, [low, high]: [Pair; 2]) {
        for vertex in &made.mesh.vertices {
            let on = [
                0.5 + vertex.position[0] / side,
                0.5 - vertex.position[1] / side,
            ];
            for axis in 0..2 {
                let should = (on[axis] - low[axis]) / (high[axis] - low[axis]);
                let is = vertex.uv[axis];
                assert!((is - should).abs() < 0.03, "{vertex:?}: {should}");
            }
        }
    }

    #[test]
    fn a_mesh_takes_the_image_coordinates_of_the_cage_round_it() {
        let mut head = sheet(3, 2.0, 0.0);
        head.vertices.iter_mut().for_each(|v| v.uv = [0.9, 0.1]);
        let made = Transfer::new(&head, PLAIN, &caged(sheet(4, 4.0, 0.1)), None, WHOLE).unwrap();
        is_laid(&made, 4.0, [[0.0; 2], [1.0; 2]]);
        assert_eq!(made.mesh.triangles.len(), head.triangles.len());
        assert!(made.own.iter().all(|uv| *uv == [0.9, 0.1]));
        assert!(made.off.iter().all(|off| (off - 0.1).abs() < 1e-4));
        let lifted = made.lifted(0.5);
        assert!(lifted.vertices.iter().all(|v| v.position[2] == 0.5));
        assert!(lifted.vertices.iter().all(|v| v.color == [255; 4]));
    }

    #[test]
    fn what_is_outside_the_bounds_is_cut_off() {
        let bounds = [[0.25, 0.3], [0.55, 0.7]];
        let made = Transfer::new(
            &sheet(2, 2.0, 0.0),
            PLAIN,
            &caged(sheet(4, 2.0, 0.0)),
            None,
            bounds,
        )
        .unwrap();
        is_laid(&made, 2.0, bounds);
        for axis in 0..2 {
            let along = made.mesh.vertices.iter().map(|v| v.uv[axis]);
            let ends = along.fold([1.0f32, 0.0], |[a, b], n| [a.min(n), b.max(n)]);
            assert!(ends[0].abs() < 1e-3 && (ends[1] - 1.0).abs() < 1e-3);
        }
        let none = [[2.0; 2], [3.0; 2]];
        let cage = caged(sheet(4, 2.0, 0.0));
        assert!(Transfer::new(&sheet(2, 2.0, 0.0), PLAIN, &cage, None, none).is_err());
        let flat = [[0.5; 2], [0.5; 2]];
        assert!(Transfer::new(&sheet(2, 2.0, 0.0), PLAIN, &cage, None, flat).is_err());
    }

    #[test]
    fn what_a_reference_cage_lacks_is_left_out() {
        let (head, cage) = (sheet(8, 2.0, 0.0), caged(sheet(4, 2.0, 0.0)));
        let mut half = sheet(4, 2.0, 0.0);
        // The upper half of the image.
        let vertices = half.vertices.clone();
        half.triangles
            .retain(|of| of.iter().all(|n| vertices[*n as usize].uv[1] <= 0.5));
        let made = Transfer::new(&head, PLAIN, &cage, Some(&half), WHOLE).unwrap();
        assert!(made.mesh.vertices.iter().all(|v| v.position[1] > -1e-4));
        // Without bounds of its own it is as wide as what is left.
        is_laid(&made, 2.0, [[0.0; 2], [1.0, 0.5]]);

        half.vertices.iter_mut().for_each(|v| v.uv[0] += 5.0);
        assert!(Transfer::new(&head, PLAIN, &cage, Some(&half), WHOLE).is_err());
    }

    /// A cage whose right half has its image elsewhere: a triangle over the seam is laid
    /// whole on the side its middle is on.
    #[test]
    fn a_triangle_over_a_seam_keeps_to_one_side() {
        let mut parted = Mesh::default();
        for (start, shift) in [(-1.0f32, 0.0f32), (0.0, 0.3)] {
            let first = parted.vertices.len() as u32;
            for [x, y] in [[0.0f32, 1.0f32], [0.0, -1.0], [1.0, -1.0], [1.0, 1.0]] {
                parted.vertices.push(Vertex {
                    position: [start + x, y, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    uv: [(start + x + 1.0) / 4.0 + shift, (1.0 - y) / 2.0],
                    color: [255; 4],
                });
            }
            parted.triangles.push([first, first + 1, first + 2]);
            parted.triangles.push([first, first + 2, first + 3]);
        }
        let made = Transfer::new(
            &sheet(3, 2.0, 0.0),
            PLAIN,
            &caged(parted),
            None,
            [[0.0; 2], [1.0; 2]],
        )
        .unwrap();
        for of in &made.mesh.triangles {
            let u = of.map(|n| made.mesh.vertices[n as usize].uv[0]);
            let wide = u.into_iter().fold(0.0, f32::max) - u.into_iter().fold(1.0, f32::min);
            assert!(wide < 0.2, "{u:?}");
        }
    }

    #[test]
    fn what_bends_the_mesh_bends_what_is_laid_out() {
        let mut head = sheet(1, 2.0, 0.0);
        head.bones.push(Bone {
            name: "Jaw".into(),
            parent: None,
            rest: Frame {
                position: [1.0, 0.0, 0.0],
                ..Frame::IDENTITY
            },
        });
        head.weights = vec![[(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]; 4];
        let stretch = Stretch {
            by: [2.0; 3],
            ..PLAIN
        };
        let bounds = [[0.2; 2], [0.8; 2]];
        let cage = caged(sheet(2, 4.0, 0.0));
        let made = Transfer::new(&head, stretch, &cage, None, bounds).unwrap();
        assert_eq!(made.mesh.bones[0].rest.position, [2.0, 0.0, 0.0]);
        assert_eq!(made.mesh.weights.len(), made.mesh.vertices.len());
        for weights in &made.mesh.weights {
            assert!((weights[0].1 - 1.0).abs() < 1e-5 && weights[0].0 == 0);
        }
    }
}
