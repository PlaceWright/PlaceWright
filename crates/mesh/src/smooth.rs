//! Shades the faces that meet at less than an angle as one surface.

use std::collections::HashMap;

use crate::read::unit;
use crate::{Mesh, Vertex};

type Vector = [f32; 3];

fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// A face at a corner: the way it faces, how wide its own corner is there, and its colour.
type Meets = (Vector, f32, [u8; 4]);

/// One place in a grid finer than anything seen, for corners that are at one point.
fn cell(at: Vector) -> [i64; 3] {
    at.map(|n| (f64::from(n) * 10_000.0).round() as i64)
}

impl Mesh {
    /// The mesh with every face flat but for where it meets others at `degrees` or
    /// less in one colour, and there the surface is shaded as if it curved. At 0 all of it is flat.
    /// Its skeleton is left out.
    pub fn smoothed(&self, degrees: f32) -> Mesh {
        let least = degrees.clamp(0.0, 180.0).to_radians().cos() - 1e-4;
        let flat = |triangle: &[u32; 3]| {
            let [a, b, c] = triangle.map(|n| self.vertices[n as usize].position);
            let (u, v) = (sub(b, a), sub(c, a));
            unit([
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ])
        };
        let normals: Vec<Vector> = self.triangles.iter().map(flat).collect();
        // Each point's faces, and how wide a corner each has there: a face cut in two
        // counts as it did whole.
        let mut around: HashMap<[i64; 3], Vec<Meets>> = HashMap::new();
        let color = |triangle: &[u32; 3]| self.vertices[triangle[0] as usize].color;
        for (triangle, normal) in self.triangles.iter().zip(&normals) {
            let at = triangle.map(|n| self.vertices[n as usize].position);
            for n in 0..3 {
                let to = [1, 2].map(|next| unit(sub(at[(n + next) % 3], at[n])));
                let wide = dot(to[0], to[1]).clamp(-1.0, 1.0).acos();
                let faces = around.entry(cell(at[n])).or_default();
                faces.push((*normal, wide, color(triangle)));
            }
        }
        let mut mesh = Mesh::default();
        let mut known: HashMap<(u32, [i64; 3]), u32> = HashMap::new();
        for (triangle, own) in self.triangles.iter().zip(&normals) {
            let shown = color(triangle);
            mesh.triangles.push(triangle.map(|n| {
                let vertex = self.vertices[n as usize];
                let mut sum = [0.0; 3];
                for (normal, wide, color) in &around[&cell(vertex.position)] {
                    if *color == shown && dot(*normal, *own) >= least {
                        sum = [0, 1, 2].map(|axis| sum[axis] + normal[axis] * wide);
                    }
                }
                let normal = if dot(sum, sum) > 0.0 { unit(sum) } else { *own };
                *known.entry((n, cell(normal))).or_insert_with(|| {
                    mesh.vertices.push(Vertex { normal, ..vertex });
                    mesh.vertices.len() as u32 - 1
                })
            }));
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use crate::{Mesh, Solid};

    fn leaning(mesh: &Mesh) -> usize {
        let round = |v: &&crate::Vertex| {
            let [_, y, z] = v.position.map(|n| n * 2.0);
            v.normal[0].abs() < 0.01 && (y * v.normal[1] + z * v.normal[2]) > 0.9999
        };
        mesh.vertices.iter().filter(round).count()
    }

    #[test]
    fn faces_that_meet_at_less_than_the_angle_are_shaded_as_one() {
        let rod = Solid::cylinder().into_mesh();
        assert_eq!(leaning(&rod.smoothed(0.0)), 0);
        let smooth = rod.smoothed(30.0);
        // Its wall is one with itself, two corners for each side, and its ends are not.
        assert_eq!(leaning(&smooth), smooth.vertices.len() - 32 * 2);
        assert_eq!(smooth.triangles, rod.smoothed(30.0).triangles);
        let block = Solid::block().into_mesh();
        assert!(block.smoothed(60.0).vertices.iter().all(|v| {
            let lengths = v.normal.map(f32::abs);
            lengths.iter().filter(|n| **n > 0.999).count() == 1
        }));
    }

    #[test]
    fn a_mesh_written_reads_as_it_was() {
        let color = [1, 2, 3];
        let mesh = Solid::block().colored(color).into_mesh();
        assert_eq!(crate::read(&mesh.write()).unwrap(), mesh);
    }
}
