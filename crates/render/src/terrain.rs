//! Voxel terrain as a frame holds it, and the work on it that needs no device.
//!
//! The terrain's surface reaches the renderer already meshed, in chunks: triangles in
//! studs, with each corner's normal and material. The renderer uploads each chunk's
//! triangles once, uploads again only the chunks the [`TerrainMesh`] says changed, and
//! draws the chunks the camera can see.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::math::Mat4;
use crate::Color;

/// How many solid materials terrain has. A material is numbered by its place in
/// `Terrain.MaterialColors`: 0 is grass, 20 pavement.
pub const TERRAIN_MATERIALS: usize = 21;

/// What `Terrain.MaterialColors` holds in a new place, in sRGB, from grass to pavement.
/// A material whose colour is this shows its image as it is; another colour tints it.
pub const DEFAULT_TERRAIN_COLORS: [Color; TERRAIN_MATERIALS] = {
    const fn c(r: u8, g: u8, b: u8) -> Color {
        Color::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
    }
    [
        c(111, 126, 62),  // Grass
        c(88, 89, 86),    // Slate
        c(152, 152, 152), // Concrete
        c(138, 97, 73),   // Brick
        c(207, 203, 167), // Sand
        c(172, 148, 108), // WoodPlanks
        c(99, 100, 102),  // Rock
        c(221, 228, 229), // Glacier
        c(235, 253, 255), // Snow
        c(148, 124, 95),  // Sandstone
        c(121, 112, 98),  // Mud
        c(75, 74, 74),    // Basalt
        c(140, 130, 104), // Ground
        c(255, 24, 67),   // CrackedLava
        c(80, 84, 84),    // Asphalt
        c(134, 134, 118), // Cobblestone
        c(204, 210, 223), // Ice
        c(106, 134, 64),  // LeafyGrass
        c(255, 255, 254), // Salt
        c(255, 243, 192), // Limestone
        c(143, 144, 135), // Pavement
    ]
};

/// Triangles of one chunk of terrain, in studs.
#[derive(Clone, Default, PartialEq)]
pub struct TerrainTriangles {
    /// Each corner's place.
    pub positions: Vec<[f32; 3]>,
    /// Each corner's normal, of length 1, pointing out.
    pub normals: Vec<[f32; 3]>,
    /// Each corner's material, by its number; one of [`TERRAIN_MATERIALS`] or more
    /// means the corner takes the material of the triangle it is drawn in.
    pub materials: Vec<u8>,
    /// Three corners for each triangle, anticlockwise seen from outside.
    pub indices: Vec<u32>,
    /// Each triangle's own material.
    pub triangle_materials: Vec<u8>,
}

impl TerrainTriangles {
    /// How many triangles there are.
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// The smallest box that holds every corner a triangle uses, or `None` for no
    /// triangles.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut corners = self
            .indices
            .iter()
            .filter_map(|&i| self.positions.get(i as usize));
        let first = *corners.next()?;
        Some(corners.fold((first, first), |(low, high), p| {
            (
                std::array::from_fn(|a| low[a].min(p[a])),
                std::array::from_fn(|a| high[a].max(p[a])),
            )
        }))
    }
}

/// One chunk of terrain: its ground and its water.
#[derive(Clone, Default, PartialEq)]
pub struct TerrainChunk {
    pub solid: TerrainTriangles,
    /// Water; its materials are not used.
    pub water: TerrainTriangles,
}

impl TerrainChunk {
    /// Whether there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.solid.indices.is_empty() && self.water.indices.is_empty()
    }

    /// Which materials some triangle of the ground is drawn with, by number.
    pub fn used_materials(&self) -> [bool; TERRAIN_MATERIALS] {
        let mut used = [false; TERRAIN_MATERIALS];
        let solid = &self.solid;
        for &m in solid.materials.iter().chain(&solid.triangle_materials) {
            if let Some(slot) = used.get_mut(usize::from(m)) {
                *slot = true;
            }
        }
        used
    }
}

/// The next [`TerrainMesh`]'s own number.
static NEXT_MESH: AtomicU64 = AtomicU64::new(1);

/// Changes a mesh remembers beyond twice its chunks.
const LOG_SLACK: usize = 256;

/// The whole surface of a terrain, chunk by chunk, each named by its place among
/// chunks and replaced by itself.
///
/// A mesh has a revision that grows with each chunk put in or taken out, and remembers
/// which chunks changed at which revision, so whoever keeps something made from the
/// chunks, as the renderer does, need only look at those that changed since it last
/// looked. How many changes it remembers is bounded; a reader that has fallen further
/// behind compares every chunk instead.
#[derive(Clone)]
pub struct TerrainMesh {
    /// This mesh's own number: a mesh with another is another terrain.
    id: u64,
    chunks: BTreeMap<[i32; 3], Rc<TerrainChunk>>,
    revision: u64,
    /// Each change, oldest first: its revision and its chunk.
    log: VecDeque<(u64, [i32; 3])>,
    /// The log holds every change after this revision.
    log_from: u64,
    /// For each material, how many chunks' ground uses it.
    material_chunks: [u32; TERRAIN_MATERIALS],
    /// Triangles of ground and of water in all.
    triangles: (usize, usize),
}

impl Default for TerrainMesh {
    fn default() -> Self {
        TerrainMesh {
            id: NEXT_MESH.fetch_add(1, Ordering::Relaxed),
            chunks: BTreeMap::new(),
            revision: 0,
            log: VecDeque::new(),
            log_from: 0,
            material_chunks: [0; TERRAIN_MATERIALS],
            triangles: (0, 0),
        }
    }
}

impl PartialEq for TerrainMesh {
    fn eq(&self, other: &Self) -> bool {
        self.chunks == other.chunks
    }
}

impl TerrainMesh {
    /// An empty mesh, with a number of its own.
    pub fn new() -> TerrainMesh {
        TerrainMesh::default()
    }

    /// This mesh's own number. A copy keeps it: a copy is the same terrain at the
    /// revision it was copied at.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// How many times a chunk has been put in or taken out.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Puts a chunk in at its place among chunks, in place of the one there. A chunk
    /// with nothing to draw takes the one there out.
    pub fn set(&mut self, at: [i32; 3], chunk: TerrainChunk) {
        if chunk.is_empty() {
            self.remove(at);
            return;
        }
        self.count(&chunk, true);
        if let Some(old) = self.chunks.insert(at, Rc::new(chunk)) {
            self.count(&old, false);
        }
        self.changed(at);
    }

    /// Takes out the chunk at a place, if there is one.
    pub fn remove(&mut self, at: [i32; 3]) {
        if let Some(old) = self.chunks.remove(&at) {
            self.count(&old, false);
            self.changed(at);
        }
    }

    /// The chunk at a place.
    pub fn chunk(&self, at: [i32; 3]) -> Option<&Rc<TerrainChunk>> {
        self.chunks.get(&at)
    }

    /// Every chunk with its place, in order of place.
    pub fn chunks(&self) -> impl Iterator<Item = ([i32; 3], &Rc<TerrainChunk>)> + '_ {
        self.chunks.iter().map(|(at, chunk)| (*at, chunk))
    }

    /// How many chunks there are.
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// Whether there are no chunks.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// The places of the chunks put in or taken out after a revision, oldest first,
    /// once for each change. `None` if the mesh no longer remembers that far back:
    /// then every chunk must be looked at.
    pub fn changed_since(&self, revision: u64) -> Option<impl Iterator<Item = [i32; 3]> + '_> {
        if revision < self.log_from {
            return None;
        }
        let first = self.log.partition_point(|(r, _)| *r <= revision);
        Some(self.log.range(first..).map(|(_, at)| *at))
    }

    /// Which materials some triangle of the ground is drawn with, by number.
    pub fn used_materials(&self) -> [bool; TERRAIN_MATERIALS] {
        self.material_chunks.map(|n| n > 0)
    }

    /// How many triangles the ground and the water have.
    pub fn triangles(&self) -> (usize, usize) {
        self.triangles
    }

    fn count(&mut self, chunk: &TerrainChunk, add: bool) {
        let (solid, water) = (chunk.solid.triangles(), chunk.water.triangles());
        if add {
            self.triangles.0 += solid;
            self.triangles.1 += water;
        } else {
            self.triangles.0 -= solid;
            self.triangles.1 -= water;
        }
        for (n, used) in self.material_chunks.iter_mut().zip(chunk.used_materials()) {
            if used {
                *n = if add { *n + 1 } else { *n - 1 };
            }
        }
    }

    fn changed(&mut self, at: [i32; 3]) {
        self.revision += 1;
        self.log.push_back((self.revision, at));
        // Room for every chunk to change twice, so a reader a frame or two behind
        // never has to look at them all; trimmed in halves, so seldom.
        let keep = 2 * self.chunks.len() + LOG_SLACK;
        if self.log.len() > 2 * keep {
            let drop = self.log.len() - keep;
            self.log_from = self.log[drop - 1].0;
            self.log.drain(..drop);
        }
    }
}

impl std::fmt::Debug for TerrainMesh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (solid, water) = self.triangles();
        write!(
            f,
            "TerrainMesh {{ {} chunks, {solid} triangles of ground, {water} of water }}",
            self.chunks.len()
        )
    }
}

/// One terrain material's look: the image laid over it, named as a surface names one,
/// and its colour in `Terrain.MaterialColors`.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainMaterial {
    pub image: Rc<str>,
    pub color: Color,
}

/// The water's look, as the `Terrain` states it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    pub color: Color,
    /// 0 is opaque, 1 clear.
    pub transparency: f32,
    /// How much of the sky the water mirrors, 0 to 1.
    pub reflectance: f32,
    /// How tall the waves are, 0 to 1.
    pub wave_size: f32,
    /// How fast the waves move, 0 to 100.
    pub wave_speed: f32,
}

impl Default for Water {
    /// The water of a new place.
    fn default() -> Self {
        Water {
            color: Color::new(12.0 / 255.0, 84.0 / 255.0, 92.0 / 255.0),
            transparency: 0.3,
            reflectance: 1.0,
            wave_size: 0.15,
            wave_speed: 10.0,
        }
    }
}

/// A place's voxel terrain, to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Terrain {
    /// The surface. The renderer keeps what it made of each chunk and makes again only
    /// the chunks that changed since the revision it last saw, so a host keeps one
    /// mesh and changes it, rather than handing over a new one.
    pub mesh: Rc<TerrainMesh>,
    /// Each material's look, in the order of [`DEFAULT_TERRAIN_COLORS`].
    pub materials: Vec<TerrainMaterial>,
    pub water: Water,
}

/// Bytes in one corner as the device takes it: the place as three floats, the normal
/// as four signed bytes, and four bytes: the materials of the triangle's three corners
/// and which of the three this is.
pub(crate) const TERRAIN_VERTEX_BYTES: usize = 20;

/// Triangles as the corners the device draws, three for each triangle and none shared,
/// so each can carry all three of its triangle's materials.
#[cfg(test)]
pub(crate) fn vertices(triangles: &TerrainTriangles) -> Vec<u8> {
    let mut out = Vec::new();
    vertices_into(triangles, &mut out);
    out
}

/// [`vertices`] into a buffer kept for it, emptied first.
pub(crate) fn vertices_into(triangles: &TerrainTriangles, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(triangles.indices.len() * TERRAIN_VERTEX_BYTES);
    let snorm = |v: f32| ((v.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8;
    for (triangle, corners) in triangles.indices.chunks_exact(3).enumerate() {
        let own = triangles
            .triangle_materials
            .get(triangle)
            .copied()
            .unwrap_or(0);
        let material = |corner: u32| {
            let m = triangles
                .materials
                .get(corner as usize)
                .copied()
                .unwrap_or(own);
            if usize::from(m) < TERRAIN_MATERIALS {
                m
            } else {
                own
            }
        };
        let materials = [
            material(corners[0]),
            material(corners[1]),
            material(corners[2]),
        ];
        for (which, &corner) in corners.iter().enumerate() {
            let position = triangles
                .positions
                .get(corner as usize)
                .copied()
                .unwrap_or_default();
            let normal = triangles
                .normals
                .get(corner as usize)
                .copied()
                .unwrap_or([0.0, 1.0, 0.0]);
            for value in position {
                out.extend_from_slice(&value.to_le_bytes());
            }
            out.extend_from_slice(&[snorm(normal[0]), snorm(normal[1]), snorm(normal[2]), 0]);
            out.extend_from_slice(&[materials[0], materials[1], materials[2], which as u8]);
        }
    }
}

/// The six sides of what a matrix maps into its clip space, x and y from -w to w and
/// depth from 0 to w, each as a plane that is not below zero inside.
pub(crate) struct Sides([[f32; 4]; 6]);

impl Sides {
    pub fn new(matrix: &Mat4) -> Sides {
        let row = |r: usize| [matrix[0][r], matrix[1][r], matrix[2][r], matrix[3][r]];
        let (x, y, z, w) = (row(0), row(1), row(2), row(3));
        let less = |a: [f32; 4]| std::array::from_fn(|i| w[i] - a[i]);
        let more = |a: [f32; 4]| std::array::from_fn(|i| w[i] + a[i]);
        Sides([less(x), more(x), less(y), more(y), less(z), z])
    }

    /// Whether any of a box can be inside. A box wholly beyond one side is not.
    pub fn hold(&self, low: [f32; 3], high: [f32; 3]) -> bool {
        self.0.iter().all(|plane| {
            // The corner of the box farthest inside this side.
            let farthest = (0..3).fold(plane[3], |sum, a| {
                sum + plane[a] * if plane[a] > 0.0 { high[a] } else { low[a] }
            });
            farthest >= 0.0
        })
    }
}

/// Whether any of a box can be inside what `matrix` maps into its clip space.
#[cfg(test)]
pub(crate) fn seen(matrix: &Mat4, low: [f32; 3], high: [f32; 3]) -> bool {
    Sides::new(matrix).hold(low, high)
}

/// What the terrain shader is told of each material: the colour its image is
/// multiplied by, linear, and 1 if the image is there to be read. Without its image a
/// material is drawn in its own colour; with it, a colour of the material's default
/// shows the image as it is.
pub(crate) fn material_tints(terrain: &Terrain, has: &[bool]) -> Vec<[f32; 4]> {
    use crate::plan::srgb_to_linear;
    (0..TERRAIN_MATERIALS)
        .map(|i| {
            let color = terrain
                .materials
                .get(i)
                .map_or(DEFAULT_TERRAIN_COLORS[i], |m| m.color);
            let own = [color.r, color.g, color.b].map(srgb_to_linear);
            if has.get(i).copied().unwrap_or(false) {
                let base = DEFAULT_TERRAIN_COLORS[i];
                let base = [base.r, base.g, base.b].map(srgb_to_linear);
                [
                    own[0] / base[0].max(1e-4),
                    own[1] / base[1].max(1e-4),
                    own[2] / base[2].max(1e-4),
                    1.0,
                ]
            } else {
                [own[0], own[1], own[2], 0.0]
            }
        })
        .collect()
}

/// The side of the image of the water's waves, in pixels.
pub(crate) const WAVE_SIDE: u32 = 256;

/// The water's waves as an image that tiles: red and green the slope of the surface
/// along its two sides, from -1 at 0 to 1 at 255 as shares of the steepest slope, and
/// blue its height, the same way. The surface is many trains of waves, each a whole
/// number of times across the tile so that it tiles, of lengths from a third of the
/// tile to a thirtieth, running every way, the shorter lower but no less steep, so that
/// no one length or way stands out.
pub(crate) fn wave_image() -> crate::Image {
    use std::f32::consts::TAU;
    let side = WAVE_SIDE as usize;
    // The same numbers each time, from a small generator of our own.
    let mut seed: u32 = 0x9e37_79b9;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let mut waves: Vec<(i32, i32, f32, f32)> = Vec::new();
    while waves.len() < 72 {
        let cycles = 3.0 * 10.0f32.powf(next());
        let angle = next() * TAU;
        let kx = (cycles * angle.cos()).round() as i32;
        let ky = (cycles * angle.sin()).round() as i32;
        if (kx, ky) == (0, 0) || waves.iter().any(|w| (w.0, w.1) == (kx, ky)) {
            continue;
        }
        let k = ((kx * kx + ky * ky) as f32).sqrt();
        waves.push((kx, ky, k.powf(-1.4), next() * TAU));
    }
    // Each wave's phase splits into a part along x and a part along y, so a pixel
    // needs only products of what the two tables hold.
    let mut height = vec![0.0f32; side * side];
    let mut slope_x = vec![0.0f32; side * side];
    let mut slope_y = vec![0.0f32; side * side];
    for &(kx, ky, amplitude, phase) in &waves {
        let along = |k: i32, offset: f32| -> Vec<(f32, f32)> {
            (0..side)
                .map(|i| (TAU * k as f32 * i as f32 / side as f32 + offset).sin_cos())
                .collect()
        };
        let xs = along(kx, phase);
        let ys = along(ky, 0.0);
        for (y, &(sin_b, cos_b)) in ys.iter().enumerate() {
            for (x, &(sin_a, cos_a)) in xs.iter().enumerate() {
                let sin = sin_a * cos_b + cos_a * sin_b;
                let cos = cos_a * cos_b - sin_a * sin_b;
                let i = y * side + x;
                height[i] += amplitude * cos;
                slope_x[i] -= amplitude * TAU * kx as f32 * sin;
                slope_y[i] -= amplitude * TAU * ky as f32 * sin;
            }
        }
    }
    let largest = |values: &[f32]| values.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let steepest = largest(&slope_x).max(largest(&slope_y));
    let highest = largest(&height);
    let byte = |v: f32| ((v * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
    crate::Image::from_fn(WAVE_SIDE, WAVE_SIDE, |x, y| {
        let i = y as usize * side + x as usize;
        [
            byte(slope_x[i] / steepest),
            byte(slope_y[i] / steepest),
            byte(height[i] / highest),
            255,
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::view_projection;
    use crate::{Camera, Transform};

    fn one_triangle() -> TerrainTriangles {
        TerrainTriangles {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 3.0]],
            normals: vec![[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            materials: vec![0, 3, 200],
            indices: vec![0, 1, 2],
            triangle_materials: vec![16],
        }
    }

    #[test]
    fn each_corner_carries_its_triangles_three_materials_and_which_it_is() {
        let bytes = vertices(&one_triangle());
        assert_eq!(bytes.len(), 3 * TERRAIN_VERTEX_BYTES);
        for which in 0..3 {
            let corner = &bytes[which * TERRAIN_VERTEX_BYTES..][..TERRAIN_VERTEX_BYTES];
            // A corner with no terrain material takes the triangle's.
            assert_eq!(&corner[16..], &[0, 3, 16, which as u8]);
        }
        let second = &bytes[TERRAIN_VERTEX_BYTES..];
        assert_eq!(f32::from_le_bytes(second[0..4].try_into().unwrap()), 1.0);
        assert_eq!(&second[12..16], &[127, 0, 0, 0]);
        let third = &bytes[2 * TERRAIN_VERTEX_BYTES..];
        assert_eq!(f32::from_le_bytes(third[8..12].try_into().unwrap()), 3.0);
        assert_eq!(third[14] as i8, -127);
    }

    #[test]
    fn the_bounds_hold_every_corner() {
        assert_eq!(
            one_triangle().bounds(),
            Some(([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]))
        );
        assert_eq!(TerrainTriangles::default().bounds(), None);
    }

    #[test]
    fn only_boxes_in_view_are_seen() {
        // At the origin looking along -Z.
        let camera = Camera {
            transform: Transform::IDENTITY,
            field_of_view: 70.0,
        };
        let matrix = view_projection(&camera, 1.0);
        assert!(seen(&matrix, [-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]));
        // Behind the eye.
        assert!(!seen(&matrix, [-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]));
        // Far off to the side.
        assert!(!seen(&matrix, [100.0, -1.0, -11.0], [102.0, 1.0, -9.0]));
        // Round the eye.
        assert!(seen(&matrix, [-5.0, -5.0, -5.0], [5.0, 5.0, 5.0]));
    }

    #[test]
    fn a_default_colour_shows_the_image_as_it_is_and_another_tints_it() {
        let mut terrain = Terrain {
            mesh: Rc::default(),
            materials: DEFAULT_TERRAIN_COLORS
                .iter()
                .map(|&color| TerrainMaterial {
                    image: "image".into(),
                    color,
                })
                .collect(),
            water: Water::default(),
        };
        terrain.materials[3].color = Color::new(1.0, 0.0, 0.0);
        let has = [true; TERRAIN_MATERIALS];
        let tints = material_tints(&terrain, &has);
        for (i, tint) in tints.iter().enumerate() {
            if i != 3 {
                assert!(tint.iter().all(|c| (c - 1.0).abs() < 1e-4), "{i}: {tint:?}");
            }
        }
        assert!(tints[3][0] > 1.0 && tints[3][1] == 0.0);
        // With no image, the colour itself.
        let tints = material_tints(&terrain, &[false; TERRAIN_MATERIALS]);
        assert_eq!(tints[3], [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn the_used_materials_are_those_of_the_ground() {
        let mut mesh = TerrainMesh::new();
        mesh.set(
            [0, 0, 0],
            TerrainChunk {
                solid: one_triangle(),
                water: TerrainTriangles {
                    materials: vec![7],
                    ..Default::default()
                },
            },
        );
        let used = mesh.used_materials();
        let numbers: Vec<_> = (0..TERRAIN_MATERIALS).filter(|&i| used[i]).collect();
        assert_eq!(numbers, [0, 3, 16]);
        assert_eq!(mesh.triangles(), (1, 0));
        // Taken out, nothing is used.
        mesh.remove([0, 0, 0]);
        assert_eq!(mesh.used_materials(), [false; TERRAIN_MATERIALS]);
        assert_eq!(mesh.triangles(), (0, 0));
    }

    #[test]
    fn a_mesh_says_which_chunks_changed_since_a_revision() {
        let chunk = || TerrainChunk {
            solid: one_triangle(),
            water: TerrainTriangles::default(),
        };
        let mut mesh = TerrainMesh::new();
        assert_ne!(mesh.id(), TerrainMesh::new().id());
        mesh.set([0, 0, 0], chunk());
        mesh.set([1, 0, 0], chunk());
        let seen = mesh.revision();
        mesh.set([0, 0, 0], chunk());
        // An empty chunk takes the one there out; one where there is none changes
        // nothing.
        mesh.set([1, 0, 0], TerrainChunk::default());
        mesh.set([5, 0, 0], TerrainChunk::default());
        let changed: Vec<_> = mesh.changed_since(seen).unwrap().collect();
        assert_eq!(changed, [[0, 0, 0], [1, 0, 0]]);
        assert_eq!(mesh.len(), 1);
        assert_eq!(mesh.changed_since(mesh.revision()).unwrap().count(), 0);
        // Many changes later, the oldest are forgotten.
        for _ in 0..2000 {
            mesh.set([0, 0, 0], chunk());
        }
        assert!(mesh.changed_since(seen).is_none());
        assert!(mesh.changed_since(mesh.revision() - 10).unwrap().count() == 10);
    }

    #[test]
    fn the_waves_tile_and_lean_every_way() {
        let image = wave_image();
        let side = WAVE_SIDE;
        // Across each edge the slope changes no more than between two pixels inside.
        let step = |a: [u8; 4], b: [u8; 4]| (i32::from(a[0]) - i32::from(b[0])).abs();
        let inside = (0..side - 1)
            .map(|y| step(image.pixel(side / 2, y), image.pixel(side / 2 + 1, y)))
            .max()
            .unwrap();
        let across = (0..side)
            .map(|y| step(image.pixel(side - 1, y), image.pixel(0, y)))
            .max()
            .unwrap();
        assert!(across <= inside + 2, "{across} > {inside}");
        // Slopes run both ways about evenly.
        let mean = |c: usize| {
            image.rgba().chunks(4).map(|p| f64::from(p[c])).sum::<f64>() / f64::from(side * side)
        };
        assert!((mean(0) - 127.5).abs() < 4.0 && (mean(1) - 127.5).abs() < 4.0);
    }
}
