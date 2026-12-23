//! The meshes blocks are drawn with: one for each [`Shape`], all in one run of corners.
//!
//! The round and sloped shapes (the head, the ball, the cylinder and the two wedges)
//! are made the same way: a list of triangles, and for each face the triangles turned
//! towards it.
//!
//! Every mesh fills the unit cube about the origin; an instance stretches it to its
//! block's size. A corner is a position and the way the surface points there.
//!
//! The bevelled mesh is a cube whose every corner is given many times over, each with
//! one of the ways a rounded edge or corner points there. The shader pulls each in by
//! the instance's radius and pushes it out along that way, so the rounding is a true
//! radius in studs whatever the block's size.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::ops::Range;
use std::sync::OnceLock;

use placewright_mesh::{Mesh, Vertex};

use crate::frame::plan::{block_mesh, FACE_VERTICES, VERTEX_FLOATS};
use crate::math::unit;
use crate::{Face, Shape};

/// How many flat sides the head's round wall is drawn with.
const HEAD_SIDES: usize = 32;
/// How many strips each rounded rim of the head is drawn with.
const HEAD_RIM_STRIPS: usize = 6;
/// How far in from the wall, and down from the top, a rim's rounding starts, as a
/// share of the head's width and height.
const HEAD_RIM: f32 = 0.2;

/// How many strips half of a bevelled edge is drawn with, from a face to the middle
/// of the edge.
const BEVEL_STRIPS: usize = 3;

/// Every mesh, and where each lies among the corners.
pub(crate) struct Meshes {
    /// The corners of all the meshes, [`VERTEX_FLOATS`] floats each.
    pub vertices: Vec<f32>,
    /// Each round or sloped shape: the whole of it, and the part of it turned towards
    /// each face, in the order of [`Face::ALL`].
    solids: Vec<(Shape, Range<u32>, [Range<u32>; 6])>,
    /// The bevelled block's faces, each with its half of the edges round it, in the
    /// order of [`Face::ALL`].
    bevelled_faces: [Range<u32>; 6],
}

impl Meshes {
    fn solid(&self, shape: Shape) -> &(Shape, Range<u32>, [Range<u32>; 6]) {
        self.solids
            .iter()
            .find(|solid| solid.0 == shape)
            .expect("every shape but the block and the bevelled block is a solid")
    }

    /// The corners that draw the whole of a shape.
    pub fn whole(&self, shape: Shape) -> Range<u32> {
        match shape {
            Shape::Block => 0..Face::ALL.len() as u32 * FACE_VERTICES,
            Shape::Bevelled => self.bevelled_faces[0].start..self.bevelled_faces[5].end,
            _ => self.solid(shape).1.clone(),
        }
    }

    /// The corners that draw what an image on one face of a shape covers. On a block
    /// that is the face. On a round or sloped shape it is every part of the surface
    /// turned towards the face at all, so an image on the front of a head wraps half
    /// way round, and one on the top of a wedge lies on its slope. On a bevelled
    /// block it is the face and the nearer half of each edge round it.
    pub fn face(&self, shape: Shape, face: Face) -> Range<u32> {
        match shape {
            Shape::Block => {
                let start = face.index() as u32 * FACE_VERTICES;
                start..start + FACE_VERTICES
            }
            Shape::Bevelled => self.bevelled_faces[face.index()].clone(),
            _ => self.solid(shape).2[face.index()].clone(),
        }
    }
}

/// The mesh of a shape that fills the unit cube, for what is drawn over it that a block
/// does not show. It has no place in any image. A bevelled block's has square edges.
pub fn shape_mesh(shape: Shape) -> Mesh {
    let meshes = meshes();
    let range = meshes.whole(shape);
    let vertices: Vec<Vertex> = meshes
        .vertices
        .chunks_exact(VERTEX_FLOATS)
        .skip(range.start as usize)
        .take(range.len())
        .map(|corner| Vertex {
            position: [corner[0], corner[1], corner[2]],
            normal: [corner[3], corner[4], corner[5]],
            uv: [0.0; 2],
            color: [255; 4],
        })
        .collect();
    let count = vertices.len() as u32 / 3;
    Mesh {
        vertices,
        triangles: (0..count)
            .map(|i| [0, 1, 2].map(|corner| 3 * i + corner))
            .collect(),
        ..Default::default()
    }
}

/// A triangle: three corners, each a place and the way the surface points there.
type Triangle = [f32; 3 * VERTEX_FLOATS];

/// The meshes, made once.
pub(crate) fn meshes() -> &'static Meshes {
    static MESHES: OnceLock<Meshes> = OnceLock::new();
    MESHES.get_or_init(|| {
        let mut vertices = block_mesh();
        let count = |vertices: &Vec<f32>| (vertices.len() / VERTEX_FLOATS) as u32;
        let mut solids = Vec::new();
        for (shape, triangles) in [
            (Shape::Head, head_triangles()),
            (Shape::Ball, ball_triangles()),
            (Shape::Cylinder, cylinder_triangles()),
            (Shape::Wedge, wedge_triangles()),
            (Shape::CornerWedge, corner_wedge_triangles()),
        ] {
            let start = count(&vertices);
            for triangle in &triangles {
                vertices.extend_from_slice(triangle);
            }
            let whole = start..count(&vertices);
            let faces = Face::ALL.map(|face| {
                let start = count(&vertices);
                let n = face.normal();
                for triangle in &triangles {
                    // The way the triangle points: the sum of its corners' normals.
                    let towards: f32 = (0..3)
                        .map(|corner| {
                            let at = corner * VERTEX_FLOATS + 3;
                            triangle[at] * n[0] + triangle[at + 1] * n[1] + triangle[at + 2] * n[2]
                        })
                        .sum();
                    if towards > 0.01 {
                        vertices.extend_from_slice(triangle);
                    }
                }
                start..count(&vertices)
            });
            solids.push((shape, whole, faces));
        }
        let bevelled_faces = Face::ALL.map(|face| {
            let start = count(&vertices);
            for triangle in bevelled_face(face) {
                vertices.extend_from_slice(&triangle);
            }
            start..count(&vertices)
        });
        Meshes {
            vertices,
            solids,
            bevelled_faces,
        }
    })
}

/// A triangle from three corners, wound anticlockwise seen from outside: from the
/// side the corners' normals point to.
fn triangle(a: [f32; 6], b: [f32; 6], c: [f32; 6]) -> Triangle {
    let side = |from: [f32; 6], to: [f32; 6]| [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let (u, v) = (side(a, b), side(a, c));
    let cross = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let way: f32 = (0..3)
        .map(|axis| cross[axis] * (a[3 + axis] + b[3 + axis] + c[3 + axis]))
        .sum();
    let (b, c) = if way < 0.0 { (c, b) } else { (b, c) };
    let mut out = [0.0; 3 * VERTEX_FLOATS];
    out[..6].copy_from_slice(&a);
    out[6..12].copy_from_slice(&b);
    out[12..].copy_from_slice(&c);
    out
}

/// A flat face of the unit cube's corners, `points` in order round it, pointing
/// `normal`, which need not be of length 1.
fn flat(points: &[[f32; 3]], normal: [f32; 3]) -> Vec<Triangle> {
    let n = unit(normal);
    let corner = |p: [f32; 3]| [p[0], p[1], p[2], n[0], n[1], n[2]];
    (1..points.len() - 1)
        .map(|i| triangle(corner(points[0]), corner(points[i]), corner(points[i + 1])))
        .collect()
}

/// How many flat sides the round of a ball or a cylinder is drawn with.
const ROUND_SIDES: usize = 48;
/// How many bands a ball is drawn with, from pole to pole.
const BALL_BANDS: usize = 24;

/// The ball that fills the unit cube, with smooth normals.
fn ball_triangles() -> Vec<Triangle> {
    let corner = |band: usize, side: usize| {
        let down = std::f32::consts::PI * band as f32 / BALL_BANDS as f32;
        let round = TAU * (side % ROUND_SIDES) as f32 / ROUND_SIDES as f32;
        let n = [
            down.sin() * round.cos(),
            down.cos(),
            down.sin() * round.sin(),
        ];
        [0.5 * n[0], 0.5 * n[1], 0.5 * n[2], n[0], n[1], n[2]]
    };
    let mut triangles = Vec::new();
    for band in 0..BALL_BANDS {
        for side in 0..ROUND_SIDES {
            let (a, b) = (corner(band, side), corner(band, side + 1));
            let (c, d) = (corner(band + 1, side), corner(band + 1, side + 1));
            // The bands at the poles are fans of single triangles.
            if band + 1 < BALL_BANDS {
                triangles.push(triangle(a, c, d));
            }
            if band > 0 {
                triangles.push(triangle(a, d, b));
            }
        }
    }
    triangles
}

/// The cylinder that fills the unit cube, round about X: a smooth wall and two flat
/// ends.
fn cylinder_triangles() -> Vec<Triangle> {
    let at = |side: usize| {
        let round = TAU * (side % ROUND_SIDES) as f32 / ROUND_SIDES as f32;
        (round.cos(), round.sin())
    };
    let mut triangles = Vec::new();
    for side in 0..ROUND_SIDES {
        let ((y0, z0), (y1, z1)) = (at(side), at(side + 1));
        let wall = |x: f32, y: f32, z: f32| [x, 0.5 * y, 0.5 * z, 0.0, y, z];
        let (a, b) = (wall(-0.5, y0, z0), wall(0.5, y0, z0));
        let (c, d) = (wall(-0.5, y1, z1), wall(0.5, y1, z1));
        triangles.push(triangle(a, b, d));
        triangles.push(triangle(a, d, c));
        for end in [-0.5f32, 0.5] {
            let way = end.signum();
            let point = |y: f32, z: f32| [end, 0.5 * y, 0.5 * z, way, 0.0, 0.0];
            triangles.push(triangle(point(0.0, 0.0), point(y0, z0), point(y1, z1)));
        }
    }
    triangles
}

/// The wedge that fills the unit cube: whole bottom and back, the slope rising from
/// the bottom of the front to the top of the back.
fn wedge_triangles() -> Vec<Triangle> {
    let h = 0.5;
    let mut triangles = Vec::new();
    triangles.extend(flat(
        &[[-h, -h, -h], [h, -h, -h], [h, -h, h], [-h, -h, h]],
        [0.0, -1.0, 0.0],
    ));
    triangles.extend(flat(
        &[[-h, -h, h], [h, -h, h], [h, h, h], [-h, h, h]],
        [0.0, 0.0, 1.0],
    ));
    triangles.extend(flat(
        &[[-h, -h, -h], [h, -h, -h], [h, h, h], [-h, h, h]],
        [0.0, 1.0, -1.0],
    ));
    for x in [-h, h] {
        triangles.extend(flat(&[[x, -h, -h], [x, -h, h], [x, h, h]], [x, 0.0, 0.0]));
    }
    triangles
}

/// The corner wedge that fills the unit cube: a pyramid on the whole bottom whose
/// peak stands over the corner at +X and -Z.
fn corner_wedge_triangles() -> Vec<Triangle> {
    let h = 0.5;
    let peak = [h, h, -h];
    let mut triangles = Vec::new();
    triangles.extend(flat(
        &[[-h, -h, -h], [h, -h, -h], [h, -h, h], [-h, -h, h]],
        [0.0, -1.0, 0.0],
    ));
    triangles.extend(flat(&[[h, -h, -h], [h, -h, h], peak], [1.0, 0.0, 0.0]));
    triangles.extend(flat(&[[-h, -h, -h], [h, -h, -h], peak], [0.0, 0.0, -1.0]));
    triangles.extend(flat(&[[-h, -h, -h], [-h, -h, h], peak], [-1.0, 1.0, 0.0]));
    triangles.extend(flat(&[[-h, -h, h], [h, -h, h], peak], [0.0, 1.0, 1.0]));
    triangles
}

/// The head: an upright cylinder whose top and bottom rims are rounded off, as wide,
/// tall and deep as the unit cube. Triangles wound anticlockwise seen from outside,
/// with smooth normals.
fn head_triangles() -> Vec<[f32; 3 * VERTEX_FLOATS]> {
    // The outline from the middle of the top to the middle of the bottom: how far
    // from the axis, how high, and the way the surface points (outwards, upwards).
    let mut outline: Vec<[f32; 4]> = vec![[0.0, 0.5, 0.0, 1.0]];
    let inner = 0.5 - HEAD_RIM;
    for strip in 0..=HEAD_RIM_STRIPS {
        let angle = FRAC_PI_2 * strip as f32 / HEAD_RIM_STRIPS as f32;
        let (out, up) = (angle.sin(), angle.cos());
        outline.push([inner + HEAD_RIM * out, inner + HEAD_RIM * up, out, up]);
    }
    for strip in 0..=HEAD_RIM_STRIPS {
        let angle = FRAC_PI_2 * strip as f32 / HEAD_RIM_STRIPS as f32;
        let (out, up) = (angle.cos(), -angle.sin());
        outline.push([inner + HEAD_RIM * out, -inner + HEAD_RIM * up, out, up]);
    }
    outline.push([0.0, -0.5, 0.0, -1.0]);

    let corner = |point: [f32; 4], side: usize| {
        let angle = TAU * (side % HEAD_SIDES) as f32 / HEAD_SIDES as f32;
        let (x, z) = (angle.cos(), angle.sin());
        [
            point[0] * x,
            point[1],
            point[0] * z,
            point[2] * x,
            point[3],
            point[2] * z,
        ]
    };
    let mut triangles = Vec::new();
    let mut push = |a: [f32; 6], b: [f32; 6], c: [f32; 6]| {
        let mut triangle = [0.0; 3 * VERTEX_FLOATS];
        triangle[..6].copy_from_slice(&a);
        triangle[6..12].copy_from_slice(&b);
        triangle[12..].copy_from_slice(&c);
        triangles.push(triangle);
    };
    for band in outline.windows(2) {
        let (upper, lower) = (band[0], band[1]);
        for side in 0..HEAD_SIDES {
            let (a, b) = (corner(upper, side), corner(upper, side + 1));
            let (c, d) = (corner(lower, side), corner(lower, side + 1));
            // A band that starts or ends on the axis is a fan of single triangles.
            if lower[0] > 0.0 {
                push(a, d, c);
            }
            if upper[0] > 0.0 {
                push(a, b, d);
            }
        }
    }
    triangles
}

/// One face of the bevelled block with the nearer half of each edge and a third of
/// each corner round it. Each corner of a triangle is a corner of the unit cube and
/// the way the surface points there; triangles are wound anticlockwise seen from
/// outside.
fn bevelled_face(face: Face) -> Vec<[f32; 3 * VERTEX_FLOATS]> {
    let (n, u, v) = (face.normal(), face.u_axis(), face.v_axis());
    // Along one side of the face: which end it is nearer, and how far the surface
    // leans over that end's edge, as the tangent of the angle, up to 45 degrees.
    let mut side: Vec<(f32, f32)> = Vec::new();
    for strip in (0..=BEVEL_STRIPS).rev() {
        let angle = std::f32::consts::FRAC_PI_4 * strip as f32 / BEVEL_STRIPS as f32;
        side.push((-1.0, angle.tan()));
    }
    for strip in 0..=BEVEL_STRIPS {
        let angle = std::f32::consts::FRAC_PI_4 * strip as f32 / BEVEL_STRIPS as f32;
        side.push((1.0, angle.tan()));
    }
    let corner = |(su, tu): (f32, f32), (sv, tv): (f32, f32)| {
        let mut out = [0.0; 6];
        let mut length = 0.0;
        for axis in 0..3 {
            out[axis] = 0.5 * (n[axis] + su * u[axis] + sv * v[axis]);
            out[3 + axis] = n[axis] + su * tu * u[axis] + sv * tv * v[axis];
            length += out[3 + axis] * out[3 + axis];
        }
        for way in &mut out[3..] {
            *way /= length.sqrt();
        }
        out
    };
    let mut triangles = Vec::new();
    let mut push = |a: [f32; 6], b: [f32; 6], c: [f32; 6]| {
        let mut triangle = [0.0; 3 * VERTEX_FLOATS];
        triangle[..6].copy_from_slice(&a);
        triangle[6..12].copy_from_slice(&b);
        triangle[12..].copy_from_slice(&c);
        triangles.push(triangle);
    };
    // `u` runs right and `v` down seen from outside, so right then down is clockwise.
    for across in side.windows(2) {
        for down in side.windows(2) {
            let (top_left, top_right) = (corner(across[0], down[0]), corner(across[1], down[0]));
            let (bottom_left, bottom_right) =
                (corner(across[0], down[1]), corner(across[1], down[1]));
            push(bottom_left, bottom_right, top_right);
            push(bottom_left, top_right, top_left);
        }
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corners(range: Range<u32>) -> Vec<[f32; 6]> {
        let all = &meshes().vertices;
        let floats = range.start as usize * VERTEX_FLOATS..range.end as usize * VERTEX_FLOATS;
        all[floats]
            .chunks(VERTEX_FLOATS)
            .map(|c| [c[0], c[1], c[2], c[3], c[4], c[5]])
            .collect()
    }

    #[test]
    fn the_block_comes_first_and_keeps_its_faces() {
        let meshes = meshes();
        assert_eq!(meshes.whole(Shape::Block), 0..36);
        assert_eq!(meshes.face(Shape::Block, Face::Top), 6..12);
        assert_eq!(meshes.whole(Shape::Head).start, 36);
    }

    #[test]
    fn every_solid_fills_its_box_and_is_wound_outwards() {
        for shape in [
            Shape::Head,
            Shape::Ball,
            Shape::Cylinder,
            Shape::Wedge,
            Shape::CornerWedge,
        ] {
            let solid = corners(meshes().whole(shape));
            assert_eq!(solid.len() % 3, 0);
            for axis in 0..3 {
                let most = solid.iter().map(|c| c[axis]).fold(f32::MIN, f32::max);
                let least = solid.iter().map(|c| c[axis]).fold(f32::MAX, f32::min);
                assert!(
                    (most - 0.5).abs() < 1e-6 && (least + 0.5).abs() < 1e-6,
                    "{shape:?}"
                );
            }
            for triangle in solid.chunks(3) {
                let side = |a: [f32; 6], b: [f32; 6]| [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let (u, v) = (
                    side(triangle[0], triangle[1]),
                    side(triangle[0], triangle[2]),
                );
                let cross = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                for corner in triangle {
                    let along = cross[0] * corner[3] + cross[1] * corner[4] + cross[2] * corner[5];
                    assert!(along > 0.0, "{shape:?} {triangle:?}");
                    let length = (corner[3].powi(2) + corner[4].powi(2) + corner[5].powi(2)).sqrt();
                    assert!((length - 1.0).abs() < 1e-5);
                }
            }
        }
    }

    /// The volume a closed mesh wound outwards holds, from its triangles.
    fn volume(shape: Shape) -> f32 {
        corners(meshes().whole(shape))
            .chunks(3)
            .map(|t| {
                let (a, b, c) = (t[0], t[1], t[2]);
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0
            })
            .sum()
    }

    #[test]
    fn each_solid_holds_its_share_of_the_box() {
        use std::f32::consts::PI;
        assert!((volume(Shape::Block) - 1.0).abs() < 1e-5);
        assert!((volume(Shape::Wedge) - 0.5).abs() < 1e-5);
        assert!((volume(Shape::CornerWedge) - 1.0 / 3.0).abs() < 1e-5);
        // Round ones a little less than the true solid, by their flat sides.
        let ball = volume(Shape::Ball) / (PI / 6.0);
        assert!(ball > 0.98 && ball < 1.0, "{ball}");
        let cylinder = volume(Shape::Cylinder) / (PI / 4.0);
        assert!(cylinder > 0.99 && cylinder < 1.0, "{cylinder}");
    }

    #[test]
    fn the_slopes_face_the_way_studio_shows_them() {
        let normals = |shape: Shape| -> Vec<[f32; 3]> {
            corners(meshes().whole(shape))
                .iter()
                .map(|c| [c[3], c[4], c[5]])
                .collect()
        };
        let r = std::f32::consts::FRAC_1_SQRT_2;
        let has = |all: &[[f32; 3]], n: [f32; 3]| {
            all.iter()
                .any(|m| (0..3).all(|axis| (m[axis] - n[axis]).abs() < 1e-5))
        };
        let wedge = normals(Shape::Wedge);
        assert!(has(&wedge, [0.0, r, -r]));
        assert!(!has(&wedge, [0.0, 1.0, 0.0]) && !has(&wedge, [0.0, 0.0, -1.0]));
        let corner = normals(Shape::CornerWedge);
        assert!(has(&corner, [-r, r, 0.0]) && has(&corner, [0.0, r, r]));
        assert!(has(&corner, [1.0, 0.0, 0.0]) && has(&corner, [0.0, 0.0, -1.0]));
        // The cylinder's ends are at its X, and its wall is round about that axis.
        let cylinder = normals(Shape::Cylinder);
        assert!(has(&cylinder, [1.0, 0.0, 0.0]) && has(&cylinder, [-1.0, 0.0, 0.0]));
        assert!(cylinder.iter().all(|n| n[0] == 0.0 || n[0].abs() == 1.0));
    }

    /// Where the shader puts a corner of a bevelled block of the given size.
    fn rounded(corner: [f32; 6], size: [f32; 3], radius: f32) -> [f32; 3] {
        [0, 1, 2].map(|axis| {
            corner[axis] * size[axis] + radius * (corner[3 + axis] - 2.0 * corner[axis])
        })
    }

    #[test]
    fn a_bevelled_block_is_a_block_with_no_radius_and_rounded_with_one() {
        let meshes = meshes();
        let whole = corners(meshes.whole(Shape::Bevelled));
        assert_eq!(whole.len() % 3, 0);
        let (size, radius) = ([2.0, 1.0, 0.5], 0.1);
        for corner in &whole {
            // With no radius every corner is a corner of the box.
            assert!(corner[..3].iter().all(|at| at.abs() == 0.5));
            // With one, every point is the radius from the box drawn in by it, along
            // the way the surface points.
            let at = rounded(*corner, size, radius);
            let mut off = 0.0;
            for axis in 0..3 {
                let inner = size[axis] / 2.0 - radius;
                let beyond = at[axis] - at[axis].clamp(-inner, inner);
                assert!((beyond - radius * corner[3 + axis]).abs() < 1e-5);
                off += beyond * beyond;
            }
            assert!((off.sqrt() - radius).abs() < 1e-5);
        }
        // Each face is its own run, wound outwards, turned mostly its own way.
        for face in Face::ALL {
            let n = face.normal();
            let part = corners(meshes.face(Shape::Bevelled, face));
            assert_eq!(part.len() * 6, whole.len());
            for triangle in part.chunks(3) {
                let at = |i: usize| rounded(triangle[i], size, radius);
                let (a, b, c) = (at(0), at(1), at(2));
                let (u, v) = (
                    [0, 1, 2].map(|i| b[i] - a[i]),
                    [0, 1, 2].map(|i| c[i] - a[i]),
                );
                let cross = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                for corner in triangle {
                    let along = cross[0] * corner[3] + cross[1] * corner[4] + cross[2] * corner[5];
                    assert!(along > 0.0, "{face:?} {triangle:?}");
                    let towards = corner[3] * n[0] + corner[4] * n[1] + corner[5] * n[2];
                    assert!(towards > 0.57, "{face:?} {corner:?}");
                }
            }
        }
    }

    #[test]
    fn a_face_of_the_head_is_the_half_turned_that_way() {
        let meshes = meshes();
        let whole = meshes.whole(Shape::Head).len();
        for face in Face::ALL {
            let part = corners(meshes.face(Shape::Head, face));
            assert!(part.len() > whole / 4 && part.len() < whole * 3 / 4);
            let n = face.normal();
            for corner in part {
                let towards = corner[3] * n[0] + corner[4] * n[1] + corner[5] * n[2];
                assert!(towards > -0.3, "{face:?} {corner:?}");
            }
        }
    }
}
