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
    /// own. With none, the material is drawn in its colour alone.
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
/// and four bytes: the materials of the triangle's three corners, and which of the
/// three this is with the chunk's level over it.
pub(crate) const TERRAIN_VERTEX_BYTES: usize = 20;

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
pub(crate) const MATERIAL_ARRAYS: usize = 6;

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
///   image, or -1 for none; and of its side's roughness map.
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
    use crate::plan::srgb_to_linear;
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
        }
        arrays[2].push(0.0);
        arrays[3].push(0.0);
        let side = faces[0].filter(|image| layer(&image.name).is_some());
        arrays[4].push(found(
            side.and_then(|image| map(image.roughness.as_deref()?)),
        ));
        arrays[5].extend([ROUGHNESS[base], variation(base), glow(base), reach(base)]);
    }
    arrays.concat()
}

/// The trains of long waves that move the water's surface up and down: for each, its
/// length in studs, the way it runs over X and Z, and how many times a second it
/// passes a point at a `WaterWaveSpeed` of 10. `terrain.wgsl` holds the same numbers.
#[cfg(test)]
pub(crate) const SWELL: [(f32, [f32; 2], f32); 3] = [
    (40.0, [0.8, 0.6], 0.36),
    (55.0, [-0.28, 0.96], 0.31),
    (70.0, [-0.6, -0.8], 0.27),
];

/// How tall each train of the swell is, in studs, for each step of `WaterWaveSize`.
#[cfg(test)]
pub(crate) const SWELL_HEIGHT: f32 = 0.6;

/// How many seconds of the waves' clock pass in a second, for a `WaterWaveSpeed`:
/// 1 at 10, none at 0, so the waves stand still, and between the speeds Studio's
/// waves were timed at, a straight line.
pub(crate) fn wave_clock_rate(speed: f32) -> f32 {
    const AT: [(f32, f32); 4] = [(0.0, 0.0), (10.0, 1.0), (50.0, 1.8), (100.0, 4.3)];
    let speed = speed.clamp(0.0, 100.0);
    for pair in AT.windows(2) {
        let ((a, ra), (b, rb)) = (pair[0], pair[1]);
        if speed <= b {
            return ra + (rb - ra) * (speed - a) / (b - a);
        }
    }
    AT[3].1
}

/// The waves' clock: seconds of their own, which pass faster or slower by
/// `WaterWaveSpeed`, so a change of speed changes how fast they move from where they
/// are, and a speed of 0 holds them where they are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WaveClock {
    last: Option<f64>,
    clock: f64,
}

impl WaveClock {
    /// Moves the clock on to a frame's `time` at `speed`, and gives it. Time that goes
    /// back, or jumps more than a second, does not move it.
    pub fn advance(&mut self, time: f64, speed: f32) -> f32 {
        if let Some(last) = self.last {
            let step = time - last;
            if (0.0..=1.0).contains(&step) {
                self.clock += step * f64::from(wave_clock_rate(speed));
            }
        }
        self.last = Some(time);
        // Kept within a span every train of the swell repeats over closely, so the
        // shader's single floats stay exact.
        (self.clock % 10_000.0) as f32
    }
}

#[cfg(test)]
/// How far the swell lifts the water's surface at a point, in studs, for a
/// `WaterWaveSize` and the waves' clock, as `terrain.wgsl` does.
pub(crate) fn swell_height(at: [f32; 2], size: f32, clock: f32) -> f32 {
    use std::f32::consts::TAU;
    SWELL
        .iter()
        .map(|&(length, way, often)| {
            let along = at[0] * way[0] + at[1] * way[1];
            (TAU * (along / length - often * clock)).sin()
        })
        .sum::<f32>()
        * SWELL_HEIGHT
        * size.clamp(0.0, 1.0)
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
        // A full mesh's corner is well inside its chunk.
        assert_eq!(&second[12..16], &[127, 0, 0, 129]);
        let third = &bytes[2 * TERRAIN_VERTEX_BYTES..];
        assert_eq!(f32::from_le_bytes(third[8..12].try_into().unwrap()), 3.0);
        assert_eq!(third[14] as i8, -127);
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
        assert_eq!(vector(4, 16), [3.0, 3.0, 3.0, -1.0]);
        assert_eq!(vector(4, 0), [-1.0; 4]);
        assert_eq!(vector(5, 16)[0], 0.15);
        // Brick's courses vary little; lava glows.
        assert!(vector(5, 3)[1] < 0.5 && vector(5, 0)[1] == 1.0);
        assert!(vector(5, 13)[2] > 0.0 && vector(5, 0)[2] == 0.0);
        // Brick reaches over grass where they meet.
        assert!(vector(5, 3)[3] > 0.0 && vector(5, 0)[3] == 0.0);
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

    /// The swell's height at a point over `seconds` at `speed`, sampled 30 times a
    /// second.
    fn swell_over(at: [f32; 2], size: f32, speed: f32, seconds: f32) -> Vec<f32> {
        let mut clock = WaveClock::default();
        (0..(seconds * 30.0) as usize)
            .map(|frame| {
                let now = clock.advance(frame as f64 / 30.0, speed);
                swell_height(at, size, now)
            })
            .collect()
    }

    #[test]
    fn the_swell_is_as_tall_as_studios_for_each_wave_size() {
        // Studio, watched on a ruler at WaterWaveSpeed 10: 0 flat, 0.15 about 0.24
        // either way, 0.5 about 0.5 with a spread of 0.35, 1 at least 1.2 with 0.77.
        let spread = |size: f32| {
            let mut all = Vec::new();
            for x in 0..8 {
                for z in 0..8 {
                    all.extend(swell_over(
                        [x as f32 * 13.0, z as f32 * 11.0],
                        size,
                        10.0,
                        30.0,
                    ));
                }
            }
            let mean = all.iter().sum::<f32>() / all.len() as f32;
            let sd =
                (all.iter().map(|h| (h - mean).powi(2)).sum::<f32>() / all.len() as f32).sqrt();
            (sd, all.iter().fold(0.0f32, |m, h| m.max(h.abs())))
        };
        assert_eq!(spread(0.0), (0.0, 0.0));
        let (sd, top) = spread(0.5);
        assert!((0.28..0.42).contains(&sd), "{sd}");
        assert!(top > 0.5 && top < 1.0, "{top}");
        let (sd, top) = spread(1.0);
        assert!((0.62..0.85).contains(&sd), "{sd}");
        assert!(top > 1.2 && top < 1.9, "{top}");
        // Over six seconds at one point, as the ruler was watched.
        let small = swell_over([55.0, -5.0], 0.15, 10.0, 6.0);
        let reach = small.iter().fold(0.0f32, |m, h| m.max(h.abs()));
        assert!((0.12..0.3).contains(&reach), "{reach}");
    }

    #[test]
    fn the_swell_passes_a_point_as_often_as_studios() {
        // Studio: about 0.17 to 0.34 times a second at WaterWaveSpeed 10, about 0.54
        // at 50 and 1.3 at 100, timed to within 0.17.
        for (speed, low, high) in [(10.0, 0.17, 0.4), (50.0, 0.37, 0.71), (100.0, 1.0, 1.6)] {
            for &(_, _, often) in &SWELL {
                let passes = often * wave_clock_rate(speed);
                assert!((low..high).contains(&passes), "{speed}: {passes}");
            }
        }
    }

    #[test]
    fn a_wave_speed_of_0_holds_the_swell_still_where_it_is() {
        let mut clock = WaveClock::default();
        for frame in 0..100 {
            clock.advance(frame as f64 / 30.0, 10.0);
        }
        let held = clock.advance(100.0 / 30.0, 0.0);
        assert!(held > 3.0, "the swell had moved before it was held");
        for frame in 101..200 {
            assert_eq!(clock.advance(frame as f64 / 30.0, 0.0), held);
        }
        assert!(swell_height([3.0, 7.0], 1.0, held).abs() > 0.0);
        // Started again, it goes on from where it stood.
        let next = clock.advance(200.0 / 30.0, 10.0);
        assert!(next > held && next - held < 0.04);
        assert_eq!(wave_clock_rate(0.0), 0.0);
        assert_eq!(wave_clock_rate(10.0), 1.0);
        assert!(wave_clock_rate(30.0) < wave_clock_rate(50.0));
        assert_eq!(wave_clock_rate(1000.0), wave_clock_rate(100.0));
    }

    #[test]
    fn points_four_studs_apart_rise_and_fall_together() {
        // Studio: two points 4 studs apart moved together, correlated 0.9.
        let a = swell_over([50.0, -5.0], 1.0, 10.0, 60.0);
        let b = swell_over([54.0, -5.0], 1.0, 10.0, 60.0);
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        let (ma, mb) = (mean(&a), mean(&b));
        let cov: f32 = a.iter().zip(&b).map(|(x, y)| (x - ma) * (y - mb)).sum();
        let var = |v: &[f32], m: f32| v.iter().map(|x| (x - m).powi(2)).sum::<f32>();
        let r = cov / (var(&a, ma) * var(&b, mb)).sqrt();
        assert!(r > 0.85, "{r}");
    }

    #[test]
    fn the_shader_swells_as_the_renderer_does() {
        let shader = include_str!("terrain.wgsl");
        let list = |values: Vec<String>| values.join(", ");
        let lengths = list(SWELL.iter().map(|s| format!("{:?}", s.0)).collect());
        let ways = list(
            SWELL
                .iter()
                .map(|s| format!("vec2<f32>({:?}, {:?})", s.1[0], s.1[1]))
                .collect(),
        );
        let often = list(SWELL.iter().map(|s| format!("{:?}", s.2)).collect());
        assert!(shader.contains(&format!("const SWELL_LENGTH = array<f32, 3>({lengths});")));
        assert!(shader.contains(&format!("const SWELL_WAY = array<vec2<f32>, 3>({ways});")));
        assert!(shader.contains(&format!("const SWELL_OFTEN = array<f32, 3>({often});")));
        assert!(shader.contains(&format!("const SWELL_HEIGHT: f32 = {:?};", SWELL_HEIGHT)));
        for &(_, way, _) in &SWELL {
            assert!((way[0].hypot(way[1]) - 1.0).abs() < 1e-3);
        }
    }
}
