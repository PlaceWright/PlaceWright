//! Writes a mesh of our own making in the format other meshes come in, so that what
//! loads those loads it.

use crate::Mesh;

impl Mesh {
    /// The mesh as a mesh file of version 2.00, which [`read`](crate::read) gives back.
    /// Its skeleton, if it has one, is left out.
    pub fn write(&self) -> Vec<u8> {
        /// Bytes in the header, in a vertex and in a triangle.
        const SIZES: (u16, u8, u8) = (12, 40, 12);
        let mut out = b"version 2.00\n".to_vec();
        out.extend(SIZES.0.to_le_bytes());
        out.extend([SIZES.1, SIZES.2]);
        out.extend((self.vertices.len() as u32).to_le_bytes());
        out.extend((self.triangles.len() as u32).to_le_bytes());
        for vertex in &self.vertices {
            let numbers = vertex.position.iter().chain(&vertex.normal);
            for number in numbers.chain(&vertex.uv) {
                out.extend(number.to_le_bytes());
            }
            // The tangent: along X, its side the usual one.
            out.extend([255, 127, 127, 255]);
            out.extend(vertex.color);
        }
        for corner in self.triangles.iter().flatten() {
            out.extend(corner.to_le_bytes());
        }
        out
    }
}
