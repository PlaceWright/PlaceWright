//! The solid a part collides as, and the hulls of the meshes parts are made from.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;

use placewright_core::part::PartShape;
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::parry::shape::SharedShape;
use rapier3d::parry::transformation::try_convex_hull;
use rapier3d::parry::transformation::vhacd::{VHACDParameters, VHACD};
use rapier3d::parry::transformation::voxelization::FillMode;
use rapier3d::prelude::MassProperties;

use crate::bulk::Bulk;
use crate::films::without_films;
use crate::world::BoxDesc;

/// The smallest half extent a shape is given, in studs. Keeps a zero or negative size
/// from making a degenerate shape.
pub(crate) const MIN_HALF_EXTENT: f32 = 0.0005;

/// The most points a hull of a mesh keeps. A hull of more is thinned to these.
const MOST_POINTS: usize = 96;

/// The most hulls a mesh is cut into.
const MOST_HULLS: u32 = 24;

/// How finely a mesh is looked at to cut it, along its longest side.
const RESOLUTION: u32 = 40;

/// How closely the hulls of a mesh are to follow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fit {
    /// The box round the mesh, which weighs what the mesh does.
    Box,
    /// One hull round the whole mesh.
    Hull,
    /// Cut into hulls where it is hollow.
    Cut,
    /// Cut as closely as this crate cuts.
    Close,
}

/// Names the hulls of one mesh at one fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HullId(u32);

/// The corners of a mesh, in any scale, and the triangles between them.
#[derive(Clone, Copy, Debug)]
pub struct MeshShape<'a> {
    pub corners: &'a [[f32; 3]],
    pub triangles: &'a [[u32; 3]],
}

/// The solids kept of the hulls at each size, by the hulls and the half extents they
/// fill.
type Sized = BTreeMap<(HullId, [u32; 3]), Option<SharedShape>>;

/// How many sizes of meshes are kept beside those that parts have now. Past it, as when a
/// script grows one step by step, those no part has are let go: one is some 10 KB, and a
/// game's effects come to a thousand in a minute.
const SPARE_SIZES: usize = 256;

/// The hulls of the meshes parts collide as, each once however many parts have it.
#[derive(Debug, Default)]
pub struct Hulls {
    made: RefCell<Vec<Option<Made>>>,
    solids: RefCell<Sized>,
    /// How many of those were in use when they were last looked through.
    used: Cell<usize>,
}

/// A mesh cut into the hulls it collides as, for [`Physics::give_hulls`]. It is made from
/// the mesh alone, so a host may have it made on another thread: a large mesh takes most
/// of a second.
///
/// [`Physics::give_hulls`]: crate::Physics::give_hulls
#[derive(Clone, Debug, PartialEq)]
pub struct CutMesh(pub(crate) Option<Made>);

/// One mesh's hulls and what it encloses, in a box from -1 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Made {
    /// The corners of each hull.
    pub(crate) hulls: Vec<Vec<Vector>>,
    pub(crate) bulk: Option<Bulk>,
    /// Whether it is that box itself.
    pub(crate) is_box: bool,
}

impl CutMesh {
    /// Cuts a mesh as closely as `fit` says.
    pub fn new(mesh: MeshShape<'_>, fit: Fit) -> CutMesh {
        CutMesh(Made::new(mesh, fit))
    }
}

impl Made {
    fn new(mesh: MeshShape<'_>, fit: Fit) -> Option<Made> {
        let MeshShape { corners, triangles } = mesh;
        let (placed, size) = in_unit_box(corners)?;
        let bulk = Bulk::of(&placed, triangles, size);
        // The box stays that of the whole mesh, which is what a part's size is of.
        let left = without_films(corners, triangles);
        let (corners, triangles) = match &left {
            Some(left) => {
                let kept = left.corners.iter().map(|n| placed[*n]);
                (kept.collect(), &*left.triangles)
            }
            None => (placed, triangles),
        };
        let whole = hull_points(&corners)?;
        let hulls = match fit {
            Fit::Box => {
                let side = |n: usize, axis: usize| if n >> axis & 1 == 1 { 1.0 } else { -1.0 };
                let corner = |n| Vector::new(side(n, 0), side(n, 1), side(n, 2));
                vec![(0..8).map(corner).collect()]
            }
            Fit::Hull => vec![whole],
            Fit::Cut | Fit::Close => {
                let count = corners.len() as u32;
                let sound = !triangles.is_empty() && triangles.iter().flatten().all(|n| *n < count);
                let cut = if sound {
                    cut(&corners, triangles, fit)
                } else {
                    Vec::new()
                };
                if cut.is_empty() {
                    vec![whole]
                } else {
                    cut
                }
            }
        };
        Some(Made {
            hulls,
            bulk,
            is_box: fit == Fit::Box,
        })
    }
}

impl Hulls {
    /// Makes the hulls of a mesh.
    /// The box round the mesh is what a part's `Size` stretches. `None` for a mesh
    /// that encloses nothing.
    pub fn make(&self, mesh: MeshShape<'_>, fit: Fit) -> Option<HullId> {
        self.keep(CutMesh::new(mesh, fit))
    }

    /// Keeps hulls that have been made. `None` for a mesh that encloses nothing.
    pub fn keep(&self, cut: CutMesh) -> Option<HullId> {
        let made_now = cut.0?;
        let mut made = self.made.borrow_mut();
        made.push(Some(made_now));
        Some(HullId(made.len() as u32 - 1))
    }

    /// Moves the hulls just made, by a share of half the size of the part they are for.
    pub(crate) fn shift(&self, id: HullId, by: [f32; 3]) {
        let mut made = self.made.borrow_mut();
        let Some(Some(made)) = made.get_mut(id.0 as usize) else {
            return;
        };
        if let Some(bulk) = &mut made.bulk {
            bulk.shift(by);
        }
        made.is_box &= by == [0.0; 3];
        for point in made.hulls.iter_mut().flatten() {
            *point += Vector::from(by);
        }
    }

    /// Lets go of the hulls of a mesh no part has any more. Their name is not given
    /// again.
    pub(crate) fn forget(&self, id: HullId) {
        if let Some(hulls) = self.made.borrow_mut().get_mut(id.0 as usize) {
            *hulls = None;
        }
        self.solids.borrow_mut().retain(|(of, _), _| *of != id);
    }

    /// How many hulls those are.
    pub fn count(&self, id: HullId) -> usize {
        let made = self.made.borrow();
        let made = made.get(id.0 as usize).and_then(Option::as_ref);
        made.map_or(0, |made| made.hulls.len())
    }

    /// The mass of a part made from a mesh. `None` for one that weighs what its solid
    /// does.
    pub(crate) fn mass(&self, part: &BoxDesc, density: f32) -> Option<MassProperties> {
        Some(self.bulk(part)?.mass(part.size.map(half), density))
    }

    /// What a part made from a mesh encloses. `None` as for [`mass`](Self::mass).
    pub(crate) fn bulk(&self, part: &BoxDesc) -> Option<Bulk> {
        let of_mesh = || {
            let made = self.made.borrow();
            made.get(part.hulls?.0 as usize)?.as_ref()?.bulk
        };
        part.bulk.or_else(of_mesh)
    }

    fn solid(&self, id: HullId, half: [f32; 3]) -> Option<SharedShape> {
        let key = (id, half.map(f32::to_bits));
        if let Some(solid) = self.solids.borrow().get(&key) {
            return solid.clone();
        }
        let solid = self.stretched(id, half);
        let mut solids = self.solids.borrow_mut();
        if solids.len() >= self.used.get() + SPARE_SIZES {
            let in_use = |solid: &SharedShape| Arc::strong_count(&solid.0) > 1;
            solids.retain(|_, solid| solid.as_ref().is_some_and(in_use));
            self.used.set(solids.len());
        }
        solids.insert(key, solid.clone());
        solid
    }

    fn stretched(&self, id: HullId, [x, y, z]: [f32; 3]) -> Option<SharedShape> {
        let made = self.made.borrow();
        let made = made.get(id.0 as usize)?.as_ref()?;
        if made.is_box {
            return Some(SharedShape::cuboid(x, y, z));
        }
        let mut hulls: Vec<SharedShape> = made
            .hulls
            .iter()
            .filter_map(|points| {
                let points: Vec<Vector> = points
                    .iter()
                    .map(|p| Vector::new(p.x * x, p.y * y, p.z * z))
                    .collect();
                SharedShape::convex_hull(&points)
            })
            .collect();
        match hulls.len() {
            0 => None,
            1 => hulls.pop(),
            _ => Some(SharedShape::compound(
                hulls.into_iter().map(|h| (Pose::IDENTITY, h)).collect(),
            )),
        }
    }
}

/// The corners moved and stretched so that the box round them is from -1 to 1. An axis
/// they do not reach along stays at 0. With them, half the size that box was.
fn in_unit_box(corners: &[[f32; 3]]) -> Option<(Vec<Vector>, [f32; 3])> {
    if corners.len() < 3 || !corners.iter().flatten().all(|n| n.is_finite()) {
        return None;
    }
    let (mut low, mut high) = (corners[0], corners[0]);
    for corner in corners {
        for axis in 0..3 {
            low[axis] = low[axis].min(corner[axis]);
            high[axis] = high[axis].max(corner[axis]);
        }
    }
    let place = |corner: &[f32; 3], axis: usize| {
        let half = (high[axis] - low[axis]) / 2.0;
        if half > 0.0 {
            (corner[axis] - low[axis]) / half - 1.0
        } else {
            0.0
        }
    };
    let all = corners.iter();
    let placed = all.map(|c| Vector::new(place(c, 0), place(c, 1), place(c, 2)));
    let half = [0, 1, 2].map(|axis| (high[axis] - low[axis]) / 2.0);
    Some((placed.collect(), half))
}

/// The corners of the hull round some points, thinned to [`MOST_POINTS`]: those
/// furthest along directions spread evenly over a sphere.
fn hull_points(points: &[Vector]) -> Option<Vec<Vector>> {
    let (corners, _) = try_convex_hull(points).ok()?;
    if corners.len() <= MOST_POINTS {
        return Some(corners);
    }
    let mut kept: Vec<usize> = Vec::new();
    let axes = (0..3).flat_map(|axis| [1.0, -1.0].map(|sign| Vector::AXES[axis] * sign));
    let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
    let around = (0..MOST_POINTS - 6).map(|n| {
        let y = 1.0 - 2.0 * (n as f32 + 0.5) / (MOST_POINTS - 6) as f32;
        let (sin, cos) = (golden * n as f32).sin_cos();
        let across = (1.0 - y * y).sqrt();
        Vector::new(cos * across, y, sin * across)
    });
    for way in axes.chain(around) {
        let furthest = (0..corners.len())
            .max_by(|a, b| corners[*a].dot(way).total_cmp(&corners[*b].dot(way)))?;
        if !kept.contains(&furthest) {
            kept.push(furthest);
        }
    }
    Some(kept.into_iter().map(|at| corners[at]).collect())
}

/// Cuts a mesh into hulls by its hollows.
fn cut(corners: &[Vector], triangles: &[[u32; 3]], fit: Fit) -> Vec<Vec<Vector>> {
    let close = fit == Fit::Close;
    let params = VHACDParameters {
        resolution: if close { RESOLUTION * 2 } else { RESOLUTION },
        concavity: if close { 0.005 } else { 0.02 },
        max_convex_hulls: if close { MOST_HULLS * 2 } else { MOST_HULLS },
        fill_mode: FillMode::FloodFill {
            detect_cavities: false,
        },
        ..VHACDParameters::default()
    };
    let made = VHACD::decompose(&params, corners, triangles, true);
    let hulls = made.compute_exact_convex_hulls(corners, triangles);
    hulls
        .iter()
        .filter_map(|(points, _)| hull_points(points))
        .collect()
}

/// Half a size along one axis, as large as a shape needs.
pub(crate) fn half(n: f32) -> f32 {
    if n.is_finite() {
        (n * 0.5).max(MIN_HALF_EXTENT)
    } else {
        MIN_HALF_EXTENT
    }
}

/// The shape of a part of a `Size`, and how that shape is turned in the part. A part
/// made from a mesh takes the mesh's hulls.
pub(crate) fn solid(
    shape: PartShape,
    size: [f32; 3],
    hulls: Option<(&Hulls, HullId)>,
) -> (SharedShape, Pose) {
    let [x, y, z] = shape.extent(size).map(half);
    let hull = |points: &[[f32; 3]]| {
        let points: Vec<Vector> = points
            .iter()
            .map(|p| Vector::new(p[0] * x, p[1] * y, p[2] * z))
            .collect();
        SharedShape::convex_hull(&points).unwrap_or_else(|| SharedShape::cuboid(x, y, z))
    };
    let own = match shape {
        PartShape::Block => hulls
            .and_then(|(hulls, id)| hulls.solid(id, [x, y, z]))
            .unwrap_or_else(|| SharedShape::cuboid(x, y, z)),
        PartShape::Ball => SharedShape::ball(x),
        PartShape::Cylinder => {
            // The engine's cylinder is round about its Y axis; a part's is about X.
            let turn = Rotation::from_rotation_z(std::f32::consts::FRAC_PI_2);
            let turned = Pose::from_parts(Vector::ZERO, turn);
            return (SharedShape::cylinder(x, y), turned);
        }
        PartShape::Wedge => hull(&[
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [-1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
        ]),
        PartShape::CornerWedge => hull(&[
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, -1.0],
        ]),
    };
    (own, Pose::IDENTITY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh<'a>(corners: &'a [[f32; 3]], triangles: &'a [[u32; 3]]) -> MeshShape<'a> {
        MeshShape { corners, triangles }
    }

    /// A box from the origin, 12 triangles facing out, added to a mesh.
    fn add_box(
        corners: &mut Vec<[f32; 3]>,
        triangles: &mut Vec<[u32; 3]>,
        low: [f32; 3],
        high: [f32; 3],
    ) {
        let first = corners.len() as u32;
        for n in 0..8 {
            let pick = |axis: usize| {
                if n >> axis & 1 == 1 {
                    high[axis]
                } else {
                    low[axis]
                }
            };
            corners.push([pick(0), pick(1), pick(2)]);
        }
        let faces = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        for [a, b, c, d] in faces {
            triangles.push([a, b, c].map(|n| n + first));
            triangles.push([a, c, d].map(|n| n + first));
        }
    }

    #[test]
    fn the_sizes_a_mesh_grew_through_are_let_go_and_those_in_use_are_not() {
        let hulls = Hulls::default();
        let corners = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let mesh = MeshShape {
            corners: &corners,
            triangles: &[],
        };
        let id = hulls.make(mesh, Fit::Hull).unwrap();
        let size = |n: usize| [1.0 + n as f32 / 64.0, 2.0, 3.0];
        // More parts than are kept to spare.
        let in_use = 0..SPARE_SIZES * 2;
        let parts: Vec<_> = in_use.clone().map(|n| hulls.solid(id, size(n))).collect();
        for n in 0..3000 {
            hulls.solid(id, size(10_000 + n));
            assert!(hulls.solids.borrow().len() <= parts.len() + SPARE_SIZES);
        }
        for (n, part) in in_use.zip(&parts) {
            let again = hulls.solid(id, size(n)).unwrap();
            assert!(Arc::ptr_eq(&again.0, &part.as_ref().unwrap().0));
        }
        // One that is wanted again is as it was.
        let [x, y, z] = size(10_000);
        let again = hulls.solid(id, [x, y, z]).unwrap().compute_local_aabb();
        assert!((again.extents() - Vector::new(x, y, z) * 2.0).length() < 1e-2);
    }

    #[test]
    fn a_hollow_mesh_is_cut_and_one_hull_fills_it() {
        // An L: a floor and a wall.
        let (mut corners, mut triangles) = (Vec::new(), Vec::new());
        add_box(&mut corners, &mut triangles, [0.0; 3], [8.0, 1.0, 4.0]);
        add_box(
            &mut corners,
            &mut triangles,
            [0.0, 1.0, 0.0],
            [1.0, 8.0, 4.0],
        );
        let hulls = Hulls::default();
        let whole = hulls.make(mesh(&corners, &triangles), Fit::Hull).unwrap();
        let cut = hulls.make(mesh(&corners, &triangles), Fit::Cut).unwrap();
        assert_eq!(hulls.count(whole), 1);
        assert!(hulls.count(cut) > 1);
        let size = [8.0, 8.0, 4.0];
        let inside = |id| {
            let (solid, _) = solid(PartShape::Block, size, Some((&hulls, id)));
            // Over the floor and clear of the wall, but under the slope of the hull.
            let hollow = solid.contains_local_point(Vector::new(-1.0, -1.0, 0.0));
            let floor = solid.contains_local_point(Vector::new(2.0, -3.5, 0.0));
            (hollow, floor)
        };
        assert_eq!(inside(whole), (true, true));
        assert_eq!(inside(cut), (false, true));
    }

    /// Studio's masses of the same meshes, each the same at every `CollisionFidelity`.
    #[test]
    fn a_mesh_weighs_what_it_encloses() {
        let ell = [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 1.0],
            [1.0, 1.0],
            [1.0, 4.0],
            [0.0, 4.0],
        ];
        let corners: Vec<[f32; 3]> = [0.0, 1.0]
            .iter()
            .flat_map(|z| ell.map(|[x, y]| [x, y, *z]))
            .collect();
        let mut triangles = Vec::new();
        for [a, b, c] in [[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5]] {
            triangles.push([c, b, a]);
            triangles.push([a + 6, b + 6, c + 6]);
        }
        for i in 0..6 {
            let j = (i + 1) % 6;
            triangles.extend([[i, j, j + 6], [i, j + 6, i + 6]]);
        }
        let hulls = Hulls::default();
        let weigh = |corners: &[[f32; 3]], triangles: &[[u32; 3]], fit, size: [f32; 3]| {
            let id = hulls.make(mesh(corners, triangles), fit).unwrap();
            let part = BoxDesc {
                size,
                hulls: Some(id),
                cframe: placewright_core::value::CFrame::IDENTITY,
                shape: PartShape::Block,
                motion: crate::world::Motion::Dynamic,
                collides: true,
                surface: crate::world::Surface::PLASTIC,
                bulk: None,
                group: None,
            };
            let own = hulls.mass(&part, 1.0).unwrap();
            // From the box's low corner, as the meshes are written.
            let middle: [f32; 3] = own.local_com.into();
            let middle = [0, 1, 2].map(|n| middle[n] + size[n] / 2.0);
            (own, own.mass(), middle)
        };
        let near = |had: [f32; 3], wanted: [f32; 3]| {
            assert!((0..3).all(|n| (had[n] - wanted[n]).abs() < 1e-3), "{had:?}");
        };
        let size = [4.0, 4.0, 1.0];
        for fit in [Fit::Box, Fit::Hull, Fit::Cut, Fit::Close] {
            let (_, mass, middle) = weigh(&corners, &triangles, fit, size);
            assert!((mass - 7.0).abs() < 1e-3);
            near(middle, [1.35714, 1.35714, 0.5]);
        }
        let mut inside: Vec<[u32; 3]> = triangles.iter().map(|[a, b, c]| [*c, *b, *a]).collect();
        inside.reverse();
        assert!((weigh(&corners, &inside, Fit::Hull, size).1 - 7.0).abs() < 1e-3);
        // With two of its sides gone.
        let open = &triangles[..triangles.len() - 4];
        let (_, mass, middle) = weigh(&corners, open, Fit::Cut, size);
        assert!((mass - 3.85333).abs() < 1e-3, "{mass}");
        near(middle, [2.03567, 0.63218, 0.5]);
        // Two boxes in each other weigh no more than the box round them.
        let (mut two, mut sides) = (Vec::new(), Vec::new());
        add_box(&mut two, &mut sides, [0.0; 3], [2.0; 3]);
        let (own, mass, _) = weigh(&two, &sides, Fit::Cut, [2.0, 4.0, 6.0]);
        // One box alone turns as the engine's own does.
        let known = SharedShape::cuboid(1.0, 2.0, 3.0).mass_properties(1.0);
        assert!((mass - 48.0).abs() < 1e-3);
        let turns = |of: MassProperties| {
            let mut all: [f32; 3] = of.principal_inertia().into();
            all.sort_by(f32::total_cmp);
            all
        };
        assert!((0..3).all(|n| (turns(own)[n] / turns(known)[n] - 1.0).abs() < 1e-3));
        add_box(&mut two, &mut sides, [1.0, 0.0, 0.0], [3.0, 2.0, 2.0]);
        let (_, mass, middle) = weigh(&two, &sides, Fit::Cut, [3.0, 2.0, 2.0]);
        assert!((mass - 12.0).abs() < 1e-3);
        near(middle, [1.5, 1.0, 1.0]);
        // Sheets that cross enclose nothing.
        let cross = [
            [0.0, 0.0, 2.0],
            [4.0, 0.0, 2.0],
            [4.0, 4.0, 2.0],
            [0.0, 4.0, 2.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 4.0],
            [2.0, 4.0, 4.0],
            [2.0, 4.0, 0.0],
        ];
        let sheets = [[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        let (_, mass, middle) = weigh(&cross, &sheets, Fit::Hull, [4.0; 3]);
        assert!((mass - 3.2).abs() < 1e-3);
        near(middle, [2.0; 3]);
    }

    #[test]
    fn a_mesh_that_is_none_makes_no_hull() {
        let hulls = Hulls::default();
        assert_eq!(hulls.make(mesh(&[], &[]), Fit::Cut), None);
        assert_eq!(hulls.make(mesh(&[[f32::NAN; 3]; 4], &[]), Fit::Hull), None);
        // Triangles that name no corner leave the hull round the corners.
        let corners = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let id = hulls.make(mesh(&corners, &[[0, 1, 99]]), Fit::Cut).unwrap();
        assert_eq!(hulls.count(id), 1);
    }

    #[test]
    fn a_round_hull_is_thinned() {
        let mut ball = Vec::new();
        for a in 0..40 {
            for b in 0..40 {
                let (u, v) = (
                    a as f32 / 40.0 * std::f32::consts::TAU,
                    b as f32 / 39.0 * std::f32::consts::PI,
                );
                ball.push(Vector::new(u.cos() * v.sin(), v.cos(), u.sin() * v.sin()));
            }
        }
        let points = hull_points(&ball).unwrap();
        assert!(points.len() <= MOST_POINTS && points.len() > 40);
    }
}
