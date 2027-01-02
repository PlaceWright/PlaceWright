//! A custom mesh made ready for the device: its corners as the shader reads them, with
//! the way its images run across it worked out.

use std::ops::Range;

use placewright_mesh::{Mesh, Vertex};

use crate::math::{cross, dot, length, minus};
use crate::models::bend::Bend;

/// Bytes in one corner of a mesh: its place, its place in the images, its normal, its
/// tangent and its colour.
pub(crate) const MODEL_VERTEX_BYTES: usize = placewright_mesh::CORNER_BYTES;

/// The first of those: where it is.
pub(crate) const PLACE_BYTES: usize = 12;

/// A custom mesh ready for the device. Making one takes a while for a large mesh, and
/// may be done on any thread.
#[derive(Clone, Debug)]
pub struct ModelMesh {
    pub(crate) vertices: Vec<u8>,
    pub(crate) indices: Vec<u32>,
    /// Which of the indices are each level of detail's, the fullest first.
    pub(crate) levels: Vec<Range<u32>>,
    /// How far each lesser level's surface is from the full one's, in studs of the mesh's
    /// own space, if they were made here; empty for levels that came with the file.
    pub(crate) strays: Vec<f32>,
    /// The lowest and highest corner of the box round it.
    pub(crate) low: [f32; 3],
    pub(crate) high: [f32; 3],
    /// The mesh it was made from, if it has bones to be bent by.
    pub(crate) bends: Option<Box<Mesh>>,
    /// What the device bends it by, if it has.
    pub(crate) bend: Option<Bend>,
}

impl ModelMesh {
    /// As [`new`](Self::new), with lesser levels of detail made for a mesh that came with
    /// none. That takes several times as long.
    pub fn with_levels(mut mesh: Mesh) -> ModelMesh {
        let strays = placewright_mesh::make_lesser(&mut mesh);
        let mut model = ModelMesh::new(mesh);
        model.strays = strays;
        model
    }

    pub fn new(mesh: Mesh) -> ModelMesh {
        let (corners, indices) = corners(&mesh);
        let mut end = 0;
        let counts = [&mesh.triangles].into_iter().chain(&mesh.lesser);
        let levels = counts.map(|triangles| {
            let start = end;
            end += triangles.len() as u32 * 3;
            start..end
        });
        let levels = levels.collect();
        let bend = (!mesh.bones.is_empty()).then(|| {
            let from: Vec<u32> = corners.iter().map(|corner| corner.from).collect();
            Bend::new(&mesh, &from)
        });
        let mut vertices = Vec::with_capacity(corners.len() * MODEL_VERTEX_BYTES);
        for Corner {
            vertex,
            tangent,
            side,
            ..
        } in &corners
        {
            let floats = vertex.position.iter().chain(&vertex.uv);
            vertices.extend(floats.flat_map(|n| n.to_le_bytes()));
            let [x, y, z] = vertex.normal;
            let [tx, ty, tz] = *tangent;
            for n in [x, y, z, 0.0, tx, ty, tz, *side] {
                let whole = (n.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                vertices.extend(whole.to_le_bytes());
            }
            vertices.extend(vertex.color);
        }
        let (low, high) = mesh.bounds();
        ModelMesh {
            vertices,
            indices,
            levels,
            strays: Vec::new(),
            low,
            high,
            bends: (!mesh.bones.is_empty()).then(|| Box::new(mesh)),
            bend,
        }
    }

    /// The box round it, from its lowest corner to its highest.
    pub fn bounds(&self) -> [[f32; 3]; 2] {
        [self.low, self.high]
    }

    /// Its fullest level as triangles, each of three corners: for who asks where a line
    /// meets it.
    pub fn triangles(&self) -> Vec<[[f32; 3]; 3]> {
        let corner = |at: u32| {
            let start = at as usize * MODEL_VERTEX_BYTES;
            let bytes = self.vertices.get(start..start + 12).unwrap_or(&[0; 12]);
            let number = |n: usize| {
                let four = [0, 1, 2, 3].map(|byte| bytes[n * 4 + byte]);
                f32::from_le_bytes(four)
            };
            [number(0), number(1), number(2)]
        };
        let full = self.levels.first().cloned().unwrap_or_default();
        let full = full.start as usize..full.end as usize;
        let all = self.indices.get(full).unwrap_or_default();
        let all = all.chunks_exact(3);
        all.map(|at| [corner(at[0]), corner(at[1]), corner(at[2])])
            .collect()
    }
}

/// A corner as the device is given it.
struct Corner {
    vertex: Vertex,
    /// The way its images' right runs.
    tangent: [f32; 3],
    /// The side of that their up is on: 1 where it is the normal crossed with the
    /// tangent, -1 where the images lie mirrored.
    side: f32,
    /// Which of the mesh's vertices it is.
    from: u32,
}

/// Each corner, one that triangles of both sides share made two, and with them the
/// corners of the triangles, level of detail after level. A lesser level says nothing of
/// a vertex a fuller one has.
fn corners(mesh: &Mesh) -> (Vec<Corner>, Vec<u32>) {
    let count = mesh.vertices.len();
    // What the triangles round each vertex say, of each side.
    let mut sums = vec![[None::<[f32; 3]>; 2]; count];
    let mut sides = Vec::with_capacity(mesh.triangles.len());
    let full = mesh.triangles.len();
    let triangles = || mesh.triangles.iter().chain(mesh.lesser.iter().flatten());
    for (number, triangle) in triangles().enumerate() {
        let [a, b, c] = triangle.map(|v| &mesh.vertices[v as usize]);
        let edge = |to: &Vertex| minus(to.position, a.position);
        let turn = |to: &Vertex| [to.uv[0] - a.uv[0], to.uv[1] - a.uv[1]];
        let ((e1, e2), (t1, t2)) = ((edge(b), edge(c)), (turn(b), turn(c)));
        let area = t1[0] * t2[1] - t2[0] * t1[1];
        // Which way the triangle turns is left out, so a larger one counts for more.
        let way = area.signum();
        let right = [0, 1, 2].map(|i| (e1[i] * t2[1] - e2[i] * t1[1]) * way);
        let up = [0, 1, 2].map(|i| (e1[i] * t2[0] - e2[i] * t1[0]) * way);
        let known = area != 0.0 && right.iter().chain(&up).all(|n| n.is_finite());
        sides.push(triangle.map(|v| {
            let normal = mesh.vertices[v as usize].normal;
            let mirrored = known && dot(cross(normal, right), up) < 0.0;
            let sums = &mut sums[v as usize];
            if number >= full && sums[usize::from(!mirrored)].is_some() {
                return !mirrored;
            }
            let sum = sums[usize::from(mirrored)].get_or_insert([0.0; 3]);
            if known {
                for i in 0..3 {
                    sum[i] += right[i];
                }
            }
            mirrored
        }));
    }
    let mut out = Vec::with_capacity(count);
    let mut places = vec![[0u32; 2]; count];
    let vertices = (0..).zip(&mesh.vertices);
    for (((from, vertex), sums), places) in vertices.zip(&sums).zip(&mut places) {
        for (which, side) in [(0, 1.0), (1, -1.0)] {
            if let Some(sum) = sums[which] {
                places[which] = out.len() as u32;
                out.push(Corner {
                    vertex: *vertex,
                    tangent: square_to(vertex.normal, sum),
                    side,
                    from,
                });
            }
        }
    }
    let indices = triangles()
        .zip(&sides)
        .flat_map(|(triangle, sides)| {
            [0, 1, 2].map(|i| places[triangle[i] as usize][usize::from(sides[i])])
        })
        .collect();
    (out, indices)
}

/// The part of `along` square to `normal`, of unit length, or some way square to it.
fn square_to(normal: [f32; 3], along: [f32; 3]) -> [f32; 3] {
    let level = |v: [f32; 3]| {
        let lean = dot(v, normal);
        let flat = [0, 1, 2].map(|i| v[i] - normal[i] * lean);
        let long = length(flat);
        (long > 1e-3 * length(v) && long.is_normal()).then(|| flat.map(|n| n / long))
    };
    level(along)
        .or_else(|| level([1.0, 0.0, 0.0]))
        .or_else(|| level([0.0, 0.0, 1.0]))
        .unwrap_or([1.0, 0.0, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square facing +Z, two studs a side, with its image across it, mirrored or not.
    fn square(mirrored: bool) -> Mesh {
        let vertex = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [
                if mirrored { 1.0 - x } else { 1.0 + x } / 2.0,
                (1.0 - y) / 2.0,
            ],
            color: [255; 4],
        };
        Mesh {
            vertices: vec![
                vertex(-1.0, -1.0),
                vertex(1.0, -1.0),
                vertex(1.0, 1.0),
                vertex(-1.0, 1.0),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Default::default()
        }
    }

    #[test]
    fn a_tangent_runs_as_the_image_does_and_tells_a_mirrored_one() {
        for (mirrored, right) in [(false, 1.0), (true, -1.0)] {
            let (corners, indices) = corners(&square(mirrored));
            assert_eq!(corners.len(), 4);
            assert_eq!(indices, [0, 1, 2, 0, 2, 3]);
            for Corner {
                vertex,
                tangent,
                side,
                ..
            } in corners
            {
                assert_eq!(tangent, [right, 0.0, 0.0]);
                // The image's up is the world's.
                let up = cross(vertex.normal, tangent).map(|n| n * side);
                assert_eq!(up, [0.0, 1.0, 0.0]);
            }
        }
    }

    #[test]
    fn a_corner_shared_by_an_image_and_its_mirror_is_made_two() {
        let mut mesh = square(false);
        // A second square to the right, folded back over the same half of the image.
        for y in [-1.0, 1.0] {
            mesh.vertices.push(Vertex {
                position: [3.0, y, 0.0],
                uv: [0.0, (1.0 - y) / 2.0],
                ..mesh.vertices[0]
            });
        }
        mesh.triangles.extend([[1, 4, 5], [1, 5, 2]]);
        let made = ModelMesh::new(mesh);
        assert_eq!(made.vertices.len(), (6 + 2) * MODEL_VERTEX_BYTES);
        assert_eq!(made.indices.len(), 12);
        assert_eq!((made.low, made.high), ([-1.0, -1.0, 0.0], [3.0, 1.0, 0.0]));
        assert!(made.bends.is_none());
    }

    #[test]
    fn a_mesh_with_no_place_in_its_images_still_has_tangents() {
        let mut mesh = square(false);
        for vertex in &mut mesh.vertices {
            vertex.uv = [0.0; 2];
        }
        for Corner {
            vertex, tangent, ..
        } in corners(&mesh).0
        {
            assert!(dot(tangent, vertex.normal).abs() < 1e-6);
            assert!((dot(tangent, tangent) - 1.0).abs() < 1e-6);
        }
    }
}
