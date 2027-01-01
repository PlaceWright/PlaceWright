//! Films: what is left where a part was to be cut off flush with another's side and the
//! numbers of their places fell a hair short of it.
//!
//! A trunk 3.22 studs tall that a wedge cuts off aslant keeps, of a wedge 0.00002 studs
//! too high, a sheet that thin over the whole of its foot. Nobody sees it, but a hull goes
//! round it: the trunk would collide as if it had never been cut.

use rapier3d::math::Vector;
use rapier3d::parry::bounding_volume::{Aabb, BoundingVolume};
use rapier3d::parry::partitioning::{Bvh, BvhBuildStrategy};

/// The thickest a film is, in studs, and as a share of the mesh's longest side, whichever
/// is less. A place a thousand studs out is rounded to some 0.0001.
const THICK: f32 = 5e-4;
const THICK_SHARE: f32 = 1e-4;

/// The least it is, as a share of that side. Nearer than that, two faces are at one place:
/// a leaf or a flag drawn from both of its sides, which is meant.
const THIN_SHARE: f32 = 1e-6;

/// The most `dot` of two faces' normals may be for them to be the two sides of a film.
const BACK_TO_BACK: f32 = -0.999;

/// How far off a triangle's sides a point may be and be over it, as a share of its height.
const SLACK: f32 = 1e-3;

/// A triangle that has an area.
struct Face {
    corners: [Vector; 3],
    normal: Vector,
}

impl Face {
    /// `None` for one no higher than `thick`: the rim of a film is made of them.
    fn of(corners: [Vector; 3], thick: f32) -> Option<Face> {
        let [a, b, c] = corners;
        let turn = (b - a).cross(c - a);
        let longest = (b - a).length().max((c - b).length()).max((a - c).length());
        let normal = turn.try_normalize()?;
        (turn.length() > longest * thick).then_some(Face { corners, normal })
    }

    /// Its middle, and a point near each of its corners.
    fn points(&self) -> [Vector; 4] {
        let [a, b, c] = self.corners;
        let middle = (a + b + c) / 3.0;
        [a, b, c, middle].map(|at| middle + (at - middle) * 0.9)
    }

    fn is_over(&self, at: Vector) -> bool {
        let [a, b, c] = self.corners;
        [(a, b, c), (b, c, a), (c, a, b)]
            .into_iter()
            .all(|(from, to, third)| {
                let inward = self.normal.cross(to - from);
                inward.dot(at - from) >= -SLACK * inward.dot(third - from)
            })
    }
}

/// A mesh without its films.
pub(crate) struct Left {
    /// Which of its corners are left.
    pub(crate) corners: Vec<usize>,
    /// The triangles between those.
    pub(crate) triangles: Vec<[u32; 3]>,
}

/// Takes the films from a mesh, its corners in studs. `None` for one that has none, or is
/// nothing else.
pub(crate) fn without_films(corners: &[[f32; 3]], triangles: &[[u32; 3]]) -> Option<Left> {
    let corner = |n: u32| corners.get(n as usize).copied().map(Vector::from);
    let bounds = Aabb::from_points(corners.iter().copied().map(Vector::from));
    let longest = bounds.extents().max_element();
    let thick = THICK.min(longest * THICK_SHARE);
    let thin = longest * THIN_SHARE;
    if thin >= thick {
        return None;
    }
    let face = |[a, b, c]: [u32; 3]| Face::of([corner(a)?, corner(b)?, corner(c)?], thick);
    let faces: Vec<Option<Face>> = triangles.iter().map(|triangle| face(*triangle)).collect();
    let boxes = faces.iter().enumerate().filter_map(|(n, face)| {
        let corners = face.as_ref()?.corners;
        Some((n, Aabb::from_points(corners).loosened(thick)))
    });
    let near = Bvh::from_iter(BvhBuildStrategy::Binned, boxes);
    // A face is of a film if all of it has another close behind it that faces away.
    let is_film = |face: &Face| {
        face.points().into_iter().all(|at| {
            let here = Aabb::new(at, at);
            let mut behind = near.intersect_aabb(&here);
            behind.any(|n| {
                faces[n as usize].as_ref().is_some_and(|other| {
                    let apart = other.normal.dot(other.corners[0] - at);
                    other.normal.dot(face.normal) < BACK_TO_BACK
                        && (thin..=thick).contains(&apart)
                        && other.is_over(at)
                })
            })
        })
    };
    let films: Vec<bool> = faces
        .iter()
        .map(|face| face.as_ref().is_some_and(is_film))
        .collect();
    if !films.contains(&true) {
        return None;
    }
    // The rim goes with it.
    let rest = (triangles.iter().zip(faces.iter().zip(films)))
        .filter(|(_, (face, film))| face.is_some() && !film)
        .map(|(triangle, _)| *triangle);
    let mut left: Vec<[u32; 3]> = rest.collect();
    let mut numbers = vec![None; corners.len()];
    let mut kept = Vec::new();
    for n in left.iter_mut().flatten() {
        *n = *numbers[*n as usize].get_or_insert_with(|| {
            kept.push(*n as usize);
            kept.len() as u32 - 1
        });
    }
    (!left.is_empty()).then_some(Left {
        corners: kept,
        triangles: left,
    })
}

#[cfg(test)]
mod tests {
    use placewright_mesh::{Join, Solid};

    use super::*;
    use crate::shape::{solid, Fit, Hulls, MeshShape};
    use placewright_core::part::PartShape;

    const LEVEL: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    fn block(size: [f32; 3], at: [f32; 3]) -> Solid {
        Solid::block().placed(size, LEVEL, at)
    }

    fn read(solid: Solid) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
        let mesh = solid.into_mesh();
        let corners = mesh.vertices.iter().map(|vertex| vertex.position);
        (corners.collect(), mesh.triangles)
    }

    #[test]
    fn a_trunk_cut_aslant_collides_so_where_the_cut_left_a_film() {
        let size = [1.3, 3.22, 1.3];
        // As a place had it, and the other ways it may fall short.
        for (up, aside) in [
            (1.68e-5, 3.9e-6),
            (1e-4, 0.0),
            (1.68e-5, -1e-4),
            (-1e-4, 0.0),
        ] {
            for trunk in [block(size, [0.0; 3]), {
                let upright = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
                Solid::cylinder().placed([3.22, 1.3, 1.3], upright, [0.0; 3])
            }] {
                let wedge =
                    Solid::wedge().placed([4.0, 1.3, 1.3], LEVEL, [0.55, -0.96 + up, aside]);
                let (corners, triangles) = read(trunk.join(&wedge, Join::Subtract).unwrap());
                let hulls = Hulls::default();
                // A fin down the side is one face with the side itself, which stays: one hull
                // goes round it, and only cutting parts the two.
                let whole = [Fit::Hull].into_iter().filter(|_| aside >= 0.0);
                for fit in [Fit::Cut, Fit::Close].into_iter().chain(whole) {
                    let mesh = MeshShape {
                        corners: &corners,
                        triangles: &triangles,
                    };
                    let made = hulls.make(mesh, fit).unwrap();
                    let (solid, _) = solid(PartShape::Block, size, Some((&hulls, made)));
                    let has = |y, z| solid.contains_local_point(Vector::new(0.1, y, z));
                    let what = format!("{fit:?} of one {up} up and {aside} aside");
                    assert!(has(1.5, 0.6) && has(-1.3, -0.5) && has(-0.5, 0.3), "{what}");
                    assert!(!has(-1.3, 0.0) && !has(-0.7, 0.5), "{what}");
                }
            }
        }
    }

    #[test]
    fn what_is_thin_and_meant_stays() {
        let apart = |solids: Vec<Solid>| Solid::all(solids, Join::Union).unwrap();
        let floor = || block([20.0, 1.0, 20.0], [0.0; 3]);
        // A thin sheet over a hole, one that is all there is, and a whole block.
        let sheet = block([4.0, 0.002, 4.0], [12.0, 0.4, 0.0]);
        let none = [
            read(apart(vec![floor(), sheet.clone()])),
            read(sheet),
            read(block([20.0, 1e-4, 20.0], [0.0; 3])),
            read(floor()),
        ];
        for (corners, triangles) in none {
            assert!(without_films(&corners, &triangles).is_none());
        }
        // A leaf drawn from both sides, which has no thickness at all.
        let (mut corners, mut triangles) = read(floor());
        let first = corners.len() as u32;
        corners.extend([[10.0, 3.0, 0.0], [14.0, 3.0, 0.0], [14.0, 3.0, 4.0]]);
        triangles.push([first, first + 1, first + 2]);
        triangles.push([first, first + 2, first + 1]);
        assert!(without_films(&corners, &triangles).is_none());
        // Triangles that name no corner are left to who cuts the mesh.
        triangles.push([900, 901, 902]);
        assert!(without_films(&corners, &triangles).is_none());
    }
}
