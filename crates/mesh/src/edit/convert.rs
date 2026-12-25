//! Taking a mesh apart to edit it, and putting it back together.

use std::collections::HashMap;

use super::{EditMesh, Face, Kind, Outcome, Point, MOST_EDITED_TRIANGLES, MOST_EDITED_VERTICES};
use crate::{Mesh, Vertex};

fn bits<const N: usize>(numbers: [f32; N]) -> [u32; N] {
    // Zero and its negative are one.
    numbers.map(|n| (n + 0.0).to_bits())
}

impl EditMesh {
    /// Takes a mesh apart, its fullest level of detail. Corners in one place become one
    /// vertex, and those of them that have the same normal, colour or image coordinates
    /// share it.
    pub fn of_mesh(mesh: &Mesh) -> Outcome<EditMesh> {
        if mesh.triangles.len() > MOST_EDITED_TRIANGLES {
            return Err(format!(
                "the mesh has {} triangles, and at most {MOST_EDITED_TRIANGLES} can be edited",
                mesh.triangles.len()
            ));
        }
        let mut made = EditMesh::default();
        let bones = made.take_skeleton(&mesh.bones);
        made.take_poses(&mesh.face, &bones);
        let mut placed = HashMap::new();
        let mut normals = HashMap::new();
        let mut colors = HashMap::new();
        let mut uvs = HashMap::new();
        let mut corners: Vec<[u32; 4]> = Vec::with_capacity(mesh.vertices.len());
        for (at, vertex) in mesh.vertices.iter().enumerate() {
            let moved_by = mesh.weights.get(at).filter(|_| !bones.is_empty());
            let influence =
                moved_by.map(|weights| weights.map(|(bone, share)| (bone, share.to_bits())));
            let v = *placed
                .entry((bits(vertex.position), influence))
                .or_insert_with(|| {
                    let moved_by = moved_by
                        .into_iter()
                        .flatten()
                        .filter(|(_, share)| *share > 0.0);
                    let named = |bone: u16| bones.get(usize::from(bone)).copied();
                    let pairs = moved_by.filter_map(|(bone, share)| Some((named(*bone)?, *share)));
                    let (bones, weights) = pairs.unzip();
                    made.vertices.add(Point {
                        at: vertex.position,
                        faces: Vec::new(),
                        bones,
                        weights,
                    })
                });
            let normal = normals.entry((v, bits(vertex.normal)));
            let color = colors.entry((v, vertex.color));
            let uv = uvs.entry((v, bits(vertex.uv)));
            corners.push([
                v,
                *normal.or_insert_with(|| made.normals.add(Some(vertex.normal))),
                *color
                    .or_insert_with(|| made.colors.add(vertex.color.map(|n| f32::from(n) / 255.0))),
                *uv.or_insert_with(|| made.uvs.add(vertex.uv)),
            ]);
        }
        if made.vertices.len() > MOST_EDITED_VERTICES {
            return Err(format!(
                "the mesh has {} vertices, and at most {MOST_EDITED_VERTICES} can be edited",
                made.vertices.len()
            ));
        }
        for triangle in &mesh.triangles {
            let [a, b, c] = triangle.map(|vertex| corners[vertex as usize]);
            // One of no width shows nothing.
            if a[0] == b[0] || b[0] == c[0] || c[0] == a[0] {
                continue;
            }
            let number = made.faces.add(Face {
                ids: [0, 1, 2, 3].map(|kind| [a[kind], b[kind], c[kind], 0]),
                corners: 3,
            });
            made.triangles += 1;
            for corner in [a, b, c] {
                if let Some(point) = made.vertices.get_mut(corner[0]) {
                    point.faces.push(number);
                }
            }
        }
        Ok(made)
    }

    /// The mesh to draw and to keep.
    pub fn to_mesh(&self) -> Mesh {
        let (bones, place) = self.skeleton();
        let mut mesh = Mesh {
            face: self.face_poses(&place),
            bones,
            ..Mesh::default()
        };
        let mut known: HashMap<[u32; 4], u32> = HashMap::new();
        for face in self.faces.values() {
            for corners in self.parted(face) {
                mesh.triangles.push(corners.map(|corner| {
                    let ids = face.ids.map(|of| of[corner]);
                    *known.entry(ids).or_insert_with(|| {
                        if !mesh.bones.is_empty() {
                            mesh.weights.push(self.influence(ids[0], &place));
                        }
                        mesh.vertices.push(self.drawn(ids));
                        mesh.vertices.len() as u32 - 1
                    })
                }));
            }
        }
        mesh
    }

    fn drawn(&self, ids: [u32; 4]) -> Vertex {
        let normal = ids[Kind::Normal as usize];
        let given = self.normals.get(normal).copied().flatten();
        let color = self.colors.get(ids[Kind::Color as usize]);
        Vertex {
            position: self.at(ids[Kind::Vertex as usize]),
            normal: crate::math::unit(given.unwrap_or_else(|| self.worked_out(normal))),
            uv: self
                .uvs
                .get(ids[Kind::Uv as usize])
                .copied()
                .unwrap_or_default(),
            color: color
                .copied()
                .unwrap_or([1.0; 4])
                .map(|n| (n.clamp(0.0, 1.0) * 255.0).round() as u8),
        }
    }
}
