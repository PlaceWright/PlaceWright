//! The meshes blocks are drawn with: one for each [`Shape`], all in one run of corners.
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

use crate::plan::{block_mesh, FACE_VERTICES, VERTEX_FLOATS};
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
    /// The whole head.
    head: Range<u32>,
    /// The part of the head turned towards each face, in the order of [`Face::ALL`].
    head_faces: [Range<u32>; 6],
    /// The bevelled block's faces, each with its half of the edges round it, in the
    /// order of [`Face::ALL`].
    bevelled_faces: [Range<u32>; 6],
}

impl Meshes {
    /// The corners that draw the whole of a shape.
    pub fn whole(&self, shape: Shape) -> Range<u32> {
        match shape {
            Shape::Block => 0..Face::ALL.len() as u32 * FACE_VERTICES,
            Shape::Head => self.head.clone(),
            Shape::Bevelled => self.bevelled_faces[0].start..self.bevelled_faces[5].end,
        }
    }

    /// The corners that draw what an image on one face of a shape covers. On a block
    /// that is the face. On a head it is every part of the surface turned towards the
    /// face at all, so an image on the front wraps half way round. On a bevelled
    /// block it is the face and the nearer half of each edge round it.
    pub fn face(&self, shape: Shape, face: Face) -> Range<u32> {
        match shape {
            Shape::Block => {
                let start = face.index() as u32 * FACE_VERTICES;
                start..start + FACE_VERTICES
            }
            Shape::Head => self.head_faces[face.index()].clone(),
            Shape::Bevelled => self.bevelled_faces[face.index()].clone(),
        }
    }
}

/// The meshes, made once.
pub(crate) fn meshes() -> &'static Meshes {
    static MESHES: OnceLock<Meshes> = OnceLock::new();
    MESHES.get_or_init(|| {
        let mut vertices = block_mesh();
        let count = |vertices: &Vec<f32>| (vertices.len() / VERTEX_FLOATS) as u32;
        let triangles = head_triangles();
        let start = count(&vertices);
        for triangle in &triangles {
            vertices.extend_from_slice(triangle);
        }
        let head = start..count(&vertices);
        let head_faces = Face::ALL.map(|face| {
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
        let bevelled_faces = Face::ALL.map(|face| {
            let start = count(&vertices);
            for triangle in bevelled_face(face) {
                vertices.extend_from_slice(&triangle);
            }
            start..count(&vertices)
        });
        Meshes {
            vertices,
            head,
            head_faces,
            bevelled_faces,
        }
    })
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
    fn the_head_fills_its_box_and_is_wound_outwards() {
        let head = corners(meshes().whole(Shape::Head));
        assert_eq!(head.len() % 3, 0);
        for axis in 0..3 {
            let most = head.iter().map(|c| c[axis]).fold(f32::MIN, f32::max);
            let least = head.iter().map(|c| c[axis]).fold(f32::MAX, f32::min);
            assert!((most - 0.5).abs() < 1e-6 && (least + 0.5).abs() < 1e-6);
        }
        for triangle in head.chunks(3) {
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
                assert!(along > 0.0, "{triangle:?}");
                let length = (corner[3].powi(2) + corner[4].powi(2) + corner[5].powi(2)).sqrt();
                assert!((length - 1.0).abs() < 1e-5);
            }
        }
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
