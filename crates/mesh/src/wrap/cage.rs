//! Cages as surfaces: which point of one is which of another, and how what stands on one
//! is carried as it is laid on the other.

use std::collections::HashMap;

use super::near::Near;
use super::plain::{place, Plain};
use super::skin::{mixed_shares, Shares};
use super::{Cage, Vector, THERE};
use crate::edit::near::{apart, mixed};
use crate::math::{cross, dot, sub, unit};
use crate::Frame;

/// How near two image coordinates are taken for one.
const SAME_UV: f32 = 5e-4;

/// How near two corners are taken for one, in studs.
const SAME_PLACE: f32 = 1e-4;

type Matrix = [[f32; 3]; 3];

/// What a corner of an inner cage is laid on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Known {
    pub at: Vector,
    /// The point of the body itself that this is over.
    pub base: Vector,
    /// The bones that move it.
    pub skin: Shares,
}

impl Known {
    pub fn still(at: Vector, skin: Shares) -> Known {
        Known { at, base: at, skin }
    }
}

/// Finds corners by their image coordinates.
struct Corners {
    uvs: Vec<[f32; 2]>,
    cells: HashMap<[i32; 2], Vec<usize>>,
}

fn cell(uv: [f32; 2]) -> [i32; 2] {
    uv.map(|n| (n / (2.0 * SAME_UV)).floor() as i32)
}

impl Corners {
    fn new(uvs: Vec<[f32; 2]>) -> Corners {
        let mut cells: HashMap<_, Vec<usize>> = HashMap::new();
        for (number, uv) in uvs.iter().enumerate() {
            cells.entry(cell(*uv)).or_default().push(number);
        }
        Corners { uvs, cells }
    }

    /// The corner with these coordinates; of several, the one `off` says is nearest.
    fn find(&self, uv: [f32; 2], off: impl Fn(usize) -> f32) -> Option<usize> {
        let [x, y] = cell(uv);
        let around = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (i, j)));
        let near = around
            .filter_map(|(i, j)| self.cells.get(&[x.saturating_add(i), y.saturating_add(j)]))
            .flatten();
        let away = |number: usize| {
            let [u, v] = sub2(self.uvs[number], uv);
            u.abs().max(v.abs())
        };
        let same = near.copied().filter(|number| away(*number) <= SAME_UV);
        same.min_by(|a, b| {
            // One that is exact comes before one that is near.
            let exact = |number: usize| away(number) > SAME_UV / 10.0;
            exact(*a).cmp(&exact(*b)).then(off(*a).total_cmp(&off(*b)))
        })
    }
}

fn sub2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// How much of a point of an image each corner of a triangle over it is, if it is in it.
fn within([a, b, c]: [[f32; 2]; 3], at: [f32; 2]) -> Option<[f32; 3]> {
    let turn = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
    let (ab, ac, to) = (sub2(b, a), sub2(c, a), sub2(at, a));
    let whole = turn(ab, ac);
    if whole.abs() < 1e-12 {
        return None;
    }
    let (v, w) = (turn(to, ac) / whole, turn(ab, to) / whole);
    let shares = [1.0 - v - w, v, w];
    shares.iter().all(|share| *share >= -1e-3).then_some(shares)
}

/// A surface that a garment can be laid on.
pub(super) struct Outside {
    corners: Corners,
    known: Vec<Known>,
    triangles: Vec<[u32; 3]>,
}

impl Outside {
    pub fn new(cage: &Cage, known: Vec<Known>) -> Outside {
        let vertices = cage.mesh.vertices.iter();
        Outside {
            corners: Corners::new(vertices.map(|vertex| vertex.uv).collect()),
            known,
            triangles: cage.mesh.triangles.clone(),
        }
    }

    /// A cage as it is, which nothing moves.
    pub fn of_cage(cage: &Cage, part: &Frame) -> Outside {
        let corners = cage.corners(part).into_iter();
        let known = corners.map(|at| Known::still(at, Shares::default()));
        Outside::new(cage, known.collect())
    }

    /// The point with these image coordinates. `close` settles which of several.
    fn find(&self, uv: [f32; 2], close: Vector) -> Option<Known> {
        let off = |number: usize| apart(self.known[number].at, close);
        if let Some(corner) = self.corners.find(uv, off) {
            return Some(self.known[corner]);
        }
        self.triangles.iter().find_map(|triangle| {
            let numbers = triangle.map(|n| n as usize);
            let shares = within(numbers.map(|n| self.corners.uvs[n]), uv)?;
            let known = numbers.map(|n| self.known[n]);
            Some(Known {
                at: mixed(known.map(|known| known.at), shares),
                base: mixed(known.map(|known| known.base), shares),
                skin: mixed_shares(known.map(|known| known.skin), shares),
            })
        })
    }
}

/// The inner cage of a garment.
pub(super) struct Inner {
    /// Its corners as it was made, those at one place made one.
    points: Vec<Vector>,
    /// Which of those each corner of the mesh is.
    of: Vec<usize>,
    corners: Corners,
    triangles: Vec<[u32; 3]>,
    near: Near,
    /// What each point is laid on, how what stands there turns, which way the surface
    /// faces there now, and how much of its height is left.
    laid: Vec<Known>,
    turns: Vec<Matrix>,
    faces: Vec<Vector>,
    left: Vec<f32>,
}

/// A point of a garment once it is carried.
pub(super) struct Moved {
    pub at: Vector,
    pub normal: Vector,
    pub skin: Shares,
}

impl Inner {
    /// `None` for a cage with no surface.
    pub fn new(cage: &Cage, part: &Frame) -> Option<Inner> {
        let mut points: Vec<Vector> = Vec::new();
        let mut places: HashMap<[i64; 3], usize> = HashMap::new();
        let corners = cage.corners(part);
        let of: Vec<usize> = corners
            .into_iter()
            .map(|at| {
                let place = at.map(|n| (f64::from(n) / f64::from(SAME_PLACE)).round() as i64);
                *places.entry(place).or_insert_with(|| {
                    points.push(at);
                    points.len() - 1
                })
            })
            .collect();
        let triangles = cage.mesh.triangles.iter();
        let joined = triangles.map(|corners| corners.map(|n| of[n as usize] as u32));
        let triangles: Vec<[u32; 3]> = joined
            .filter(|[a, b, c]| a != b && b != c && a != c)
            .collect();
        if triangles.is_empty() {
            return None;
        }
        let uvs = cage.mesh.vertices.iter().map(|vertex| vertex.uv).collect();
        Some(Inner {
            near: Near::new(&points, &triangles),
            left: vec![1.0; points.len()],
            points,
            of,
            corners: Corners::new(uvs),
            triangles,
            laid: Vec::new(),
            turns: Vec::new(),
            faces: Vec::new(),
        })
    }

    /// Whether any corner is on one of the surfaces.
    pub fn meets(&self, surfaces: &[Outside]) -> bool {
        let mut corners = self.of.iter().zip(&self.corners.uvs);
        corners.any(|(point, uv)| {
            let find = |on: &Outside| on.find(*uv, self.points[*point]);
            surfaces.iter().any(|on| find(on).is_some())
        })
    }

    /// The point of the topmost surface that each point belongs on, `lift` of the way
    /// there from the body. What belongs on none goes on the `plain` limbs by where it is;
    /// with none of those it goes as those beside it do, and `still`
    /// says of one that has none where it is.
    pub fn lay_on(
        &self,
        surfaces: &[Outside],
        lift: f32,
        plain: &[Plain],
        still: impl Fn(Vector) -> Known,
    ) -> Vec<Known> {
        let mut found: Vec<Option<(Known, f32)>> = vec![None; self.points.len()];
        for (point, uv) in self.of.iter().zip(&self.corners.uvs) {
            let own = self.points[*point];
            let Some(known) = surfaces.iter().rev().find_map(|on| on.find(*uv, own)) else {
                continue;
            };
            // Corners at one place may be at several of an image: the middle of them all.
            match &mut found[*point] {
                Some((sum, count)) => {
                    for axis in 0..3 {
                        sum.at[axis] += known.at[axis];
                        sum.base[axis] += known.base[axis];
                    }
                    *count += 1.0;
                }
                none => *none = Some((known, 1.0)),
            }
        }
        let mut found: Vec<Option<Known>> = found
            .into_iter()
            .map(|of| {
                of.map(|(sum, count)| {
                    let base = sum.base.map(|n| n / count);
                    let at = sum.at.map(|n| n / count);
                    Known {
                        at: [0, 1, 2].map(|axis| base[axis] + lift * (at[axis] - base[axis])),
                        base,
                        skin: sum.skin,
                    }
                })
            })
            .collect();
        if !plain.is_empty() && found.iter().any(Option::is_none) {
            let faces = self.faces_of(&self.points);
            for ((found, at), way) in found.iter_mut().zip(&self.points).zip(faces) {
                if found.is_none() {
                    *found = place(plain, *at, way);
                }
            }
        }
        self.spread(&mut found, &still);
        let all = found.into_iter().zip(&self.points);
        all.map(|(known, at)| known.unwrap_or_else(|| still(*at)))
            .collect()
    }

    /// Has the points with nowhere to go move as those beside them, ring after ring.
    fn spread(&self, found: &mut [Option<Known>], still: &impl Fn(Vector) -> Known) {
        loop {
            let mut sums: HashMap<usize, (Vector, Vector, f32)> = HashMap::new();
            for triangle in &self.triangles {
                let numbers = triangle.map(|n| n as usize);
                for lost in numbers.into_iter().filter(|n| found[*n].is_none()) {
                    for (beside, known) in numbers.iter().filter_map(|n| Some((*n, found[*n]?))) {
                        let (at, base, count) = sums.entry(lost).or_default();
                        for axis in 0..3 {
                            at[axis] += known.at[axis] - self.points[beside][axis];
                            base[axis] += known.base[axis] - self.points[beside][axis];
                        }
                        *count += 1.0;
                    }
                }
            }
            if sums.is_empty() {
                return;
            }
            for (lost, (at, base, count)) in sums {
                let own = self.points[lost];
                found[lost] = Some(Known {
                    at: [0, 1, 2].map(|axis| own[axis] + at[axis] / count),
                    base: [0, 1, 2].map(|axis| own[axis] + base[axis] / count),
                    skin: still(own).skin,
                });
            }
        }
    }

    /// The cage with its points laid so.
    pub fn carried(mut self, laid: Vec<Known>) -> Inner {
        let old = self.faces_of(&self.points);
        let places: Vec<Vector> = laid.iter().map(|known| known.at).collect();
        let new = self.faces_of(&places);
        // What takes the edges at a point, and the way it faces, to where they are now.
        let count = self.points.len();
        let mut from = vec![[[0.0; 3]; 3]; count];
        let mut to = vec![[[0.0; 3]; 3]; count];
        let mut long = vec![(0.0_f32, 0.0_f32); count];
        for triangle in &self.triangles {
            for n in 0..3 {
                let a = triangle[n] as usize;
                for other in [triangle[(n + 1) % 3], triangle[(n + 2) % 3]] {
                    let b = other as usize;
                    let edge = sub(self.points[b], self.points[a]);
                    add_product(&mut from[a], edge, edge, 1.0);
                    add_product(&mut to[a], sub(places[b], places[a]), edge, 1.0);
                    long[a].0 += dot(edge, edge);
                    long[a].1 += 1.0;
                }
            }
        }
        self.turns = (0..count)
            .map(|n| {
                let (sum, edges) = long[n];
                let weight = if edges > 0.0 { sum / edges } else { 1.0 };
                add_product(&mut from[n], old[n], old[n], weight);
                add_product(&mut to[n], new[n], old[n], weight);
                // Edges all in one line say nothing of the way across.
                for axis in 0..3 {
                    from[n][axis][axis] += 1e-4 * weight;
                    to[n][axis][axis] += 1e-4 * weight;
                }
                inverse(&from[n]).map_or(IDENTITY, |back| product(&to[n], &back))
            })
            .collect();
        self.faces = new;
        self.laid = laid;
        self
    }

    fn faces_of(&self, places: &[Vector]) -> Vec<Vector> {
        faces(places, &self.triangles)
    }

    /// Leaves this share of the height over the body.
    pub fn press(&mut self, to: f32) {
        for left in &mut self.left {
            *left *= to;
        }
    }

    /// Leaves this share of the height wherever a garment over it has cloth, which is
    /// where its cages are apart.
    pub fn press_under(&mut self, inner: &Cage, outer: &Cage, part: &Frame, to: f32) {
        let [inner, outer] = [inner, outer].map(|cage| Outside::of_cage(cage, part));
        let mut least = vec![1.0_f32; self.points.len()];
        for (point, uv) in self.of.iter().zip(&self.corners.uvs) {
            let own = self.points[*point];
            let Some((low, high)) = inner.find(*uv, own).zip(outer.find(*uv, own)) else {
                continue;
            };
            let there = (apart(low.at, high.at).sqrt() / THERE).min(1.0);
            least[*point] = least[*point].min(1.0 + there * (to - 1.0));
        }
        for (left, least) in self.left.iter_mut().zip(least) {
            *left *= least;
        }
    }

    pub fn floor(&mut self, least: f32) {
        for left in &mut self.left {
            *left = left.max(least);
        }
    }

    /// The outer cage of the same garment, carried with it, for the next to lie on.
    pub fn outside(&self, outer: &Cage, part: &Frame) -> Outside {
        let corners = outer.corners(part).into_iter();
        let known = corners.zip(&outer.mesh.vertices).map(|(at, vertex)| {
            let off = |corner: usize| apart(self.points[self.of[corner]], at);
            let (corners, shares) = match self.corners.find(vertex.uv, off) {
                Some(corner) => ([self.of[corner] as u32; 3], [1.0, 0.0, 0.0]),
                None => self.nearest(at),
            };
            let on = self.stand(at, corners, shares, 0.0);
            Known {
                at: on.at,
                base: self.mix(corners, shares, |n| self.laid[n].base),
                skin: on.skin,
            }
        });
        Outside::new(outer, known.collect())
    }

    fn nearest(&self, at: Vector) -> ([u32; 3], [f32; 3]) {
        self.near.find(at).unwrap_or(([0; 3], [1.0, 0.0, 0.0]))
    }

    fn mix(&self, corners: [u32; 3], shares: [f32; 3], of: impl Fn(usize) -> Vector) -> Vector {
        mixed(corners.map(|n| of(n as usize)), shares)
    }

    /// Where a point comes to that stands on this point of the cage.
    fn stand(&self, at: Vector, corners: [u32; 3], shares: [f32; 3], shrink: f32) -> Moved {
        let foot = self.mix(corners, shares, |n| self.points[n]);
        let laid = self.mix(corners, shares, |n| self.laid[n].at);
        let base = self.mix(corners, shares, |n| self.laid[n].base);
        let face = unit(self.mix(corners, shares, |n| self.faces[n]));
        let turn = self.turn(corners, shares);
        let height = times(&turn, sub(at, foot));
        let nearer = shrink * dot(height, face).abs();
        let left: f32 = (0..3)
            .map(|n| self.left[corners[n] as usize] * shares[n])
            .sum();
        let at = [0, 1, 2].map(|axis| {
            let stands = laid[axis] + height[axis] - nearer * face[axis];
            base[axis] + left * (stands - base[axis])
        });
        Moved {
            at,
            normal: face,
            skin: mixed_shares(corners.map(|n| self.laid[n as usize].skin), shares),
        }
    }

    fn turn(&self, corners: [u32; 3], shares: [f32; 3]) -> Matrix {
        let turns = corners.map(|n| self.turns[n as usize]);
        [0, 1, 2].map(|row| mixed(turns.map(|turn| turn[row]), shares))
    }

    /// Where a point of the garment comes to, `shrink` of its height nearer.
    pub fn carry(&self, at: Vector, normal: Vector, shrink: f32) -> Moved {
        let (corners, shares) = self.nearest(at);
        let moved = self.stand(at, corners, shares, shrink);
        let [x, y, z] = self.turn(corners, shares);
        // What is square to a surface stays so by the turn's cofactors.
        let turned = times(&[cross(y, z), cross(z, x), cross(x, y)], normal);
        let long = dot(turned, turned);
        Moved {
            normal: if long > 1e-12 {
                unit(turned.map(|n| n / long.sqrt()))
            } else {
                normal
            },
            ..moved
        }
    }
}

/// Which way a surface faces at each of its points.
pub(super) fn faces(places: &[Vector], triangles: &[[u32; 3]]) -> Vec<Vector> {
    let mut sums = vec![[0.0; 3]; places.len()];
    for triangle in triangles {
        let [a, b, c] = triangle.map(|n| places[n as usize]);
        let way = cross(sub(b, a), sub(c, a));
        for n in triangle {
            let sum = &mut sums[*n as usize];
            *sum = [0, 1, 2].map(|axis| sum[axis] + way[axis]);
        }
    }
    // A cage corner is far less than a stud wide: its sums are small numbers.
    sums.into_iter()
        .map(|sum| unit(sum.map(|n| n * 1e6)))
        .collect()
}

const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Adds `a` times `b` lying down, so many times.
fn add_product(sum: &mut Matrix, a: Vector, b: Vector, times: f32) {
    for (row, a) in sum.iter_mut().zip(a) {
        for (n, b) in row.iter_mut().zip(b) {
            *n += a * b * times;
        }
    }
}

fn times(m: &Matrix, v: Vector) -> Vector {
    m.map(|row| dot(row, v))
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    a.map(|row| [0, 1, 2].map(|column| (0..3).map(|k| row[k] * b[k][column]).sum()))
}

fn inverse(m: &Matrix) -> Option<Matrix> {
    let [a, b, c] = m;
    let sides = [cross(*b, *c), cross(*c, *a), cross(*a, *b)];
    let whole = dot(*a, sides[0]);
    whole
        .is_normal()
        .then(|| [0, 1, 2].map(|row| [0, 1, 2].map(|column| sides[column][row] / whole)))
}
