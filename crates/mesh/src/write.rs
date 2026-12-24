//! Writes a mesh of our own making in the format other meshes come in, so that what
//! loads those loads it.

use crate::Mesh;

/// The most bones the vertices of one subset name.
const MOST_NAMED: usize = 26;

/// Vertices one after another, from where and how many, and the bones they name.
struct Subset {
    from: usize,
    count: usize,
    bones: Vec<u16>,
}

impl Mesh {
    /// The mesh as a mesh file, which [`read`](crate::read) gives back: of version 2.00,
    /// or of 4.00 for one with a skeleton, and after that how its face moves. Its lesser levels of detail are left out.
    pub fn write(&self) -> Vec<u8> {
        if !self.bones.is_empty() && self.weights.len() == self.vertices.len() {
            return self.write_skeletal();
        }
        /// Bytes in the header, in a vertex and in a triangle.
        const SIZES: (u16, u8, u8) = (12, 40, 12);
        let mut out = b"version 2.00\n".to_vec();
        out.extend(SIZES.0.to_le_bytes());
        out.extend([SIZES.1, SIZES.2]);
        out.extend((self.vertices.len() as u32).to_le_bytes());
        out.extend((self.triangles.len() as u32).to_le_bytes());
        self.write_vertices(&mut out);
        self.write_triangles(&mut out);
        out
    }

    fn write_vertices(&self, out: &mut Vec<u8>) {
        for vertex in &self.vertices {
            let numbers = vertex.position.iter().chain(&vertex.normal);
            for number in numbers.chain(&vertex.uv) {
                out.extend(number.to_le_bytes());
            }
            // The tangent: along X, its side the usual one.
            out.extend([255, 127, 127, 255]);
            out.extend(vertex.color);
        }
    }

    fn write_triangles(&self, out: &mut Vec<u8>) {
        for corner in self.triangles.iter().flatten() {
            out.extend(corner.to_le_bytes());
        }
    }

    /// The runs of vertices that name few enough bones, and each vertex's four places in
    /// its run's bones with the share of each.
    fn subsets(&self) -> (Vec<Subset>, Vec<u8>) {
        let mut runs: Vec<Subset> = Vec::new();
        let mut influences = Vec::with_capacity(self.weights.len() * 8);
        for (at, weights) in self.weights.iter().enumerate() {
            let moved_by = || weights.iter().filter(|(_, share)| *share > 0.0);
            let fits = runs.last().is_some_and(|run| {
                let new = moved_by().filter(|(bone, _)| !run.bones.contains(bone));
                run.bones.len() + new.count() <= MOST_NAMED
            });
            if !fits {
                runs.push(Subset {
                    from: at,
                    count: 0,
                    bones: Vec::new(),
                });
            }
            let Some(run) = runs.last_mut() else {
                continue;
            };
            run.count += 1;
            let (mut places, mut shares) = ([0u8; 4], [0u8; 4]);
            for (slot, (bone, share)) in moved_by().enumerate() {
                let known = run.bones.iter().position(|named| named == bone);
                let place = known.unwrap_or_else(|| {
                    run.bones.push(*bone);
                    run.bones.len() - 1
                });
                places[slot] = place as u8;
                shares[slot] = (share.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            influences.extend(places);
            influences.extend(shares);
        }
        (runs, influences)
    }

    fn write_skeletal(&self) -> Vec<u8> {
        const HEADER: u16 = 24;
        /// The parent of a bone that has none, and a bone a subset does not name.
        const NONE: u16 = 0xffff;
        let (runs, influences) = self.subsets();
        let mut names = Vec::new();
        let starts: Vec<u32> = self
            .bones
            .iter()
            .map(|bone| {
                let start = names.len() as u32;
                names.extend(bone.name.bytes().filter(|byte| *byte != 0));
                names.push(0);
                start
            })
            .collect();

        let mut out = b"version 4.00\n".to_vec();
        out.extend(HEADER.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out.extend((self.vertices.len() as u32).to_le_bytes());
        out.extend((self.triangles.len() as u32).to_le_bytes());
        // One level of detail, told by where it begins and ends.
        out.extend(2u16.to_le_bytes());
        out.extend((self.bones.len() as u16).to_le_bytes());
        out.extend((names.len() as u32).to_le_bytes());
        out.extend((runs.len() as u16).to_le_bytes());
        // Levels of good quality, and one byte unused.
        out.extend([1, 0]);
        self.write_vertices(&mut out);
        out.extend(influences);
        self.write_triangles(&mut out);
        out.extend(0u32.to_le_bytes());
        out.extend((self.triangles.len() as u32).to_le_bytes());
        for (bone, start) in self.bones.iter().zip(starts) {
            let parent = bone.parent.map_or(NONE, |parent| parent as u16);
            out.extend(start.to_le_bytes());
            out.extend(parent.to_le_bytes());
            out.extend(parent.to_le_bytes());
            out.extend(0f32.to_le_bytes());
            for number in bone
                .rest
                .rotation
                .iter()
                .flatten()
                .chain(&bone.rest.position)
            {
                out.extend(number.to_le_bytes());
            }
        }
        out.extend(names);
        for run in runs {
            // The triangles it is for, which nothing here reads, then its vertices.
            out.extend(0u32.to_le_bytes());
            out.extend((self.triangles.len() as u32).to_le_bytes());
            out.extend((run.from as u32).to_le_bytes());
            out.extend((run.count as u32).to_le_bytes());
            out.extend((run.bones.len() as u32).to_le_bytes());
            for slot in 0..MOST_NAMED {
                let bone = run.bones.get(slot).copied().unwrap_or(NONE);
                out.extend(bone.to_le_bytes());
            }
        }
        crate::face::write(&self.face, &mut out);
        out
    }
}
