//! The grid of voxels, kept in chunks.

use std::collections::BTreeMap;

use crate::Material;

/// How many voxels a chunk has along each side.
pub const CHUNK: i32 = 32;
/// How wide a voxel is, in studs.
pub const VOXEL_STUDS: f32 = 4.0;
/// How wide a chunk is, in studs.
pub const CHUNK_STUDS: f32 = 128.0;

pub(crate) const CHUNK_VOXELS: usize = 32 * 32 * 32;

/// One voxel.
///
/// `solid` and `liquid` are how full the voxel is, in 255ths: 0 for none and 255 for
/// full, which is what Studio's `ReadVoxelChannels` gives times 255.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Voxel {
    /// What the solid part is made of. Air when there is none.
    pub material: Material,
    /// How much of the voxel is solid.
    pub solid: u8,
    /// How much of the voxel is water.
    pub liquid: u8,
}

impl Default for Material {
    fn default() -> Self {
        Material::AIR
    }
}

impl Voxel {
    /// A voxel with nothing in it.
    pub const EMPTY: Voxel = Voxel {
        material: Material::AIR,
        solid: 0,
        liquid: 0,
    };

    /// A voxel full of one solid material.
    pub fn full(material: Material) -> Voxel {
        Voxel {
            material,
            solid: 255,
            liquid: 0,
        }
    }

    /// Whether the voxel holds any solid.
    pub fn is_solid(self) -> bool {
        self.solid > 0
    }

    /// Whether the voxel holds any water.
    pub fn is_liquid(self) -> bool {
        self.liquid > 0
    }

    /// How much of the voxel is solid, from 0 to 1.
    pub fn solid_occupancy(self) -> f32 {
        f32::from(self.solid) / 255.0
    }

    /// How much of the voxel is water, from 0 to 1.
    pub fn liquid_occupancy(self) -> f32 {
        f32::from(self.liquid) / 255.0
    }
}

/// A chunk's voxels, as runs of equal voxels. The order is bottom to top (Y), then
/// along Z, then along X, as a file stores them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// Each run's voxel and the index one past its last voxel. The last ends at 32768.
    runs: Vec<(u16, Voxel)>,
    /// How many voxels hold solid, and how many hold water.
    solid: u32,
    liquid: u32,
}

impl Chunk {
    /// A chunk from its runs: each a voxel and how many times it repeats. The lengths
    /// must add up to the chunk's 32768 voxels.
    pub(crate) fn from_runs(lengths: impl IntoIterator<Item = (Voxel, u32)>) -> Option<Chunk> {
        let mut runs: Vec<(u16, Voxel)> = Vec::new();
        let (mut at, mut solid, mut liquid) = (0u32, 0u32, 0u32);
        for (voxel, length) in lengths {
            if length == 0 {
                continue;
            }
            at += length;
            if at as usize > CHUNK_VOXELS {
                return None;
            }
            solid += if voxel.is_solid() { length } else { 0 };
            liquid += if voxel.is_liquid() { length } else { 0 };
            // 32768 does not fit a u16, so an end is stored one less.
            let end = (at - 1) as u16;
            match runs.last_mut() {
                Some(last) if last.1 == voxel => last.0 = end,
                _ => runs.push((end, voxel)),
            }
        }
        (at as usize == CHUNK_VOXELS).then_some(Chunk {
            runs,
            solid,
            liquid,
        })
    }

    fn index(x: i32, y: i32, z: i32) -> u16 {
        ((y * CHUNK + z) * CHUNK + x) as u16
    }

    /// The voxel at a place in the chunk, each coordinate from 0 to 31.
    pub fn voxel(&self, x: i32, y: i32, z: i32) -> Voxel {
        let index = Self::index(x, y, z);
        let at = self.runs.partition_point(|run| run.0 < index);
        self.runs.get(at).map_or(Voxel::EMPTY, |run| run.1)
    }

    /// Calls `each` with every voxel, in the chunk's order.
    pub fn for_each(&self, mut each: impl FnMut(i32, i32, i32, Voxel)) {
        let mut index = 0u32;
        for &(end, voxel) in &self.runs {
            while index <= u32::from(end) {
                let i = index as i32;
                each(i % CHUNK, i / (CHUNK * CHUNK), (i / CHUNK) % CHUNK, voxel);
                index += 1;
            }
        }
    }

    /// How many of the chunk's voxels hold solid.
    pub fn solid_voxels(&self) -> u32 {
        self.solid
    }

    /// How many of the chunk's voxels hold water.
    pub fn liquid_voxels(&self) -> u32 {
        self.liquid
    }

    /// Whether every voxel is empty.
    pub fn is_empty(&self) -> bool {
        self.solid == 0 && self.liquid == 0
    }

    /// Whether every voxel is the same.
    pub(crate) fn uniform(&self) -> Option<Voxel> {
        (self.runs.len() == 1).then(|| self.runs[0].1)
    }
}

/// A terrain's voxels. A chunk is named by its place among chunks: chunk `[0, 0, 0]`
/// holds the voxels from the origin to 128 studs along each axis.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    chunks: BTreeMap<[i32; 3], Chunk>,
}

impl Grid {
    /// A grid with no voxels.
    pub fn new() -> Grid {
        Grid::default()
    }

    pub(crate) fn insert(&mut self, at: [i32; 3], chunk: Chunk) {
        if chunk.is_empty() {
            self.chunks.remove(&at);
        } else {
            self.chunks.insert(at, chunk);
        }
    }

    /// Whether the grid holds nothing.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// The chunks that hold anything, in order.
    pub fn chunks(&self) -> impl Iterator<Item = ([i32; 3], &Chunk)> {
        self.chunks.iter().map(|(at, chunk)| (*at, chunk))
    }

    /// A chunk, if it holds anything.
    pub fn chunk(&self, at: [i32; 3]) -> Option<&Chunk> {
        self.chunks.get(&at)
    }

    /// The voxel at a place among voxels: voxel `[0, 0, 0]` runs from the origin to 4
    /// studs along each axis.
    pub fn voxel(&self, at: [i32; 3]) -> Voxel {
        let chunk = at.map(|v| v.div_euclid(CHUNK));
        self.chunks.get(&chunk).map_or(Voxel::EMPTY, |c| {
            c.voxel(
                at[0].rem_euclid(CHUNK),
                at[1].rem_euclid(CHUNK),
                at[2].rem_euclid(CHUNK),
            )
        })
    }

    /// The voxel that holds a point, given in studs.
    pub fn voxel_at(&self, point: [f32; 3]) -> Voxel {
        self.voxel(point.map(|v| (v / VOXEL_STUDS).floor() as i32))
    }

    /// The solid material nearest a point on the terrain's surface: the voxel that
    /// holds the point if it is solid, or else the solid voxel beside it whose centre
    /// is nearest. Air if none of them is solid.
    pub fn material_near(&self, point: [f32; 3]) -> Material {
        let home = point.map(|v| (v / VOXEL_STUDS).floor() as i32);
        let mut best: Option<(f32, Material)> = None;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let at = [home[0] + dx, home[1] + dy, home[2] + dz];
                    let voxel = self.voxel(at);
                    if !voxel.is_solid() {
                        continue;
                    }
                    let mut distance = 0.0;
                    for axis in 0..3 {
                        let centre = (at[axis] as f32 + 0.5) * VOXEL_STUDS;
                        distance += (centre - point[axis]).powi(2);
                    }
                    if best.is_none_or(|b| distance < b.0) {
                        best = Some((distance, voxel.material));
                    }
                }
            }
        }
        best.map_or(Material::AIR, |b| b.1)
    }
}
