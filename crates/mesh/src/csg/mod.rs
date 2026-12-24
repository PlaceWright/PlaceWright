//! Solids joined, cut and crossed: what a union is made into from the parts it was
//! made of.
//!
//! A [`Solid`] is flat faces round a closed space. To combine two, each one's faces are
//! split by the planes of the other's and told apart by whether they lie inside it: the
//! planes are kept as a tree that halves space again and again, as is usual for this
//! ([binary space partitioning](https://en.wikipedia.org/wiki/Binary_space_partitioning)).
//! A face none of which is cut away is kept as it was, so solids that hardly touch
//! gain few faces.

mod cells;
mod hull;
mod laid;
mod merge;
mod near;
mod seams;
mod shapes;
mod split;
mod tree;

use std::collections::HashMap;
use std::rc::Rc;

use laid::{Laid, Relaid};
use seams::Seams;
use tree::{Lies, Tree};

use crate::{Mesh, Vertex};

type Point = [f64; 3];

/// Within this of a plane is on it, where a solid is [about](Solid::even) sixteen across:
/// ten times what the numbers of a mesh file round to there.
const ON: f64 = 1e-5;

/// The most faces a solid may have. One that would have more is given up.
const MOST_FACES: usize = 60_000;

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The points in front of it have a `dot` with `normal` above `off`.
#[derive(Clone, Copy, Debug)]
struct Plane {
    normal: Point,
    off: f64,
}

impl Plane {
    /// The plane of a face's corners, or `None` for a face with no area.
    fn of(corners: &[Point]) -> Option<Plane> {
        // The sum over the sides is right for any flat face, however short a side.
        let mut sum = [0.0; 3];
        for (a, b) in sides(corners) {
            let turn = cross(sub(a, corners[0]), sub(b, corners[0]));
            for axis in 0..3 {
                sum[axis] += turn[axis];
            }
        }
        let length = dot(sum, sum).sqrt();
        if !length.is_finite() || length <= 1e-10 {
            return None;
        }
        let normal = sum.map(|n| n / length);
        let off = corners.iter().map(|at| dot(*at, normal)).sum::<f64>() / corners.len() as f64;
        Some(Plane { normal, off })
    }

    fn over(&self, at: Point) -> f64 {
        dot(self.normal, at) - self.off
    }
}

/// Each side of a face, from one corner to the next.
fn sides<T: Copy>(corners: &[T]) -> impl Iterator<Item = (T, T)> + '_ {
    let next = corners.iter().cycle().skip(1);
    corners.iter().copied().zip(next.copied())
}

/// A flat convex face, its corners anticlockwise seen from outside.
#[derive(Clone, Debug)]
struct Face {
    corners: Vec<Point>,
    plane: Plane,
    color: [u8; 3],
    /// How the mesh it is of has its image, its shading and its colours lie over it.
    laid: Option<Rc<Laid>>,
}

/// Where a face is about a plane.
enum Side {
    Front,
    Back,
    On,
    Across(Option<Face>, Option<Face>),
}

impl Face {
    fn new(corners: Vec<Point>, color: [u8; 3]) -> Option<Face> {
        let plane = Plane::of(&corners)?;
        Some(Face {
            corners,
            plane,
            color,
            laid: None,
        })
    }

    fn turned(mut self) -> Face {
        self.corners.reverse();
        self.plane.normal = self.plane.normal.map(|n| -n);
        self.plane.off = -self.plane.off;
        self.laid = self.laid.map(|laid| Rc::new(laid.turned()));
        self
    }

    fn about(&self, plane: &Plane) -> Side {
        let over: Vec<f64> = self.corners.iter().map(|at| plane.over(*at)).collect();
        let front = over.iter().any(|n| *n > ON);
        let back = over.iter().any(|n| *n < -ON);
        match (front, back) {
            (true, false) => Side::Front,
            (false, true) => Side::Back,
            (false, false) => Side::On,
            (true, true) => {
                let (mut ahead, mut behind) = (Vec::new(), Vec::new());
                for ((a, b), (at_a, at_b)) in sides(&over).zip(sides(&self.corners)) {
                    if a >= -ON {
                        ahead.push(at_a);
                    }
                    if a <= ON {
                        behind.push(at_a);
                    }
                    if a > ON && b < -ON || a < -ON && b > ON {
                        let share = a / (a - b);
                        let at = [0, 1, 2].map(|n| at_a[n] + (at_b[n] - at_a[n]) * share);
                        ahead.push(at);
                        behind.push(at);
                    }
                }
                let part = |corners: Vec<Point>| {
                    // What is cut off keeps the whole's plane, which is the surer one.
                    (corners.len() >= 3 && Plane::of(&corners).is_some()).then_some(Face {
                        corners,
                        plane: self.plane,
                        color: self.color,
                        laid: self.laid.clone(),
                    })
                };
                Side::Across(part(ahead), part(behind))
            }
        }
    }
}

/// How two solids are put together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    /// All that is in either.
    Union,
    /// What is in the first and not in the second.
    Subtract,
    /// What is in both.
    Intersect,
}

/// Flat faces round a closed space, each of a colour.
#[derive(Clone, Debug, Default)]
pub struct Solid {
    faces: Vec<Face>,
}

impl Solid {
    /// A solid of flat convex faces, the corners of each anticlockwise seen from
    /// outside.
    pub fn of_faces(faces: impl IntoIterator<Item = Vec<[f64; 3]>>, color: [u8; 3]) -> Solid {
        let faces = faces.into_iter().filter_map(|face| Face::new(face, color));
        Solid {
            faces: faces.collect(),
        }
    }

    /// The solid a mesh is the surface of. A mesh that is not closed has no inside to
    /// speak of, and what is made of it is not to be relied on.
    pub fn of_mesh(mesh: &Mesh, color: [u8; 3]) -> Solid {
        let faces = mesh.triangles.iter().filter_map(|triangle| {
            let corners = triangle.map(|n| &mesh.vertices[n as usize]);
            let places = corners.map(|corner| corner.position.map(f64::from));
            let mut face = Face::new(places.to_vec(), color)?;
            face.laid = Laid::over(places, corners).map(Rc::new);
            Some(face)
        });
        Solid {
            faces: faces.collect(),
        }
    }

    /// The same, each face of the colour its first corner has in the mesh.
    pub fn of_painted_mesh(mesh: &Mesh) -> Solid {
        let faces = mesh.triangles.iter().filter_map(|triangle| {
            let corners = triangle.map(|n| &mesh.vertices[n as usize]);
            let [r, g, b, _] = corners[0].color;
            let places = corners.map(|corner| corner.position.map(f64::from));
            Face::new(places.to_vec(), [r, g, b])
        });
        Solid {
            faces: faces.collect(),
        }
    }

    pub fn colored(mut self, color: [u8; 3]) -> Solid {
        for face in &mut self.faces {
            face.color = color;
        }
        self
    }

    /// The solid with the start of an image, and no more of it, over all of its faces.
    pub fn without_image(mut self) -> Solid {
        let mut relaid = Relaid::default();
        for face in &mut self.faces {
            face.laid = relaid.of(&face.laid, Laid::without_image);
        }
        self
    }

    /// The solid stretched by `size` along each axis, then turned by the rows of
    /// `rotation`, then moved. A size of nothing along an axis leaves nothing of it.
    pub fn placed(&self, size: [f32; 3], rotation: [[f32; 3]; 3], position: [f32; 3]) -> Solid {
        let size = size.map(f64::from);
        // A turn kept as 32-bit numbers is only nearly one, and flat faces stay flat
        // under it all the same.
        let place = |at: &Point| {
            let at = [0, 1, 2].map(|n| at[n] * size[n]);
            let turned = rotation.map(|row| dot(row.map(f64::from), at));
            [0, 1, 2].map(|n| turned[n] + f64::from(position[n]))
        };
        let mut relaid = Relaid::default();
        let faces = self.faces.iter().filter_map(|face| {
            let mut placed = Face::new(face.corners.iter().map(place).collect(), face.color)?;
            placed.laid = relaid.of(&face.laid, |laid| laid.placed(size, rotation, position));
            Some(placed)
        });
        Solid {
            faces: faces.collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The lowest and the highest corner of the box round it.
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for at in self.faces.iter().flat_map(|face| &face.corners) {
            for axis in 0..3 {
                low[axis] = low[axis].min(at[axis]);
                high[axis] = high[axis].max(at[axis]);
            }
        }
        if self.faces.is_empty() {
            return ([0.0; 3], [0.0; 3]);
        }
        (low, high)
    }

    /// The space it takes, in cubic studs.
    pub fn volume(&self) -> f64 {
        let sixths = self.faces.iter().flat_map(|face| {
            let first = face.corners[0];
            let turns = face.corners.windows(2);
            turns.map(move |side| dot(first, cross(side[0], side[1])))
        });
        sixths.sum::<f64>() / 6.0
    }

    /// Puts two solids together, or gives `None` when what comes of it has too many
    /// faces. What is cut open shows the colour of what cut it.
    pub fn join(&self, other: &Solid, how: Join) -> Option<Solid> {
        let by = Solid::even([self, other]);
        if by == 1.0 {
            return self.join_even(other, how);
        }
        let joined = self.sized(by).join_even(&other.sized(by), how)?;
        Some(joined.sized(1.0 / by))
    }

    /// What to multiply solids by so that their furthest corner is from 8 to 16 away: a
    /// power of two, which loses nothing. How near is near goes by that size, so a wall a
    /// thousand studs long is cut as surely as a coin.
    fn even<'a>(solids: impl IntoIterator<Item = &'a Solid>) -> f64 {
        let faces = solids.into_iter().flat_map(|solid| &solid.faces);
        let all = faces.flat_map(|face| &face.corners).flatten();
        let reach = all.fold(0.0_f64, |most, n| most.max(n.abs()));
        if reach.is_normal() {
            2.0_f64.powi(3 - reach.log2().floor() as i32)
        } else {
            1.0
        }
    }

    fn sized(&self, by: f64) -> Solid {
        if by == 1.0 {
            return self.clone();
        }
        let mut relaid = Relaid::default();
        let face = |face: &Face| Face {
            corners: face.corners.iter().map(|at| at.map(|n| n * by)).collect(),
            plane: Plane {
                off: face.plane.off * by,
                ..face.plane
            },
            color: face.color,
            laid: relaid.of(&face.laid, |laid| laid.sized(by)),
        };
        Solid {
            faces: self.faces.iter().map(face).collect(),
        }
    }

    fn join_even(&self, other: &Solid, how: Join) -> Option<Solid> {
        let ((low, high), (from, to)) = (self.bounds(), other.bounds());
        let apart = (0..3).any(|axis| high[axis] < from[axis] - ON || low[axis] > to[axis] + ON);
        if apart || self.is_empty() || other.is_empty() {
            let mut faces = self.faces.clone();
            match how {
                Join::Union => faces.extend(other.faces.iter().cloned()),
                Join::Subtract => {}
                Join::Intersect => faces.clear(),
            }
            return (faces.len() <= MOST_FACES).then_some(Solid { faces });
        }
        // Faces at one place of both are kept once, of the first solid.
        let of_first: &[Lies] = match how {
            Join::Union => &[OUTSIDE, SAME],
            Join::Subtract => &[OUTSIDE, FACING],
            Join::Intersect => &[INSIDE, SAME],
        };
        let of_second = match how {
            Join::Union => OUTSIDE,
            Join::Subtract | Join::Intersect => INSIDE,
        };
        let mut faces = self.kept(other, of_first)?;
        let cut = other.kept(self, &[of_second])?;
        faces.extend(cut.into_iter().map(|face| match how {
            Join::Subtract => face.turned(),
            _ => face,
        }));
        (faces.len() <= MOST_FACES).then_some(Solid { faces })
    }

    /// The pieces of the faces that lie in one of these ways about the other solid.
    fn kept(&self, other: &Solid, keep: &[Lies]) -> Option<Vec<Face>> {
        let tree = Tree::of(&other.faces);
        if tree.nodes.len() > MOST_FACES {
            return None;
        }
        let (low, high) = other.bounds();
        let mut faces = Vec::new();
        for face in &self.faces {
            let is_apart = (0..3).any(|axis| {
                let along = face.corners.iter().map(|at| at[axis]);
                along.clone().all(|n| n < low[axis] - ON)
                    || along.clone().all(|n| n > high[axis] + ON)
            });
            if is_apart || other.is_empty() {
                faces.extend(keep.contains(&OUTSIDE).then(|| face.clone()));
                continue;
            }
            let pieces = tree.place(face);
            let count = pieces.len();
            let kept: Vec<Face> = pieces
                .into_iter()
                .filter(|(_, lies)| keep.contains(lies))
                .map(|(piece, _)| piece)
                .collect();
            if kept.len() == count {
                faces.push(face.clone());
            } else {
                faces.extend(kept);
            }
            if faces.len() > MOST_FACES {
                return None;
            }
        }
        Some(faces)
    }

    /// Puts many solids together, each half of them first, so that none is gone through
    /// more than it must be. `None` as for [`join`](Self::join), and an empty solid for
    /// none.
    pub fn all(mut solids: Vec<Solid>, how: Join) -> Option<Solid> {
        while solids.len() > 1 {
            let mut next = Vec::with_capacity(solids.len().div_ceil(2));
            for pair in solids.chunks(2) {
                next.push(match pair {
                    [a, b] => a.join(b, how)?,
                    rest => rest[0].clone(),
                });
            }
            solids = next;
        }
        Some(solids.pop().unwrap_or_default())
    }

    /// The solid as a mesh about the middle of the box round it, each face shaded
    /// flat and each vertex of its face's colour.
    pub fn into_mesh(self) -> Mesh {
        self.to_mesh(false)
    }

    /// The same, but each face that is of a [mesh](Self::of_mesh) keeps that mesh's image
    /// coordinates and shading, and its colours tinted by the face's.
    pub fn into_own_mesh(self) -> Mesh {
        self.to_mesh(true)
    }

    fn to_mesh(&self, own: bool) -> Mesh {
        let by = Solid::even([self]);
        let mut mesh = self.sized(by).to_even_mesh(own);
        for vertex in &mut mesh.vertices {
            vertex.position = vertex.position.map(|n| (f64::from(n) / by) as f32);
        }
        mesh
    }

    fn to_even_mesh(&self, own: bool) -> Mesh {
        let (low, high) = self.bounds();
        let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
        let seams = Seams::of(&self.faces);
        let mut mesh = Mesh::default();
        // Faces side by side in one plane share their corners.
        let mut known: HashMap<([u32; 8], [u8; 4]), u32> = HashMap::new();
        for face in &self.faces {
            let corners = seams.along(&face.corners);
            let [r, g, b] = face.color;
            let flat = Vertex {
                normal: face.plane.normal.map(|n| n as f32),
                color: [r, g, b, 255],
                ..Vertex::default()
            };
            let laid = face.laid.as_ref().filter(|_| own);
            let mut add = |at: Point| {
                let mut vertex = laid.map_or(flat, |laid| {
                    let mut vertex = laid.at(at, face.plane.normal);
                    for (own, tint) in vertex.color.iter_mut().zip(face.color) {
                        *own = (u16::from(*own) * u16::from(tint) / 255) as u8;
                    }
                    vertex
                });
                vertex.position = [0, 1, 2].map(|axis| (at[axis] - middle[axis]) as f32);
                let ([x, y, z], [nx, ny, nz]) = (vertex.position, vertex.normal);
                let [u, v] = vertex.uv;
                let key = [x, y, z, nx, ny, nz, u, v].map(f32::to_bits);
                *known.entry((key, vertex.color)).or_insert_with(|| {
                    mesh.vertices.push(vertex);
                    mesh.vertices.len() as u32 - 1
                })
            };
            let round: Vec<u32> = corners.iter().map(|at| add(*at)).collect();
            if corners.len() == face.corners.len() {
                let fan = (1..round.len() - 1).map(|n| [round[0], round[n], round[n + 1]]);
                mesh.triangles.extend(fan);
                continue;
            }
            // With corners in a row along a side, a fan from one of them would have
            // triangles of no area: it is from the middle.
            let share = 1.0 / corners.len() as f64;
            let sum = |axis: usize| corners.iter().map(|at| at[axis]).sum::<f64>();
            let hub = add([0, 1, 2].map(|axis| sum(axis) * share));
            mesh.triangles
                .extend(sides(&round).map(|(a, b)| [hub, a, b]));
        }
        mesh
    }
}

const OUTSIDE: Lies = Lies {
    before: false,
    behind: false,
};
const INSIDE: Lies = Lies {
    before: true,
    behind: true,
};
/// A piece in the other solid's surface, facing as it does; and facing it.
const SAME: Lies = Lies {
    before: false,
    behind: true,
};
const FACING: Lies = Lies {
    before: true,
    behind: false,
};

#[cfg(test)]
mod tests;
