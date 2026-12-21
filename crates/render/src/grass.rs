//! Blades of grass on terrain, and the work on them that needs no device.
//!
//! Blades grow on the upward faces of the grass material, chunk by chunk, from the
//! same triangles the ground is drawn with. Each chunk's blades are worked out once,
//! when its mesh changes or it comes near the camera, and kept on the device; the
//! vertex shader builds each blade, bends it in the wind and shrinks it into the
//! ground with distance. Nothing is done for each blade on the processor in a frame.

use std::collections::HashMap;
use std::rc::Rc;

use crate::terrain::{TerrainChunk, TerrainMesh, TerrainTriangles, TERRAIN_CHUNK_STUDS};

/// The grass on a terrain, as the `Terrain` and `Workspace` state it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grass {
    /// `Terrain.GrassLength`, held to 0.1 to 1.
    pub length: f32,
    /// `Workspace.GlobalWind`: which way the wind blows, and how hard, in studs a
    /// second.
    pub wind: [f32; 3],
}

impl Default for Grass {
    /// The grass of a new place: `GrassLength` 0.7, no wind.
    fn default() -> Self {
        Grass {
            length: 0.7,
            wind: [0.0; 3],
        }
    }
}

/// The material blades grow on, by its number: grass, slot 2.
pub(crate) const GRASS_MATERIAL: u8 = 0;

/// Blades to a square stud of level ground, at their thickest, near the camera.
pub(crate) const BLADES_PER_STUD: f32 = 5.0;

/// How far from the camera, in studs, the nearest blades still show. Farther blades
/// are fewer: each has a reach of its own, from all of this down to a quarter, and
/// shrinks into the ground over the last part of it.
pub(crate) const GRASS_REACH: f32 = 110.0;

/// The share of [`GRASS_REACH`] that the blade drawn last loses.
pub(crate) const REACH_FALLS: f32 = 0.75;

/// How tall a blade is at `GrassLength` 1, in studs, before its own variation, which
/// makes it 0.45 to 1.2 times this.
pub(crate) const BLADE_STUDS: f32 = 1.5;

/// How many chunks' blades are worked out in one frame at most.
pub(crate) const BUILDS_PER_FRAME: usize = 4;

/// Bytes in one blade on the device: where its root is, as three floats, and four
/// numbers from 0 to 1 as bytes: its rank, which way it faces, how tall it is and
/// how light.
pub(crate) const BLADE_BYTES: usize = 16;

/// A number from 0 to 1 from a whole number, the same each time.
fn hash(mut h: u32) -> f32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// A whole number for a place, the same for the same place in any chunk's mesh.
fn place_seed(p: [f32; 3]) -> u32 {
    let q = p.map(|v| (v * 8.0).round() as i32 as u32);
    q[0].wrapping_mul(73_856_093) ^ q[1].wrapping_mul(19_349_663) ^ q[2].wrapping_mul(83_492_791)
}

/// The blades on a chunk's ground, as the device takes them, ranked: the first
/// blades are drawn farthest off, so drawing the first part of them thins the grass
/// evenly. Blades grow on each triangle of grass that faces up more than sideways,
/// as many as its area holds, wherever the corner nearest them is grass too.
pub(crate) fn blades(triangles: &TerrainTriangles) -> Vec<u8> {
    let mut found: Vec<(u8, [u8; BLADE_BYTES])> = Vec::new();
    for (t, corners) in triangles.indices.chunks_exact(3).enumerate() {
        if triangles.triangle_materials.get(t).copied() != Some(GRASS_MATERIAL) {
            continue;
        }
        let p = [corners[0], corners[1], corners[2]].map(|c: u32| {
            triangles
                .positions
                .get(c as usize)
                .copied()
                .unwrap_or_default()
        });
        let e1: [f32; 3] = std::array::from_fn(|a| p[1][a] - p[0][a]);
        let e2: [f32; 3] = std::array::from_fn(|a| p[2][a] - p[0][a]);
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let twice = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if twice <= 1e-6 || n[1] / twice < 0.5 {
            continue;
        }
        let material = |k: usize| {
            let m = triangles
                .materials
                .get(corners[k] as usize)
                .copied()
                .unwrap_or(GRASS_MATERIAL);
            if usize::from(m) < crate::TERRAIN_MATERIALS {
                m
            } else {
                GRASS_MATERIAL
            }
        };
        let seed =
            place_seed(p[0]) ^ place_seed(p[1]).rotate_left(11) ^ place_seed(p[2]).rotate_left(22);
        let wanted = 0.5 * twice * BLADES_PER_STUD;
        let count = (wanted + hash(seed)).floor() as u32;
        for i in 0..count {
            let s = seed.wrapping_add(i.wrapping_mul(0x9e37_79b9));
            let (mut u, mut v) = (hash(s ^ 0x1234_5678), hash(s ^ 0x0bad_cafe));
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let w = 1.0 - u - v;
            let nearest = if w >= u && w >= v {
                0
            } else if u >= v {
                1
            } else {
                2
            };
            if material(nearest) != GRASS_MATERIAL {
                continue;
            }
            let at: [f32; 3] = std::array::from_fn(|a| p[0][a] + u * e1[a] + v * e2[a]);
            let byte = |salt: u32| (hash(s ^ salt) * 255.0).round() as u8;
            let rank = byte(0x5151_5151);
            let mut bytes = [0u8; BLADE_BYTES];
            for (a, value) in at.iter().enumerate() {
                bytes[4 * a..4 * a + 4].copy_from_slice(&value.to_le_bytes());
            }
            bytes[12..].copy_from_slice(&[
                rank,
                byte(0x7777_0001),
                byte(0x3333_0002),
                byte(0x1111_0003),
            ]);
            found.push((rank, bytes));
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().flat_map(|(_, bytes)| bytes).collect()
}

/// The share of a chunk's blades drawn when its box is `distance` studs from the
/// camera: those whose reach is further.
pub(crate) fn share_drawn(distance: f32) -> f32 {
    ((1.0 - distance / GRASS_REACH) / REACH_FALLS).clamp(0.0, 1.0)
}

/// How far a box is from a point, in studs: 0 inside it.
pub(crate) fn box_distance(low: [f32; 3], high: [f32; 3], eye: [f32; 3]) -> f32 {
    (0..3)
        .map(|a| (low[a] - eye[a]).max(eye[a] - high[a]).max(0.0).powi(2))
        .sum::<f32>()
        .sqrt()
}

/// What the terrain shader is told of the grass: the wind, then how long the grass is,
/// or 0 where it is not drawn.
pub(crate) fn grass_floats(grass: Option<Grass>) -> [f32; 4] {
    match grass {
        Some(Grass { length, wind }) => [wind[0], wind[1], wind[2], length.clamp(0.1, 1.0)],
        None => [0.0; 4],
    }
}

/// The box of a chunk, in studs.
fn chunk_box(at: [i32; 3]) -> ([f32; 3], [f32; 3]) {
    let low = at.map(|c| c as f32 * TERRAIN_CHUNK_STUDS);
    (low, low.map(|v| v + TERRAIN_CHUNK_STUDS))
}

/// What is kept of one chunk's grass: the chunk it was made from, and what was made,
/// if it has any grass.
struct Patch<T> {
    from: Rc<TerrainChunk>,
    made: Option<T>,
}

/// The grass kept for the chunks near the camera, each made from its chunk's ground
/// and made again only when the chunk changes. `T` is what is made of a chunk's
/// blades: a buffer on the device, or anything for a test.
pub(crate) struct Lawn<T> {
    patches: HashMap<[i32; 3], Patch<T>>,
}

impl<T> Default for Lawn<T> {
    fn default() -> Self {
        Lawn {
            patches: HashMap::new(),
        }
    }
}

impl<T> Lawn<T> {
    /// Brings the grass up to `mesh` seen from `eye`. A chunk of full detail within
    /// reach whose grass is not made, or was made from another chunk, is made with
    /// `make`, at most [`BUILDS_PER_FRAME`] of them nearest first; one taken out of the
    /// mesh, changed to less detail or well out of reach is let go.
    pub fn follow(
        &mut self,
        mesh: &TerrainMesh,
        eye: [f32; 3],
        mut make: impl FnMut([i32; 3], &TerrainChunk) -> Option<T>,
    ) {
        self.patches.retain(|at, _| {
            let (low, high) = chunk_box(*at);
            mesh.chunk(*at).is_some_and(|now| now.level == 0)
                && box_distance(low, high, eye) < GRASS_REACH + 64.0
        });
        let mut wanted: Vec<(f32, [i32; 3], &Rc<TerrainChunk>)> = Vec::new();
        for (at, chunk) in mesh.chunks() {
            if chunk.level != 0 {
                continue;
            }
            let (low, high) = chunk_box(at);
            let distance = box_distance(low, high, eye);
            if distance >= GRASS_REACH + 16.0 {
                continue;
            }
            if !matches!(self.patches.get(&at), Some(patch) if Rc::ptr_eq(&patch.from, chunk)) {
                wanted.push((distance, at, chunk));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, at, chunk) in wanted.into_iter().take(BUILDS_PER_FRAME) {
            let made = make(at, chunk);
            self.patches.insert(
                at,
                Patch {
                    from: Rc::clone(chunk),
                    made,
                },
            );
        }
    }

    /// Lets every chunk's grass go.
    pub fn clear(&mut self) {
        self.patches.clear();
    }

    /// What is made of each chunk with grass, by its place.
    pub fn made(&self) -> impl Iterator<Item = ([i32; 3], &T)> + '_ {
        self.patches
            .iter()
            .filter_map(|(at, patch)| patch.made.as_ref().map(|made| (*at, made)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat square of ground `side` studs across at height `y`, of a material,
    /// facing up or down.
    fn square(side: f32, y: f32, material: u8, up: bool) -> TerrainTriangles {
        let indices = if up {
            vec![0, 2, 1, 0, 3, 2]
        } else {
            vec![0, 1, 2, 0, 2, 3]
        };
        TerrainTriangles {
            positions: vec![
                [0.0, y, 0.0],
                [side, y, 0.0],
                [side, y, side],
                [0.0, y, side],
            ],
            normals: vec![[0.0, if up { 1.0 } else { -1.0 }, 0.0]; 4],
            materials: vec![material; 4],
            indices,
            triangle_materials: vec![material; 2],
        }
    }

    fn count(bytes: &[u8]) -> usize {
        bytes.len() / BLADE_BYTES
    }

    #[test]
    fn blades_grow_only_on_the_tops_of_grass() {
        let grass = blades(&square(10.0, 5.0, GRASS_MATERIAL, true));
        let expected = 100.0 * BLADES_PER_STUD;
        let n = count(&grass) as f32;
        assert!((n - expected).abs() < expected * 0.05, "{n}");
        // Each root is on the square.
        for blade in grass.chunks_exact(BLADE_BYTES) {
            let f = |i: usize| f32::from_le_bytes(blade[4 * i..4 * i + 4].try_into().unwrap());
            assert!((0.0..=10.0).contains(&f(0)) && (0.0..=10.0).contains(&f(2)));
            assert_eq!(f(1), 5.0);
        }
        // Ranked, so the first are the blades drawn farthest.
        let ranks: Vec<u8> = grass.chunks_exact(BLADE_BYTES).map(|b| b[12]).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]));
        // Not on the underside of grass, nor on leafy grass (17), nor a slot of a
        // place's own based on grass (21).
        assert!(blades(&square(10.0, 5.0, GRASS_MATERIAL, false)).is_empty());
        assert!(blades(&square(10.0, 5.0, 17, true)).is_empty());
        assert!(blades(&square(10.0, 5.0, 21, true)).is_empty());
        // The same ground gives the same blades.
        assert_eq!(grass, blades(&square(10.0, 5.0, GRASS_MATERIAL, true)));
    }

    #[test]
    fn farther_chunks_draw_fewer_blades() {
        assert_eq!(share_drawn(0.0), 1.0);
        assert_eq!(share_drawn(GRASS_REACH * 0.25), 1.0);
        assert!(share_drawn(GRASS_REACH * 0.6) < 0.6);
        assert_eq!(share_drawn(GRASS_REACH), 0.0);
    }

    #[test]
    fn the_wind_and_the_grass_s_length_reach_the_shader() {
        let windy = Grass {
            length: 0.4,
            wind: [12.0, 0.0, -5.0],
        };
        assert_eq!(grass_floats(Some(windy)), [12.0, 0.0, -5.0, 0.4]);
        // `GrassLength` scales the blades, held to its range.
        let long = Grass {
            length: 3.0,
            ..windy
        };
        assert_eq!(grass_floats(Some(long))[3], 1.0);
        // With `Decoration` off, the shader is told there is none.
        assert_eq!(grass_floats(None), [0.0; 4]);
    }

    fn chunk(material: u8) -> TerrainChunk {
        TerrainChunk {
            solid: square(10.0, 5.0, material, true),
            ..Default::default()
        }
    }

    #[test]
    fn a_chunk_s_blades_are_made_again_only_when_its_mesh_changes() {
        let mut mesh = TerrainMesh::new();
        mesh.set([0, 0, 0], chunk(GRASS_MATERIAL));
        mesh.set([1, 0, 0], chunk(GRASS_MATERIAL));
        // Far off: no grass is made.
        mesh.set([9, 0, 0], chunk(GRASS_MATERIAL));
        // Of less detail: none either.
        let mut coarse = chunk(GRASS_MATERIAL);
        coarse.level = 1;
        mesh.set([0, 0, 1], coarse);
        let mut lawn: Lawn<usize> = Lawn::default();
        let made = std::cell::RefCell::new(Vec::new());
        let eye = [64.0, 10.0, 64.0];
        let mut make = |at: [i32; 3], chunk: &TerrainChunk| {
            made.borrow_mut().push(at);
            Some(count(&blades(&chunk.solid)))
        };
        lawn.follow(&mesh, eye, &mut make);
        lawn.follow(&mesh, eye, &mut make);
        assert_eq!(*made.borrow(), [[0, 0, 0], [1, 0, 0]]);
        // One chunk changes: it alone is made again.
        mesh.set([1, 0, 0], chunk(GRASS_MATERIAL));
        lawn.follow(&mesh, eye, &mut make);
        assert_eq!(*made.borrow(), [[0, 0, 0], [1, 0, 0], [1, 0, 0]]);
        assert_eq!(lawn.made().count(), 2);
        // A chunk with no grass is made once, and has nothing to draw.
        mesh.set([0, 0, 0], chunk(17));
        lawn.follow(&mesh, eye, &mut make);
        lawn.follow(&mesh, eye, &mut make);
        assert_eq!(made.borrow().len(), 4);
        // The camera moves away: the grass is let go.
        lawn.follow(&mesh, [5000.0, 0.0, 0.0], &mut make);
        assert_eq!(lawn.made().count(), 0);
    }
}
