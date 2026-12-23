//! Voxel terrain as a frame holds it, and the work on it that needs no device.
//!
//! The terrain's surface reaches the renderer already meshed, in chunks: triangles in
//! studs, with each corner's normal and material. The renderer uploads each chunk's
//! triangles once, uploads again only the chunks the [`TerrainMesh`] says changed, and
//! draws the chunks the camera can see.

pub(crate) mod grass;
pub(crate) mod terrain_painter;

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::math::Mat4;
use crate::Color;

/// How many materials terrain can draw: one for each slot from 2 to 63. A material is
/// numbered by its slot less two, so 0 is grass and 20 pavement, the defaults in the
/// order of `Terrain.MaterialColors`, and 21 to 61 the slots a place sets itself.
pub const TERRAIN_MATERIALS: usize = 62;

/// How many default materials there are, grass to pavement.
pub const DEFAULT_MATERIALS: usize = 21;

/// What `Terrain.MaterialColors` holds in a new place, in sRGB, from grass to pavement.
/// A material whose colour is this shows its image as it is; another colour tints it.
pub const DEFAULT_TERRAIN_COLORS: [Color; DEFAULT_MATERIALS] = {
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
    /// How far up the ground faces at each corner, from -1 to 1, which chooses the image
    /// it shows of its material's: its normal's own upward part where not given. Given
    /// for ground lit flat, whose normals are its triangles', not its corners'.
    pub ups: Vec<f32>,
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
    /// How much less detail it has: 0 for its full mesh, 1 to 3 for one meshed from
    /// voxels 2, 4 or 8 times as wide. Such a mesh laps over the chunks beside it, and
    /// what lies outside its own chunk is drawn behind what they draw there.
    pub level: u8,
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

/// An image laid over terrain, named as a surface names one, and how many studs one
/// tile of it spans, with the maps laid the same way over it, if it has them.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainImage {
    pub name: Rc<str>,
    pub studs: f32,
    /// How its surface faces at each pixel: red the share along the image's width,
    /// green up its height, blue out of it, each from -1 at 0 to 1 at 255.
    pub normal: Option<Rc<str>>,
    /// How rough its surface is at each pixel, from 0 at black to 1 at white.
    pub roughness: Option<Rc<str>>,
}

impl TerrainImage {
    pub fn new(name: impl Into<Rc<str>>, studs: f32) -> TerrainImage {
        TerrainImage {
            name: name.into(),
            studs,
            normal: None,
            roughness: None,
        }
    }

    /// The image with a normal map and a roughness map.
    pub fn with_maps(mut self, normal: impl Into<Rc<str>>, roughness: impl Into<Rc<str>>) -> Self {
        self.normal = Some(normal.into());
        self.roughness = Some(roughness.into());
        self
    }
}

/// How many studs one tile of a default material's image spans.
pub const DEFAULT_TILE_STUDS: f32 = 16.0;

/// One terrain material's look.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainMaterial {
    /// The image laid on the sides, and on the top and bottom unless they have their
    /// own. With none, the material is drawn in its colour alone. The top's is drawn on
    /// ground up to about 66 degrees steep, and the bottom's on what faces down, within
    /// about 53 degrees of straight.
    pub side: Option<TerrainImage>,
    pub top: Option<TerrainImage>,
    pub bottom: Option<TerrainImage>,
    /// The colour that tints the image. Its base material's colour in
    /// [`DEFAULT_TERRAIN_COLORS`] shows the image as it is.
    pub color: Color,
    /// The default material it is made of, 0 for grass to 20 for pavement: how rough it
    /// is where no map says, how much it varies far off, whether it glows, how far it
    /// reaches over another where they meet, and which colour shows its image as it is.
    pub base: u8,
}

impl TerrainMaterial {
    /// A material drawn with one image on every face, a tile to `studs`.
    pub fn plain(image: impl Into<Rc<str>>, studs: f32, color: Color, base: u8) -> Self {
        TerrainMaterial {
            side: Some(TerrainImage::new(image, studs)),
            top: None,
            bottom: None,
            color,
            base,
        }
    }

    /// A material drawn in its colour alone.
    pub fn colour_alone(color: Color, base: u8) -> Self {
        TerrainMaterial {
            side: None,
            top: None,
            bottom: None,
            color,
            base,
        }
    }

    /// The image of each face, the sides first, then the top and the bottom.
    pub fn faces(&self) -> [Option<&TerrainImage>; 3] {
        let side = self.side.as_ref();
        [
            side,
            self.top.as_ref().or(side),
            self.bottom.as_ref().or(side),
        ]
    }

    /// The names of the images it is drawn with, its maps included.
    pub fn images(&self) -> impl Iterator<Item = &Rc<str>> {
        self.colour_images().chain(self.maps())
    }

    /// The names of its colour images, without their maps.
    pub fn colour_images(&self) -> impl Iterator<Item = &Rc<str>> {
        [&self.side, &self.top, &self.bottom]
            .into_iter()
            .flatten()
            .map(|image| &image.name)
    }

    /// The names of its images' normal and roughness maps.
    pub fn maps(&self) -> impl Iterator<Item = &Rc<str>> {
        [&self.side, &self.top, &self.bottom]
            .into_iter()
            .flatten()
            .flat_map(|image| [&image.normal, &image.roughness])
            .flatten()
    }
}

/// How rough a default material is where its image has no roughness map, 0 to 1, grass
/// to pavement: ice is glassy, glacier a little less, and the rest matte, as their maps
/// have them on the whole.
const ROUGHNESS: [f32; DEFAULT_MATERIALS] = [
    0.9,  // Grass
    0.65, // Slate
    0.85, // Concrete
    0.85, // Brick
    0.85, // Sand
    0.85, // WoodPlanks
    0.8,  // Rock
    0.35, // Glacier
    0.75, // Snow
    0.85, // Sandstone
    0.7,  // Mud
    0.85, // Basalt
    0.85, // Ground
    0.85, // CrackedLava
    0.85, // Asphalt
    0.85, // Cobblestone
    0.15, // Ice
    0.9,  // LeafyGrass
    0.85, // Salt
    0.85, // Limestone
    0.85, // Pavement
];

/// How much a default material's image is varied across wide ground, by a larger copy
/// of itself and its widest patches: fully for natural ground, little for laid courses
/// and planks, whose rows would show through as larger ones.
fn variation(base: usize) -> f32 {
    match base {
        3 | 5 | 20 => 0.15,
        15 => 0.5,
        _ => 1.0,
    }
}

/// How brightly a default material's image glows of itself where it is bright red:
/// only cracked lava's cracks do.
fn glow(base: usize) -> f32 {
    if base == 13 {
        1.6
    } else {
        0.0
    }
}

/// How far a default material reaches over another where the two meet, as a share
/// of the way across a triangle: brick and wood planks keep their faces nearly to a
/// corner of another material, which smudges only a little over them, as in Studio.
fn reach(base: usize) -> f32 {
    match base {
        3 | 5 => 0.5,
        _ => 0.0,
    }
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
    /// Each material's look, by its number: its slot less two. One with no look
    /// is drawn in its default's colour alone, or grass's past the defaults.
    pub materials: Vec<TerrainMaterial>,
    pub water: Water,
    /// The blades of grass on the grass material, or `None` where
    /// `Terrain.Decoration` is false.
    pub grass: Option<crate::Grass>,
}

/// Bytes in one corner as the device takes it: the place as three floats, the normal
/// as three signed bytes and a fourth for how far the corner is outside its own chunk,
/// and four bytes: the materials of the triangle's three corners, each with which
/// [`face`] of it the corner shows in the top two bits, and which of the three this is
/// with the chunk's level over it.
pub(crate) const TERRAIN_VERTEX_BYTES: usize = 20;

/// The least a corner faces up to show its material's top image: a slope of 66 degrees.
const TOP_FROM: f32 = 0.4;

/// The most it faces up, or the least down, to show the bottom's.
const BOTTOM_FROM: f32 = -0.6;

/// Which of its material's images a corner shows, by how far up the ground faces at it:
/// 0 the sides', 1 the top's, 2 the bottom's. A corner has one whole, as it has a
/// material, so on a slope near the bound whole corners change, not every pixel a
/// little. Both bounds are those that part Studio's corners on ramps of every slope.
fn face(up: f32) -> u8 {
    if up >= TOP_FROM {
        1
    } else if up > BOTTOM_FROM {
        0
    } else {
        2
    }
}

/// How many studs a chunk of terrain spans, as the terrain's grid has it.
pub(crate) const TERRAIN_CHUNK_STUDS: f32 = 128.0;

/// The studs that the fourth byte of a corner's normal, at its largest, says the
/// corner is outside its own chunk.
pub(crate) const OUTSIDE_STUDS: f32 = 64.0;

/// Triangles as the corners the device draws, three for each triangle and none shared,
/// so each can carry all three of its triangle's materials.
#[cfg(test)]
pub(crate) fn vertices(triangles: &TerrainTriangles) -> Vec<u8> {
    let mut out = Vec::new();
    vertices_into(triangles, [0; 3], 0, &mut out);
    out
}

/// [`vertices`] of a chunk at a place among chunks and of a level of detail, into a
/// buffer kept for it, emptied first. Each corner of a chunk with less detail says
/// how far it is outside the chunk, in studs, or how far inside as a negative; each
/// corner of a full mesh says it is well inside.
pub(crate) fn vertices_into(
    triangles: &TerrainTriangles,
    at: [i32; 3],
    level: u8,
    out: &mut Vec<u8>,
) {
    out.clear();
    out.reserve(triangles.indices.len() * TERRAIN_VERTEX_BYTES);
    let snorm = |v: f32| ((v.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8;
    let low = at.map(|c| c as f32 * TERRAIN_CHUNK_STUDS);
    let outside = |p: [f32; 3]| -> f32 {
        if level == 0 {
            return -OUTSIDE_STUDS;
        }
        (0..3)
            .map(|a| (low[a] - p[a]).max(p[a] - low[a] - TERRAIN_CHUNK_STUDS))
            .fold(f32::MIN, f32::max)
    };
    let level = level.min(3) << 2;
    for (triangle, corners) in triangles.indices.chunks_exact(3).enumerate() {
        let own = triangles
            .triangle_materials
            .get(triangle)
            .copied()
            .unwrap_or(0);
        let shown = |corner: u32| {
            let corner = corner as usize;
            let up = triangles
                .ups
                .get(corner)
                .copied()
                .or_else(|| triangles.normals.get(corner).map(|n| n[1]))
                .unwrap_or(1.0);
            let m = triangles.materials.get(corner).copied().unwrap_or(own);
            let m = if usize::from(m) < TERRAIN_MATERIALS {
                m
            } else {
                own
            };
            (m & 63) | face(up) << 6
        };
        let materials = [shown(corners[0]), shown(corners[1]), shown(corners[2])];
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
            out.extend_from_slice(&[
                snorm(normal[0]),
                snorm(normal[1]),
                snorm(normal[2]),
                snorm(outside(position) / OUTSIDE_STUDS),
            ]);
            out.extend_from_slice(&[
                materials[0],
                materials[1],
                materials[2],
                which as u8 | level,
            ]);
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

/// How many arrays of a vector for each material the terrain shader is told.
pub(crate) const MATERIAL_ARRAYS: usize = 7;

/// What the terrain shader is told of the materials: [`MATERIAL_ARRAYS`] arrays of a
/// vector for each material, one after the other.
///
/// - The colour its images are multiplied by, linear: its colour over its base
///   material's default, so the default shows an image as it is.
/// - Its own colour, linear, which a face with no image to read is drawn in.
/// - The layer among the material images of its side's, top's and bottom's image, or
///   -1 for none there to read; w unused.
/// - How many studs a tile of each of the three spans; w unused.
/// - The layer among the maps of the normal map of its side's, top's and bottom's
///   image, or -1 for none; w unused.
/// - The same of their roughness maps.
/// - How rough it is where no roughness map is read, how much its image is varied
///   across wide ground, how brightly it glows, and how far it reaches over another
///   material where the two meet.
///
/// `layer` says where an image is among the material images, and `map` where a map is
/// among the maps, if it is there to read.
pub(crate) fn material_floats(
    terrain: &Terrain,
    layer: &dyn Fn(&str) -> Option<u32>,
    map: &dyn Fn(&str) -> Option<u32>,
) -> Vec<f32> {
    use crate::frame::plan::srgb_to_linear;
    let mut arrays: [Vec<f32>; MATERIAL_ARRAYS] = Default::default();
    let found = |at: Option<u32>| at.map_or(-1.0, |at| at as f32);
    for i in 0..TERRAIN_MATERIALS {
        let material = terrain.materials.get(i);
        let base = material.map_or(if i < DEFAULT_MATERIALS { i } else { 0 }, |m| {
            usize::from(m.base).min(DEFAULT_MATERIALS - 1)
        });
        let color = material.map_or(DEFAULT_TERRAIN_COLORS[base], |m| m.color);
        let own = [color.r, color.g, color.b].map(srgb_to_linear);
        let default = DEFAULT_TERRAIN_COLORS[base];
        let default = [default.r, default.g, default.b].map(srgb_to_linear);
        arrays[0].extend([
            own[0] / default[0].max(1e-4),
            own[1] / default[1].max(1e-4),
            own[2] / default[2].max(1e-4),
            0.0,
        ]);
        arrays[1].extend([own[0], own[1], own[2], 0.0]);
        let faces = material.map_or([None; 3], TerrainMaterial::faces);
        for face in faces {
            arrays[2].push(found(face.and_then(|image| layer(&image.name))));
            arrays[3].push(face.map_or(DEFAULT_TILE_STUDS, |image| image.studs.max(0.01)));
            // A map is read only where its image is.
            let read = face.filter(|image| layer(&image.name).is_some());
            arrays[4].push(found(read.and_then(|image| map(image.normal.as_deref()?))));
            arrays[5].push(found(
                read.and_then(|image| map(image.roughness.as_deref()?)),
            ));
        }
        for array in &mut arrays[2..6] {
            array.push(0.0);
        }
        arrays[6].extend([ROUGHNESS[base], variation(base), glow(base), reach(base)]);
    }
    arrays.concat()
}

/// How high the swell rises above the water's still level, in studs, for each
/// `WaterWaveSize`, as Studio's was measured against a wall; between them a straight line.
const SWELL_RISE: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.05, 0.03),
    (0.15, 0.15),
    (0.25, 0.41),
    (0.5, 0.87),
    (0.75, 1.16),
    (1.0, 1.47),
];

/// How many studs from crest to crest the swell is at a `WaterWaveSize` of 1; it goes by
/// the size's square root.
const SWELL_LENGTH: f32 = 85.6;

/// How many studs the swell runs while the ripples play once.
const RIPPLE_LOOP: f64 = 20.0;

/// The water's swell and ripples as they stand at one moment.
///
/// The swell is one train of waves that runs along -X at `WaterWaveSpeed` studs a second,
/// its crests along Z. The ripples play in place, over and over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Waves {
    /// How high the swell rises above the still level, in studs.
    pub rise: f32,
    /// How many crests there are to a stud.
    pub crests: f32,
    /// How far the swell has run, in crests, from 0 to 1.
    pub run: f32,
    /// How far the ripples are through their loop, from 0 to 1.
    pub ripple: f32,
}

impl Waves {
    /// The waves once a swell has run `studs`, for a `WaterWaveSize`.
    pub fn new(size: f32, studs: f64) -> Waves {
        let size = size.clamp(0.0, 1.0);
        let mut rise = 0.0;
        for pair in SWELL_RISE.windows(2) {
            let ((a, low), (b, high)) = (pair[0], pair[1]);
            if size > a {
                rise = low + (high - low) * ((size - a) / (b - a)).min(1.0);
            }
        }
        // A swell with no height may be as long as any.
        let length = SWELL_LENGTH * size.max(0.01).sqrt();
        Waves {
            rise,
            crests: 1.0 / length,
            run: (studs / f64::from(length)).fract() as f32,
            ripple: (studs / RIPPLE_LOOP).fract() as f32,
        }
    }

    /// How far the swell lifts the water's surface at a place along X, in studs, as
    /// `terrain.wgsl` does.
    #[cfg(test)]
    pub fn height(&self, x: f32) -> f32 {
        self.rise * (std::f32::consts::TAU * (x * self.crests + self.run)).sin()
    }
}

/// How many studs the swell has run: `WaterWaveSpeed` each second, so a change of speed
/// changes how fast the waves move from where they are, and a speed of 0 holds them
/// where they are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WaveClock {
    last: Option<f64>,
    studs: f64,
}

impl WaveClock {
    /// Moves the waves on to a frame's `time` at `speed`, and gives how far they have
    /// run. Time that goes back, or jumps more than a second, does not move them.
    pub fn advance(&mut self, time: f64, speed: f32) -> f64 {
        // At first as if they had run since the game's time began, so they stand the same
        // at one time whenever the terrain was first drawn.
        let step = time - self.last.unwrap_or(0.0);
        if self.last.is_none() || (0.0..=1.0).contains(&step) {
            self.studs += step * f64::from(speed.clamp(0.0, 100.0));
        }
        self.last = Some(time);
        self.studs
    }
}

/// The side of each image of the water's ripples, in pixels, and how many there are.
pub(crate) const RIPPLE_SIDE: u32 = 256;
pub(crate) const RIPPLE_LAYERS: u32 = 4;

/// How many times the spread of a ripple image's slopes its bytes reach either way.
/// `terrain.wgsl` holds the same number.
const RIPPLE_REACH: f32 = 4.0;

/// How far a train of ripples may run aside from the image's height, in radians, so
/// their crests lie more across the image than up it.
const RIPPLE_SPREAD: f32 = 1.2;

/// The water's ripples as images that tile, one for each number of times its waves pass
/// a point while the ripples play once: one for the first, two for the second, and so on.
///
/// Each is many trains of waves running up and down the image, more or less, each a whole number of times across
/// the image so that it tiles. A wave that moves is the sum of two that stand, one a
/// quarter of a wave behind the other, so an image holds the slope of the surface along
/// its two sides twice: red and green when the loop begins, blue and alpha a quarter of a
/// pass later. The cosine and sine of the time mix the two into every moment between, and
/// the loop closes with no seam. Slopes are held as shares of [`RIPPLE_REACH`] times
/// their spread, from -1 at 0 to 1 at 255.
pub(crate) fn ripple_images() -> Vec<crate::Image> {
    use std::f32::consts::TAU;
    let side = RIPPLE_SIDE as usize;
    // The same numbers each time, from a small generator of our own.
    let mut seed: u32 = 0x9e37_79b9;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    (0..RIPPLE_LAYERS)
        .map(|_| {
            let mut slopes = vec![[0.0f32; 4]; side * side];
            let mut waves: Vec<(i32, i32)> = Vec::new();
            while waves.len() < 24 {
                let cycles = 6.0 * 2.0f32.powf(next());
                let angle = (next() * 2.0 - 1.0) * RIPPLE_SPREAD;
                let ahead = if next() < 0.5 { 1.0 } else { -1.0 };
                let kx = (cycles * angle.sin()).round() as i32;
                let ky = (cycles * angle.cos() * ahead).round() as i32;
                if waves.contains(&(kx, ky)) {
                    continue;
                }
                waves.push((kx, ky));
                let k = ((kx * kx + ky * ky) as f32).sqrt();
                let lean = [kx as f32 / k, ky as f32 / k];
                // The phase splits into a part along x and a part along y, so a pixel
                // needs only products of what the two tables hold.
                let along = |k: i32, offset: f32| -> Vec<(f32, f32)> {
                    (0..side)
                        .map(|i| (TAU * k as f32 * i as f32 / side as f32 + offset).sin_cos())
                        .collect()
                };
                let (xs, ys) = (along(kx, next() * TAU), along(ky, 0.0));
                for (row, &(sin_b, cos_b)) in slopes.chunks_mut(side).zip(&ys) {
                    for (slope, &(sin_a, cos_a)) in row.iter_mut().zip(&xs) {
                        let sin = sin_a * cos_b + cos_a * sin_b;
                        let cos = cos_a * cos_b - sin_a * sin_b;
                        slope[0] += lean[0] * cos;
                        slope[1] += lean[1] * cos;
                        slope[2] += lean[0] * sin;
                        slope[3] += lean[1] * sin;
                    }
                }
            }
            let sum: f32 = slopes.iter().flatten().map(|v| v * v).sum();
            let spread = (sum / (slopes.len() * 4) as f32).sqrt();
            crate::Image::from_fn(RIPPLE_SIDE, RIPPLE_SIDE, |x, y| {
                slopes[y as usize * side + x as usize].map(|v| {
                    let share = v / (spread * RIPPLE_REACH);
                    ((share * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
                })
            })
        })
        .collect()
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
            ups: Vec::new(),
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
            // The first faces up, so it shows the top's image; the others the sides'.
            assert_eq!(&corner[16..], &[1 << 6, 3, 16, which as u8]);
        }
        let second = &bytes[TERRAIN_VERTEX_BYTES..];
        assert_eq!(f32::from_le_bytes(second[0..4].try_into().unwrap()), 1.0);
        // A full mesh's corner is well inside its chunk.
        assert_eq!(&second[12..16], &[127, 0, 0, 129]);
        let third = &bytes[2 * TERRAIN_VERTEX_BYTES..];
        assert_eq!(f32::from_le_bytes(third[8..12].try_into().unwrap()), 3.0);
        assert_eq!(third[14] as i8, -127);
    }

    #[test]
    fn a_corner_shows_the_image_of_the_way_the_ground_faces_there() {
        // Studio changes at a slope of 66 degrees, and at 53 from facing straight down.
        let at = |slope: f32| face(slope.to_radians().cos());
        assert_eq!([0.0, 45.0, 66.0].map(at), [1; 3]);
        assert_eq!([67.0, 90.0, 126.0].map(at), [0; 3]);
        assert_eq!([127.5, 180.0].map(at), [2; 2]);
        // On ground lit flat, by the way its corner faces, not its triangle.
        let mut flat = one_triangle();
        flat.ups = vec![0.1, 0.9, -0.9];
        let bytes = vertices(&flat);
        let faces = [16, 17, 18].map(|i| bytes[i] >> 6);
        assert_eq!(faces, [0, 1, 2]);
    }

    #[test]
    fn a_corner_of_less_detail_says_how_far_outside_its_chunk_it_is() {
        // The chunk at [1, 0, 0] spans 128 to 256 studs along X; at level 2.
        let mut triangles = one_triangle();
        triangles.positions = vec![[130.0, 64.0, 10.0], [96.0, 64.0, 10.0], [200.0, 64.0, 10.0]];
        let mut bytes = Vec::new();
        vertices_into(&triangles, [1, 0, 0], 2, &mut bytes);
        let corner = |i: usize| &bytes[i * TERRAIN_VERTEX_BYTES..][..TERRAIN_VERTEX_BYTES];
        let outside = |i: usize| f32::from(corner(i)[15] as i8) / 127.0 * OUTSIDE_STUDS;
        // 2 studs inside, 32 outside, and 10 inside: the nearest side counts.
        assert!((outside(0) + 2.0).abs() < 0.5, "{}", outside(0));
        assert!((outside(1) - 32.0).abs() < 0.5, "{}", outside(1));
        assert!((outside(2) + 10.0).abs() < 0.5, "{}", outside(2));
        // The level rides over which corner it is.
        assert_eq!(corner(1)[19], 1 | 2 << 2);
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
        let mut materials: Vec<TerrainMaterial> = DEFAULT_TERRAIN_COLORS
            .iter()
            .enumerate()
            .map(|(i, &color)| TerrainMaterial::plain("image", 16.0, color, i as u8))
            .collect();
        // Ice with maps, one of which has come.
        materials[16].side = Some(TerrainImage::new("image", 16.0).with_maps("normal", "rough"));
        // A slot of rock tinted red, with its own top, and one drawn purple.
        let mut red = TerrainMaterial::plain("image", 10.0, Color::new(1.0, 0.0, 0.0), 6);
        red.top = Some(TerrainImage::new("top", 4.0));
        materials.push(red);
        materials.push(TerrainMaterial::colour_alone(Color::new(1.0, 0.0, 1.0), 2));
        let terrain = Terrain {
            mesh: Rc::default(),
            materials,
            water: Water::default(),
            grass: None,
        };
        let layer = |name: &str| match name {
            "image" => Some(0),
            "top" => Some(5),
            _ => None,
        };
        let map = |name: &str| (name == "normal").then_some(3);
        let floats = material_floats(&terrain, &layer, &map);
        assert_eq!(floats.len(), 4 * MATERIAL_ARRAYS * TERRAIN_MATERIALS);
        let vector = |array: usize, i: usize| {
            let at = (array * TERRAIN_MATERIALS + i) * 4;
            [floats[at], floats[at + 1], floats[at + 2], floats[at + 3]]
        };
        for i in 0..DEFAULT_MATERIALS {
            let tint = vector(0, i);
            assert!(
                tint[..3].iter().all(|c| (c - 1.0).abs() < 1e-4),
                "{i}: {tint:?}"
            );
            assert_eq!(&vector(2, i)[..3], &[0.0; 3]);
        }
        // Red over rock's default.
        assert!(vector(0, 21)[0] > 1.0 && vector(0, 21)[1] == 0.0);
        assert_eq!(vector(2, 21), [0.0, 5.0, 0.0, 0.0]);
        assert_eq!(vector(3, 21), [10.0, 4.0, 10.0, 0.0]);
        // No image: its own colour, and no layers.
        assert_eq!(vector(1, 22), [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(&vector(2, 22)[..3], &[-1.0; 3]);
        // Ice's normal map is read on every face; its roughness map has not come, so it
        // is as smooth as ice is.
        assert_eq!(vector(4, 16), [3.0, 3.0, 3.0, 0.0]);
        assert_eq!(vector(5, 16), [-1.0, -1.0, -1.0, 0.0]);
        assert_eq!(vector(4, 0), [-1.0, -1.0, -1.0, 0.0]);
        assert_eq!(vector(6, 16)[0], 0.15);
        // Brick's courses vary little; lava glows.
        assert!(vector(6, 3)[1] < 0.5 && vector(6, 0)[1] == 1.0);
        assert!(vector(6, 13)[2] > 0.0 && vector(6, 0)[2] == 0.0);
        // Brick reaches over grass where they meet.
        assert!(vector(6, 3)[3] > 0.0 && vector(6, 0)[3] == 0.0);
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
                level: 0,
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
            level: 0,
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
    fn the_ripples_tile_and_lean_every_way() {
        let images = ripple_images();
        assert_eq!(images.len(), RIPPLE_LAYERS as usize);
        let side = RIPPLE_SIDE;
        for image in &images {
            // Across each edge the slope changes no more than between two pixels inside.
            let step = |a: [u8; 4], b: [u8; 4]| (i32::from(a[0]) - i32::from(b[0])).abs();
            let inside = (0..side - 1)
                .flat_map(|x| (0..side).map(move |y| (x, y)))
                .map(|(x, y)| step(image.pixel(x, y), image.pixel(x + 1, y)))
                .max()
                .unwrap();
            let across = (0..side)
                .map(|y| step(image.pixel(side - 1, y), image.pixel(0, y)))
                .max()
                .unwrap();
            assert!(across <= inside + 1, "{across} > {inside}");
            // Slopes run both ways about evenly, as far one way as the other.
            let pixels = f64::from(side * side);
            for channel in 0..4 {
                let values = || {
                    image
                        .rgba()
                        .chunks(4)
                        .map(|p| f64::from(p[channel]) - 127.5)
                };
                assert!((values().sum::<f64>() / pixels).abs() < 2.0);
                let spread = (values().map(|v| v * v).sum::<f64>() / pixels).sqrt();
                assert!((15.0..44.0).contains(&spread), "{spread}");
            }
        }
    }

    #[test]
    fn the_swell_is_as_tall_and_as_long_as_studios() {
        // Studio, on a white wall in the water: how high the crests rose above the still
        // level and how far apart they were.
        for (size, rise, length) in [
            (0.05, 0.03, 19.1),
            (0.15, 0.15, 33.2),
            (0.25, 0.41, 42.8),
            (0.5, 0.87, 60.5),
            (0.75, 1.16, 74.1),
            (1.0, 1.47, 85.6),
        ] {
            let waves = Waves::new(size, 0.0);
            assert!((waves.rise - rise).abs() < 1e-3, "{size}: {}", waves.rise);
            assert!((1.0 / waves.crests - length).abs() < 0.1, "{size}");
            let top = (0..2000)
                .map(|i| waves.height(i as f32 * 0.1))
                .fold(0.0, f32::max);
            assert!((top - rise).abs() < 0.01, "{size}: {top}");
        }
        assert_eq!(Waves::new(0.0, 12.0).height(3.0), 0.0);
    }

    #[test]
    fn the_swell_runs_along_minus_x_at_the_wave_speed() {
        for speed in [2.0, 10.0, 50.0, 100.0] {
            let mut clock = WaveClock::default();
            clock.advance(5.0, speed);
            let before = Waves::new(1.0, clock.advance(5.1, speed));
            let after = Waves::new(1.0, clock.advance(5.6, speed));
            for x in [0.0, 17.0, 40.0, 300.0] {
                let there = before.height(x);
                let here = after.height(x - speed * 0.5);
                assert!((here - there).abs() < 1e-3, "{speed}, {x}: {here} {there}");
            }
        }
    }

    #[test]
    fn the_ripples_play_once_in_20_studs_of_the_swells_run() {
        // Studio: every 2 seconds at WaterWaveSpeed 10, every 0.4 at 50.
        let mut clock = WaveClock::default();
        clock.advance(0.0, 10.0);
        clock.advance(1.0, 10.0);
        assert!((Waves::new(0.15, clock.advance(1.5, 10.0)).ripple - 0.75).abs() < 1e-6);
        clock.advance(2.0, 10.0);
        assert!((Waves::new(0.15, clock.advance(2.2, 50.0)).ripple - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_wave_speed_of_0_holds_the_waves_still_where_they_are() {
        let mut clock = WaveClock::default();
        for frame in 0..100 {
            clock.advance(frame as f64 / 30.0, 10.0);
        }
        let held = clock.advance(100.0 / 30.0, 0.0);
        assert!(held > 30.0, "the swell had moved before it was held");
        for frame in 101..200 {
            assert_eq!(clock.advance(frame as f64 / 30.0, 0.0), held);
        }
        // Started again, they go on from where they stood.
        let next = clock.advance(200.0 / 30.0, 10.0);
        assert!(next > held && next - held < 0.4);
        // Time that goes back or leaps ahead does not move them.
        assert_eq!(clock.advance(1.0, 10.0), next);
        assert_eq!(clock.advance(50.0, 10.0), next);
    }

    #[test]
    fn the_shader_reads_the_ripples_as_the_renderer_makes_them() {
        let shader = include_str!("terrain.wgsl");
        assert!(shader.contains(&format!("const RIPPLE_LAYERS: i32 = {RIPPLE_LAYERS};")));
        assert!(shader.contains(&format!("const RIPPLE_REACH: f32 = {RIPPLE_REACH:?};")));
    }
}
