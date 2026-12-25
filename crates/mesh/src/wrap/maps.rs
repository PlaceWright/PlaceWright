//! Fitting maps: images that say where a garment keeps its shape instead of taking that
//! of the body, as a buckle on a belt does.
//!
//! [The public
//! reference](https://create.roblox.com/docs/reference/engine/classes/WrapLayer) says
//! what each of the three kinds lets a point do. What a point goes by is here its patch:
//! those of its kind that the garment's triangles join. A patch goes to where its points
//! were fitted as nearly as its kind lets it, all as one.

use std::collections::HashMap;

use super::Vector;
use crate::edit::near::{dot, sub};
use crate::read::unit;
use crate::{Mesh, Vertex};

/// What a patch may do besides move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps {
    /// Turn, and grow alike every way.
    RotateUniformScale,
    /// Grow alike every way.
    UniformScale,
    /// Grow along each axis of the body by itself.
    NonUniformScale,
}

/// One fitting map: how far each point goes by its patch, over the garment's image.
#[derive(Clone, Debug)]
pub struct FitMap {
    pub keeps: Keeps,
    pub width: usize,
    pub height: usize,
    /// The red of each pixel, row after row from the top.
    pub red: Vec<u8>,
    /// The axes of the body's root, as the garment's part sees them.
    pub axes: [[f32; 3]; 3],
}

impl FitMap {
    fn at(&self, uv: [f32; 2]) -> f32 {
        let pixel = |n: f32, count: usize| {
            let along = n.rem_euclid(1.0) * count as f32;
            (along as usize).min(count.saturating_sub(1))
        };
        // The far edge of an image is its own and not the near one again.
        let [u, v] = uv.map(|n| if n == 1.0 { 1.0 - f32::EPSILON } else { n });
        let at = pixel(v, self.height) * self.width + pixel(u, self.width);
        self.red.get(at).map_or(0.0, |red| f32::from(*red) / 255.0)
    }
}

fn root(of: &mut [usize], mut at: usize) -> usize {
    while of[at] != at {
        of[at] = of[of[at]];
        at = of[at];
    }
    at
}

/// Moves the fitted points that a map holds. `from` is where each was and how it faced.
/// `own` is how much of the size it was made at a patch keeps, from 0, where it is as
/// large as the body has it, to 1.
pub(super) fn keep_shape(
    maps: &[FitMap],
    own: f32,
    mesh: &Mesh,
    from: &[(Vector, Vector)],
    out: &mut [Vertex],
) {
    if maps.is_empty() {
        return;
    }
    // The map with the most to say at a point is the only one there.
    let held: Vec<Option<(usize, f32)>> = mesh
        .vertices
        .iter()
        .map(|vertex| {
            let each = maps.iter().map(|map| map.at(vertex.uv)).enumerate();
            let most = each.reduce(|a, b| if b.1 > a.1 { b } else { a });
            most.filter(|(_, share)| *share > 0.0)
        })
        .collect();
    let mut joined: Vec<usize> = (0..held.len()).collect();
    let mut join = |a: usize, b: usize| {
        let kind = |n: usize| held[n].map(|(map, _)| map);
        if kind(a).is_some() && kind(a) == kind(b) {
            let (a, b) = (root(&mut joined, a), root(&mut joined, b));
            joined[a.max(b)] = a.min(b);
        }
    };
    let mut places = HashMap::new();
    for (point, vertex) in mesh.vertices.iter().enumerate() {
        let place = vertex.position.map(f32::to_bits);
        let first = *places.entry(place).or_insert(point);
        join(first, point);
    }
    for [a, b, c] in &mesh.triangles {
        join(*a as usize, *b as usize);
        join(*b as usize, *c as usize);
        join(*a as usize, *c as usize);
    }
    let mut patches: HashMap<usize, Vec<(usize, f32)>> = HashMap::new();
    for (point, held) in held.iter().enumerate() {
        if let Some((_, share)) = held {
            let patch = root(&mut joined, point);
            patches.entry(patch).or_default().push((point, *share));
        }
    }
    for (patch, points) in patches {
        let Some(map) = held[patch].map(|(map, _)| &maps[map]) else {
            continue;
        };
        let pairs = points
            .iter()
            .map(|(point, share)| (from[*point].0, out[*point].position, *share));
        let mut whole = Whole::of(map, &pairs.collect::<Vec<_>>());
        whole.by = whole.by.map(|by| by + own.clamp(0.0, 1.0) * (1.0 - by));
        for (point, share) in points {
            let (at, normal) = whole.carry(from[point]);
            let vertex = &mut out[point];
            let between = |a: Vector, b: Vector| [0, 1, 2].map(|i| a[i] + share * (b[i] - a[i]));
            vertex.position = between(vertex.position, at);
            vertex.normal = unit(between(vertex.normal, normal));
        }
    }
}

/// How a patch goes as a whole.
struct Whole {
    middle: Vector,
    to: Vector,
    /// Turned into these axes, stretched along each, and out of the second.
    axes: [[f32; 3]; 3],
    by: Vector,
    out: [[f32; 3]; 3],
}

fn columns(m: &[[f32; 3]; 3], v: Vector) -> Vector {
    [0, 1, 2].map(|column| (0..3).map(|row| m[row][column] * v[row]).sum())
}

fn rows(m: &[[f32; 3]; 3], v: Vector) -> Vector {
    m.map(|row| dot(row, v))
}

/// How much longer, from the sums of lengths there and here.
fn growth(there: f32, here: f32) -> f32 {
    let by = there / here;
    if here > 1e-9 && by.is_finite() && by > 1e-3 {
        by
    } else {
        1.0
    }
}

impl Whole {
    /// The nearest to each point's own way, given as where it was, where it was fitted
    /// and how much it counts.
    fn of(map: &FitMap, pairs: &[(Vector, Vector, f32)]) -> Whole {
        let weight: f32 = pairs.iter().map(|(_, _, share)| share).sum();
        let middle = |of: fn(&(Vector, Vector, f32)) -> Vector| {
            [0, 1, 2].map(|axis| {
                let sum: f32 = pairs.iter().map(|pair| of(pair)[axis] * pair.2).sum();
                sum / weight
            })
        };
        let (from, to) = (middle(|pair| pair.0), middle(|pair| pair.1));
        let off = pairs
            .iter()
            .map(|(a, b, share)| (sub(*a, from), sub(*b, to), *share));
        let off: Vec<_> = off.collect();
        let sum = |of: &dyn Fn(&(Vector, Vector, f32)) -> f32| off.iter().map(of).sum::<f32>();
        let here = sum(&|(a, _, share)| dot(*a, *a) * share);
        let one = map.axes;
        let (axes, by, out) = match map.keeps {
            Keeps::UniformScale => {
                let by = growth(sum(&|(a, b, share)| dot(*a, *b) * share), here);
                (one, [by; 3], one)
            }
            Keeps::NonUniformScale => {
                let by = [0, 1, 2].map(|axis| {
                    let along = |v: Vector| columns(&one, v)[axis];
                    growth(
                        sum(&|(a, b, share)| along(*a) * along(*b) * share),
                        sum(&|(a, _, share)| along(*a) * along(*a) * share),
                    )
                });
                (one, by, one)
            }
            Keeps::RotateUniformScale => {
                let turn = turned(&off);
                let by = growth(sum(&|(a, b, share)| dot(rows(&turn, *a), *b) * share), here);
                (IDENTITY, [by; 3], turn)
            }
        };
        Whole {
            middle: from,
            to,
            axes,
            by,
            out,
        }
    }

    fn carry(&self, (at, normal): (Vector, Vector)) -> (Vector, Vector) {
        let own = columns(&self.axes, sub(at, self.middle));
        let to = rows(&self.out, [0, 1, 2].map(|i| own[i] * self.by[i]));
        let facing = columns(&self.axes, normal);
        let facing = rows(&self.out, [0, 1, 2].map(|i| facing[i] / self.by[i]));
        ([0, 1, 2].map(|i| self.to[i] + to[i]), unit(facing))
    }
}

const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The turn that takes the first of each pair nearest to the second, after Horn's
/// *Closed-form solution of absolute orientation using unit quaternions*: the
/// quaternion a matrix of their products stretches most.
fn turned(pairs: &[(Vector, Vector, f32)]) -> [[f32; 3]; 3] {
    let mut s = [[0.0_f64; 3]; 3];
    for (a, b, share) in pairs {
        for (row, a) in s.iter_mut().zip(a) {
            for (n, b) in row.iter_mut().zip(b) {
                *n += f64::from(a * b * share);
            }
        }
    }
    let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = s;
    let mut m = [
        [xx + yy + zz, yz - zy, zx - xz, xy - yx],
        [yz - zy, xx - yy - zz, xy + yx, zx + xz],
        [zx - xz, xy + yx, yy - xx - zz, yz + zy],
        [xy - yx, zx + xz, yz + zy, zz - xx - yy],
    ];
    let size: f64 = m.iter().flatten().map(|n| n.abs()).sum();
    if size < 1e-12 {
        return IDENTITY;
    }
    // Made so that no way is stretched backwards, the longest of all wins in time.
    for (n, row) in m.iter_mut().enumerate() {
        row[n] += size;
    }
    let mut q = [1.0, 1e-3, 1e-3, 1e-3];
    for _ in 0..500 {
        let next = m.map(|row| (0..4).map(|n| row[n] * q[n]).sum::<f64>());
        let long = next.iter().map(|n| n * n).sum::<f64>().sqrt();
        q = next.map(|n| n / long);
    }
    let [w, x, y, z] = q;
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
    .map(|row| row.map(|n| n as f32))
}
