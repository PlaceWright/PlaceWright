//! What of a mesh that is edited is near a point or on a line.

use super::{EditMesh, Id, Kind};

type Vector = [f32; 3];

pub(crate) fn sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The square of how far apart two points are.
pub(crate) fn apart(a: Vector, b: Vector) -> f32 {
    let off = sub(a, b);
    dot(off, off)
}

/// A point of the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub face: Id,
    pub at: [f32; 3],
    /// How much of the point is each of the three vertices.
    pub shares: [f32; 3],
    pub vertices: [Id; 3],
}

/// How much of the nearest point of a triangle is each of its corners. After the regions
/// of a triangle in Ericson's *Real-Time Collision Detection*.
pub(crate) fn nearest([a, b, c]: [Vector; 3], point: Vector) -> [f32; 3] {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let to = |corner| {
        let to = sub(point, corner);
        (dot(ab, to), dot(ac, to))
    };
    let share = |part: f32, whole: f32| if whole > 0.0 { part / whole } else { 0.0 };
    let (d1, d2) = to(a);
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let (d3, d4) = to(b);
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let along = share(d1, d1 - d3);
        return [1.0 - along, along, 0.0];
    }
    let (d5, d6) = to(c);
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let along = share(d2, d2 - d6);
        return [1.0 - along, 0.0, along];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 >= d3 && d5 >= d6 {
        let along = share(d4 - d3, (d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - along, along];
    }
    let whole = va + vb + vc;
    let (v, w) = (share(vb, whole), share(vc, whole));
    [1.0 - v - w, v, w]
}

/// How far along a line a triangle is, as a share of its length, and how much of the
/// point is each corner. After Möller and Trumbore.
fn crossed([a, b, c]: [Vector; 3], from: Vector, along: Vector) -> Option<(f32, [f32; 3])> {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let side = cross(along, ac);
    let whole = dot(ab, side);
    if whole == 0.0 {
        return None;
    }
    let to = sub(from, a);
    let v = dot(to, side) / whole;
    let up = cross(to, ab);
    let w = dot(along, up) / whole;
    let far = dot(ac, up) / whole;
    let is_in = v >= 0.0 && w >= 0.0 && v + w <= 1.0 && (0.0..=1.0).contains(&far);
    is_in.then_some((far, [1.0 - v - w, v, w]))
}

impl EditMesh {
    /// Each triangle: its face, its vertices' numbers and where they are.
    fn each_triangle(&self) -> impl Iterator<Item = (u32, [u32; 3], [Vector; 3])> + '_ {
        self.faces.iter().flat_map(move |(number, face)| {
            let parted = self.parted(face).into_iter();
            parted.map(move |corners| {
                let vertices = corners.map(|corner| face.ids[0][corner]);
                (number, vertices, vertices.map(|vertex| self.at(vertex)))
            })
        })
    }

    /// The best of the triangles by what `of` makes of each: the least.
    fn best(&self, of: impl Fn([Vector; 3]) -> Option<(f32, [f32; 3])>) -> Option<Spot> {
        let mut best: Option<(f32, Spot)> = None;
        for (face, vertices, at) in self.each_triangle() {
            let Some((far, shares)) = of(at) else {
                continue;
            };
            if best.as_ref().is_some_and(|(least, _)| *least <= far) {
                continue;
            }
            let spot = Spot {
                face: Id::new(Kind::Face, face),
                at: mixed(at, shares),
                shares,
                vertices: vertices.map(|vertex| Id::new(Kind::Vertex, vertex)),
            };
            best = Some((far, spot));
        }
        best.map(|(_, spot)| spot)
    }

    /// The point of the surface nearest to a point.
    pub fn closest_on_surface(&self, point: [f32; 3]) -> Option<Spot> {
        self.best(|at| {
            let shares = nearest(at, point);
            Some((apart(mixed(at, shares), point), shares))
        })
    }

    /// The first point of the surface, seen from either side, on the way from a point as
    /// far as `along` reaches.
    pub fn raycast(&self, from: [f32; 3], along: [f32; 3]) -> Option<Spot> {
        self.best(|at| crossed(at, from, along))
    }

    pub fn closest_vertex(&self, point: [f32; 3]) -> Option<Id> {
        let far = self.vertices.iter().map(|(n, of)| (n, apart(of.at, point)));
        let least = far.min_by(|a, b| a.1.total_cmp(&b.1));
        least.map(|(number, _)| Id::new(Kind::Vertex, number))
    }

    pub fn vertices_within(&self, middle: [f32; 3], radius: f32) -> Vec<Id> {
        let within = |at| apart(at, middle).sqrt() <= radius;
        let inside = self.vertices.iter().filter(|(_, point)| within(point.at));
        inside.map(|(n, _)| Id::new(Kind::Vertex, n)).collect()
    }
}

pub(crate) fn mixed(at: [Vector; 3], shares: [f32; 3]) -> Vector {
    [0, 1, 2].map(|i| (0..3).map(|corner| at[corner][i] * shares[corner]).sum())
}
