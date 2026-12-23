//! Solids joined, cut and crossed: what a union is made into from the parts it was
//! made of.
//!
//! A [`Solid`] is flat faces round a closed space. To combine two, each one's faces are
//! split by the planes of the other's and told apart by whether they lie inside it: the
//! planes are kept as a tree that halves space again and again, as is usual for this
//! ([binary space partitioning](https://en.wikipedia.org/wiki/Binary_space_partitioning)).
//! A face none of which is cut away is kept as it was, so solids that hardly touch
//! gain few faces.

mod shapes;

use std::collections::HashMap;

use crate::{Mesh, Vertex};

type Point = [f64; 3];

/// Within this many studs of a plane is on it.
const ON: f64 = 1e-4;

/// The most faces a solid may have. One that would have more is given up.
const MOST_FACES: usize = 60_000;

/// How many faces are tried as the one to split by, for the one that cuts fewest.
const TRIED: usize = 12;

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
        })
    }

    fn turned(mut self) -> Face {
        self.corners.reverse();
        self.plane.normal = self.plane.normal.map(|n| -n);
        self.plane.off = -self.plane.off;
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
                    })
                };
                Side::Across(part(ahead), part(behind))
            }
        }
    }
}

/// Space halved by the planes of a solid's faces until each piece is all inside it or
/// all outside.
struct Tree {
    nodes: Vec<Node>,
}

struct Node {
    plane: Plane,
    front: Next,
    back: Next,
}

#[derive(Clone, Copy)]
enum Next {
    Node(usize),
    /// Whether the piece is inside.
    Leaf(bool),
}

/// Where a piece of a face lies: whether what is just before it, and what is just
/// behind it, is inside the other solid.
#[derive(Clone, Copy, PartialEq)]
struct Lies {
    before: bool,
    behind: bool,
}

/// The node a branch hangs from, and whether it is the side before it.
type Under = Option<(usize, bool)>;

impl Tree {
    fn of(faces: &[Face]) -> Tree {
        let mut nodes: Vec<Node> = Vec::new();
        // The faces still to place, and which side of which node they go on.
        let mut left: Vec<(Vec<Face>, Under)> = vec![(faces.to_vec(), None)];
        while let Some((faces, under)) = left.pop() {
            let Some(plane) = splitter(&faces) else {
                continue;
            };
            let at = nodes.len();
            nodes.push(Node {
                plane,
                front: Next::Leaf(false),
                back: Next::Leaf(true),
            });
            match under {
                Some((node, true)) => nodes[node].front = Next::Node(at),
                Some((node, false)) => nodes[node].back = Next::Node(at),
                None => {}
            }
            let (mut front, mut back) = (Vec::new(), Vec::new());
            for face in faces {
                match face.about(&plane) {
                    Side::Front => front.push(face),
                    Side::Back => back.push(face),
                    Side::On => {}
                    Side::Across(ahead, behind) => {
                        front.extend(ahead);
                        back.extend(behind);
                    }
                }
            }
            left.push((front, Some((at, true))));
            left.push((back, Some((at, false))));
        }
        Tree { nodes }
    }

    /// Cuts a face where the solid's surface meets it, and says where each piece lies.
    fn place(&self, face: &Face) -> Vec<(Face, Lies)> {
        struct Item {
            face: Face,
            next: Next,
            /// Of a face in one of the planes: what is still to be asked of what is
            /// behind it, once what is before it is known, and then what that is.
            behind: Option<Next>,
            before: Option<bool>,
        }
        let mut out = Vec::new();
        let mut left = vec![Item {
            face: face.clone(),
            next: if self.nodes.is_empty() {
                Next::Leaf(false)
            } else {
                Next::Node(0)
            },
            behind: None,
            before: None,
        }];
        while let Some(item) = left.pop() {
            let at = match (item.next, item.behind) {
                (Next::Node(at), _) => at,
                (Next::Leaf(inside), Some(behind)) => {
                    left.push(Item {
                        next: behind,
                        behind: None,
                        before: Some(inside),
                        ..item
                    });
                    continue;
                }
                (Next::Leaf(inside), None) => {
                    let lies = Lies {
                        before: item.before.unwrap_or(inside),
                        behind: inside,
                    };
                    out.push((item.face, lies));
                    continue;
                }
            };
            let node = &self.nodes[at];
            match item.face.about(&node.plane) {
                Side::Front => left.push(Item {
                    next: node.front,
                    ..item
                }),
                Side::Back => left.push(Item {
                    next: node.back,
                    ..item
                }),
                Side::On => {
                    let same = dot(item.face.plane.normal, node.plane.normal) > 0.0;
                    let (ahead, back) = if same {
                        (node.front, node.back)
                    } else {
                        (node.back, node.front)
                    };
                    left.push(match (item.behind, item.before) {
                        (None, None) => Item {
                            next: ahead,
                            behind: Some(back),
                            ..item
                        },
                        // Its plane came before, by a hair another: only the side now
                        // asked of matters.
                        (Some(_), _) => Item {
                            next: ahead,
                            ..item
                        },
                        (None, Some(_)) => Item { next: back, ..item },
                    });
                }
                Side::Across(ahead, behind) => {
                    for (face, next) in [(ahead, node.front), (behind, node.back)] {
                        if let Some(face) = face {
                            left.push(Item {
                                face,
                                next,
                                behind: item.behind,
                                before: item.before,
                            });
                        }
                    }
                }
            }
        }
        out
    }
}

/// The plane to split faces by: of a few of theirs, the one that cuts fewest and keeps
/// the two sides most alike.
fn splitter(faces: &[Face]) -> Option<Plane> {
    let step = (faces.len() / TRIED).max(1);
    let worth = |plane: &Plane| {
        let (mut cut, mut front, mut back) = (0_i64, 0_i64, 0_i64);
        // A sample says enough of many.
        for face in faces.iter().step_by((faces.len() / 256).max(1)) {
            let (mut over, mut under) = (false, false);
            for at in &face.corners {
                let n = plane.over(*at);
                over |= n > ON;
                under |= n < -ON;
            }
            match (over, under) {
                (true, true) => cut += 1,
                (true, false) => front += 1,
                (false, true) => back += 1,
                (false, false) => {}
            }
        }
        cut * 8 + (front - back).abs()
    };
    let tried = faces.iter().step_by(step).map(|face| face.plane);
    tried.min_by_key(worth)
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
        let at = |corner: u32| mesh.vertices[corner as usize].position.map(f64::from);
        Solid::of_faces(mesh.triangles.iter().map(|t| t.map(at).to_vec()), color)
    }

    pub fn colored(mut self, color: [u8; 3]) -> Solid {
        for face in &mut self.faces {
            face.color = color;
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
        let faces = self
            .faces
            .iter()
            .filter_map(|face| Face::new(face.corners.iter().map(place).collect(), face.color));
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

    /// The solid as a mesh about the middle of the box round it, each face shaded
    /// flat and each vertex of its face's colour.
    pub fn into_mesh(self) -> Mesh {
        let (low, high) = self.bounds();
        let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
        let seams = Seams::of(&self.faces);
        let mut mesh = Mesh::default();
        for face in &self.faces {
            let corners = seams.along(&face.corners);
            let first = mesh.vertices.len() as u32;
            let [r, g, b] = face.color;
            let mut add = |at: Point| {
                mesh.vertices.push(Vertex {
                    position: [0, 1, 2].map(|axis| (at[axis] - middle[axis]) as f32),
                    normal: face.plane.normal.map(|n| n as f32),
                    uv: [0.0; 2],
                    color: [r, g, b, 255],
                });
            };
            corners.iter().for_each(|at| add(*at));
            let count = corners.len() as u32;
            if corners.len() == face.corners.len() {
                let fan = (1..count - 1).map(|n| [first, first + n, first + n + 1]);
                mesh.triangles.extend(fan);
                continue;
            }
            // With corners in a row along a side, a fan from one of them would have
            // triangles of no area: it is from the middle.
            let share = 1.0 / f64::from(count);
            add([0, 1, 2].map(|axis| corners.iter().map(|at| at[axis]).sum::<f64>() * share));
            let round = (0..count).map(|n| [first + count, first + n, first + (n + 1) % count]);
            mesh.triangles.extend(round);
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

/// Every corner of a solid, to put in the sides of the faces they lie along: a face
/// beside one that was cut has corners along its side it does not know of, and the two
/// would part by a hair where they meet.
struct Seams {
    /// By where they are along X.
    corners: Vec<Point>,
}

impl Seams {
    fn of(faces: &[Face]) -> Seams {
        let mut seen = HashMap::new();
        for at in faces.iter().flat_map(|face| &face.corners) {
            seen.entry(at.map(|n| (n / ON / 4.0).round() as i64))
                .or_insert(*at);
        }
        let mut corners: Vec<Point> = seen.into_values().collect();
        corners.sort_by(|a, b| {
            let by = |n: usize| a[n].total_cmp(&b[n]);
            by(0).then(by(1)).then(by(2))
        });
        Seams { corners }
    }

    fn along(&self, corners: &[Point]) -> Vec<Point> {
        let mut out = Vec::with_capacity(corners.len());
        for (a, b) in sides(corners) {
            out.push(a);
            let way = sub(b, a);
            let long = dot(way, way).sqrt();
            if long < ON {
                continue;
            }
            let near = ON * 4.0;
            let (low, high) = (a[0].min(b[0]) - near, a[0].max(b[0]) + near);
            let from = self.corners.partition_point(|at| at[0] < low);
            let mut found: Vec<(f64, Point)> = Vec::new();
            for at in &self.corners[from..] {
                if at[0] > high {
                    break;
                }
                let to = sub(*at, a);
                let share = dot(to, way) / long;
                if share > near && share < long - near && dot(to, to) - share * share < near * near
                {
                    found.push((share, *at));
                }
            }
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            out.extend(found.into_iter().map(|(_, at)| at));
        }
        out
    }
}

#[cfg(test)]
mod tests;
