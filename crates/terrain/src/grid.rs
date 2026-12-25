//! The grid of voxels, kept in chunks, and what has changed in it.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::slots::SLOTS;
use crate::{Material, Shape, Slots};

/// How many voxels a chunk has along each side.
pub const CHUNK: i32 = 32;
/// How wide a voxel is, in studs.
pub const VOXEL_STUDS: f32 = 4.0;
/// How wide a chunk is, in studs.
pub const CHUNK_STUDS: f32 = 128.0;

pub(crate) const CHUNK_VOXELS: usize = 32 * 32 * 32;
/// How many voxels round a chunk its mesh is made from, besides its own.
pub(crate) const MESH_PAD: i32 = 2;
/// How many chunks are kept unpacked for writing before the oldest are packed again.
const DENSE_LIMIT: usize = 256;
/// A chunk with more runs than this is kept unpacked: runs would hold little less.
const RUN_LIMIT: usize = 8192;
/// A write to a packed chunk that would move more run entries than this, over all its
/// rows, unpacks the chunk first.
const SPLICE_LIMIT: usize = 200_000;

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

    /// The voxel as the grid keeps it: no material without solid, and water as water,
    /// not as a solid material.
    pub fn normalised(mut self) -> Voxel {
        if self.material == Material::WATER {
            self.liquid = self.liquid.max(self.solid);
            self.solid = 0;
        }
        if self.solid == 0 || self.material == Material::AIR {
            self.solid = 0;
            self.material = Material::AIR;
        }
        self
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

/// How a chunk keeps its voxels.
#[derive(Clone, Debug)]
enum Store {
    /// Runs of equal voxels: each run's voxel and the index of its last voxel. The
    /// last run ends at 32767, and no two neighbours hold the same voxel.
    Runs(Vec<(u16, Voxel)>),
    /// Every voxel, for a chunk that is being written to.
    Dense(Box<[Voxel]>),
}

/// A chunk's voxels. The order is bottom to top (Y), then along Z, then along X, as a
/// file stores them.
#[derive(Clone, Debug)]
pub struct Chunk {
    store: Store,
    /// How many voxels hold solid, and how many hold water.
    solid: u32,
    liquid: u32,
}

impl PartialEq for Chunk {
    fn eq(&self, other: &Chunk) -> bool {
        if self.solid != other.solid || self.liquid != other.liquid {
            return false;
        }
        match (&self.store, &other.store) {
            (Store::Runs(a), Store::Runs(b)) => a == b,
            (Store::Dense(a), Store::Dense(b)) => a == b,
            _ => self.run_ends() == other.run_ends(),
        }
    }
}

impl Eq for Chunk {}

/// The runs of a chunk's voxels.
fn pack(voxels: &[Voxel]) -> Vec<(u16, Voxel)> {
    let mut runs: Vec<(u16, Voxel)> = Vec::new();
    for (index, &voxel) in voxels.iter().enumerate() {
        match runs.last_mut() {
            Some(last) if last.1 == voxel => last.0 = index as u16,
            _ => runs.push((index as u16, voxel)),
        }
    }
    runs
}

/// Writes voxels over part of a chunk's runs, from the voxel at `start` on.
fn splice(runs: &mut Vec<(u16, Voxel)>, start: usize, new: &[Voxel]) {
    let last = start + new.len() - 1;
    // The runs that hold the first and the last voxel written.
    let mut first_run = runs.partition_point(|run| usize::from(run.0) < start);
    let mut last_run =
        first_run + runs[first_run..].partition_point(|run| usize::from(run.0) < last);
    let begins = if first_run == 0 {
        0
    } else {
        usize::from(runs[first_run - 1].0) + 1
    };
    // What takes their place: what is left of the first, the new voxels, and what is
    // left of the last.
    let mut middle = [(0u16, Voxel::EMPTY); CHUNK as usize + 2];
    let mut count = 0;
    if begins < start {
        middle[0] = ((start - 1) as u16, runs[first_run].1);
        count = 1;
    }
    for (offset, &voxel) in new.iter().enumerate() {
        let end = (start + offset) as u16;
        if count > 0 && middle[count - 1].1 == voxel {
            middle[count - 1].0 = end;
        } else {
            middle[count] = (end, voxel);
            count += 1;
        }
    }
    let (tail_end, tail) = runs[last_run];
    if usize::from(tail_end) > last {
        if middle[count - 1].1 == tail {
            middle[count - 1].0 = tail_end;
        } else {
            middle[count] = (tail_end, tail);
            count += 1;
        }
    } else if let Some(&(next_end, next)) = runs.get(last_run + 1) {
        // The run after joins the new voxels if it holds the same.
        if next == middle[count - 1].1 {
            middle[count - 1].0 = next_end;
            last_run += 1;
        }
    }
    // So does the run before, which is done by leaving it out.
    if begins == start && first_run > 0 && runs[first_run - 1].1 == middle[0].1 {
        first_run -= 1;
    }
    runs.splice(first_run..=last_run, middle[..count].iter().copied());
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
            // 32768 does not fit a u16, so a run is stored by its last voxel.
            let end = (at - 1) as u16;
            match runs.last_mut() {
                Some(last) if last.1 == voxel => last.0 = end,
                _ => runs.push((end, voxel)),
            }
        }
        (at as usize == CHUNK_VOXELS).then_some(Chunk {
            store: Store::Runs(runs),
            solid,
            liquid,
        })
    }

    /// A chunk whose voxels are all the same.
    pub(crate) fn filled(voxel: Voxel) -> Chunk {
        let all = CHUNK_VOXELS as u32;
        Chunk {
            store: Store::Runs(vec![((CHUNK_VOXELS - 1) as u16, voxel)]),
            solid: if voxel.is_solid() { all } else { 0 },
            liquid: if voxel.is_liquid() { all } else { 0 },
        }
    }

    fn index(x: i32, y: i32, z: i32) -> usize {
        ((y * CHUNK + z) * CHUNK + x) as usize
    }

    /// The voxel at a place in the chunk, each coordinate from 0 to 31.
    pub fn voxel(&self, x: i32, y: i32, z: i32) -> Voxel {
        let index = Self::index(x, y, z);
        match &self.store {
            Store::Dense(voxels) => voxels[index],
            Store::Runs(runs) => {
                let at = runs.partition_point(|run| usize::from(run.0) < index);
                runs.get(at).map_or(Voxel::EMPTY, |run| run.1)
            }
        }
    }

    /// Copies part of a row along X: the voxels from `x` on, at one `y` and `z`, as
    /// many as `out` holds.
    pub fn row(&self, x: i32, y: i32, z: i32, out: &mut [Voxel]) {
        let start = Self::index(x, y, z);
        match &self.store {
            Store::Dense(voxels) => out.copy_from_slice(&voxels[start..start + out.len()]),
            Store::Runs(runs) => {
                let mut at = runs.partition_point(|run| usize::from(run.0) < start);
                for (offset, slot) in out.iter_mut().enumerate() {
                    while usize::from(runs[at].0) < start + offset {
                        at += 1;
                    }
                    *slot = runs[at].1;
                }
            }
        }
    }

    /// Calls `each` with every voxel, in the chunk's order.
    pub fn for_each(&self, mut each: impl FnMut(i32, i32, i32, Voxel)) {
        let place = |i: i32| (i % CHUNK, i / (CHUNK * CHUNK), (i / CHUNK) % CHUNK);
        match &self.store {
            Store::Dense(voxels) => {
                for (index, &voxel) in voxels.iter().enumerate() {
                    let (x, y, z) = place(index as i32);
                    each(x, y, z, voxel);
                }
            }
            Store::Runs(runs) => {
                let mut index = 0u32;
                for &(end, voxel) in runs {
                    while index <= u32::from(end) {
                        let (x, y, z) = place(index as i32);
                        each(x, y, z, voxel);
                        index += 1;
                    }
                }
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

    /// Whether any voxel's solid is of one of the slots `of` says.
    pub fn holds_any(&self, of: impl Fn(Material) -> bool) -> bool {
        match &self.store {
            Store::Runs(runs) => runs
                .iter()
                .any(|run| run.1.is_solid() && of(run.1.material)),
            Store::Dense(voxels) => voxels.iter().any(|v| v.is_solid() && of(v.material)),
        }
    }

    /// The voxel every voxel is, if they are all the same.
    pub(crate) fn uniform(&self) -> Option<Voxel> {
        match &self.store {
            Store::Runs(runs) => (runs.len() == 1).then(|| runs[0].1),
            Store::Dense(voxels) => {
                let all = CHUNK_VOXELS as u32;
                // Only a chunk whose counts allow it is looked through.
                let may = (self.solid == 0 || self.solid == all)
                    && (self.liquid == 0 || self.liquid == all);
                (may && voxels.iter().all(|v| *v == voxels[0])).then(|| voxels[0])
            }
        }
    }

    /// The chunk's runs: each run's last index and its voxel.
    pub(crate) fn run_ends(&self) -> std::borrow::Cow<'_, [(u16, Voxel)]> {
        match &self.store {
            Store::Runs(runs) => std::borrow::Cow::Borrowed(runs),
            Store::Dense(voxels) => std::borrow::Cow::Owned(pack(voxels)),
        }
    }

    fn is_dense(&self) -> bool {
        matches!(self.store, Store::Dense(_))
    }

    /// Keeps the voxels as runs again.
    fn pack(&mut self) {
        if let Store::Dense(voxels) = &self.store {
            self.store = Store::Runs(pack(voxels));
        }
    }

    /// Every voxel, to write to.
    fn dense(&mut self) -> &mut [Voxel] {
        if let Store::Runs(runs) = &self.store {
            let mut voxels = Vec::with_capacity(CHUNK_VOXELS);
            for &(end, voxel) in runs {
                voxels.resize(usize::from(end) + 1, voxel);
            }
            self.store = Store::Dense(voxels.into_boxed_slice());
        }
        match &mut self.store {
            Store::Dense(voxels) => voxels,
            Store::Runs(_) => unreachable!("the chunk was just unpacked"),
        }
    }

    /// Packs the chunk if runs hold it well.
    fn settle(&mut self) {
        if let Store::Dense(voxels) = &self.store {
            let runs = pack(voxels);
            if runs.len() <= RUN_LIMIT {
                self.store = Store::Runs(runs);
            }
        }
    }

    fn run_count(&self) -> usize {
        match &self.store {
            Store::Runs(runs) => runs.len(),
            Store::Dense(_) => 0,
        }
    }

    /// Writes one voxel of an unpacked chunk, keeping the counts.
    fn put(&mut self, index: usize, voxel: Voxel) {
        let slot = &mut self.dense()[index];
        let old = std::mem::replace(slot, voxel);
        self.solid = self.solid + u32::from(voxel.is_solid()) - u32::from(old.is_solid());
        self.liquid = self.liquid + u32::from(voxel.is_liquid()) - u32::from(old.is_liquid());
    }

    /// Writes part of a row along X, from `x` on, keeping the counts. `old` is what
    /// the voxels hold now.
    fn write_row(&mut self, x: i32, y: i32, z: i32, old: &[Voxel], new: &[Voxel]) {
        for (before, after) in old.iter().zip(new) {
            self.solid = self.solid + u32::from(after.is_solid()) - u32::from(before.is_solid());
            self.liquid =
                self.liquid + u32::from(after.is_liquid()) - u32::from(before.is_liquid());
        }
        let start = Self::index(x, y, z);
        match &mut self.store {
            Store::Dense(voxels) => voxels[start..start + new.len()].copy_from_slice(new),
            Store::Runs(runs) => {
                splice(runs, start, new);
                if runs.len() > RUN_LIMIT {
                    self.dense();
                }
            }
        }
    }
}

/// When a chunk last changed, as the grid's revision at the time. 0 is never.
#[derive(Clone, Copy, Debug, Default)]
struct Stamp {
    /// When the chunk's own voxels changed.
    content: u64,
    /// When a voxel its mesh is made from changed.
    mesh: u64,
}

/// A terrain's voxels. A chunk is named by its place among chunks: chunk `[0, 0, 0]`
/// holds the voxels from the origin to 128 studs along each axis.
///
/// The grid keeps a revision, a number that only grows, and for every chunk the
/// revision at which it last changed. Whatever follows the grid keeps the revision it
/// last saw: it reads [`Grid::revision`], asks what changed since the one it kept, and
/// keeps the new one. Asking costs by how much changed, not by how big the grid is.
#[derive(Clone, Debug)]
pub struct Grid {
    chunks: BTreeMap<[i32; 3], Chunk>,
    stamps: BTreeMap<[i32; 3], Stamp>,
    /// The stamps again, in the order they were made.
    content_log: BTreeSet<(u64, [i32; 3])>,
    mesh_log: BTreeSet<(u64, [i32; 3])>,
    /// The revision writes are stamped with.
    revision: u64,
    /// Whether the revision has been read, so the next write must start a new one.
    seen: Cell<bool>,
    /// The chunks kept unpacked, oldest first. One may be here twice, or gone.
    dense: VecDeque<[i32; 3]>,
    /// The default material each slot is made of; see [`Slots::base`].
    bases: [Material; SLOTS],
}

impl Default for Grid {
    fn default() -> Grid {
        Grid {
            chunks: BTreeMap::new(),
            stamps: BTreeMap::new(),
            content_log: BTreeSet::new(),
            mesh_log: BTreeSet::new(),
            revision: 1,
            seen: Cell::new(false),
            dense: VecDeque::new(),
            bases: Slots::default().bases(),
        }
    }
}

impl PartialEq for Grid {
    /// Two grids are equal when their voxels are.
    fn eq(&self, other: &Grid) -> bool {
        self.chunks == other.chunks
    }
}

impl Eq for Grid {}

fn chunk_of(voxel: [i32; 3]) -> [i32; 3] {
    voxel.map(|v| v.div_euclid(CHUNK))
}

impl Grid {
    /// A grid with no voxels.
    pub fn new() -> Grid {
        Grid::default()
    }

    /// Whether the grid holds nothing.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// The chunks that hold anything, in order.
    pub fn chunks(&self) -> impl Iterator<Item = ([i32; 3], &Chunk)> {
        self.chunks.iter().map(|(at, chunk)| (*at, chunk))
    }

    /// How many chunks hold anything.
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// A chunk, if it holds anything.
    pub fn chunk(&self, at: [i32; 3]) -> Option<&Chunk> {
        self.chunks.get(&at)
    }

    /// The voxel at a place among voxels: voxel `[0, 0, 0]` runs from the origin to 4
    /// studs along each axis.
    pub fn voxel(&self, at: [i32; 3]) -> Voxel {
        self.chunks.get(&chunk_of(at)).map_or(Voxel::EMPTY, |c| {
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

    /// The default material each slot is made of, by slot: as [`Grid::set_bases`]
    /// last gave them.
    pub fn bases(&self) -> &[Material; SLOTS] {
        &self.bases
    }

    /// The default material a voxel of this slot is made of: what a ray finds and how
    /// it collides. See [`Slots::base`].
    pub fn base(&self, material: Material) -> Material {
        self.bases
            .get(usize::from(material.0))
            .copied()
            .unwrap_or(Material::GRASS)
    }

    /// How the surface of each slot is laid: its base's [`Shape`].
    pub fn shapes(&self) -> [Shape; SLOTS] {
        self.bases.map(Material::shape)
    }

    /// Takes the default material each slot is made of, from the terrain's slots. If
    /// that changes how any slot's surface is laid, every chunk's mesh counts as
    /// changed; its voxels do not.
    pub fn set_bases(&mut self, bases: [Material; SLOTS]) {
        let shapes = self.shapes();
        self.bases = bases;
        if self.shapes() == shapes {
            return;
        }
        self.begin();
        let revision = self.revision;
        let all: Vec<[i32; 3]> = self.chunks.keys().copied().collect();
        for chunk in all {
            let low = chunk.map(|c| c * CHUNK - MESH_PAD);
            let high = chunk.map(|c| c * CHUNK + CHUNK - 1 + MESH_PAD);
            for at in chunks_of(low, high) {
                let stamp = self.stamps.entry(at).or_default();
                if stamp.mesh != revision {
                    self.mesh_log.remove(&(stamp.mesh, at));
                    self.mesh_log.insert((revision, at));
                    stamp.mesh = revision;
                }
            }
        }
    }

    /// The default material of the solid nearest a point on the terrain's surface: the
    /// voxel that holds the point if it is solid, or else the solid voxel beside it
    /// whose centre is nearest. Air if none of them is solid.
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
        best.map_or(Material::AIR, |b| self.base(b.1))
    }

    /// Calls `each` with every voxel of a box, from voxel `low` to voxel `high`, both
    /// counted in. The order is not fixed.
    pub fn read(&self, low: [i32; 3], high: [i32; 3], mut each: impl FnMut([i32; 3], Voxel)) {
        let mut row = [Voxel::EMPTY; CHUNK as usize];
        self.for_chunks(low, high, |c, from, to| {
            let chunk = self.chunks.get(&c);
            let width = (to[0] - from[0] + 1) as usize;
            for y in from[1]..=to[1] {
                for z in from[2]..=to[2] {
                    match chunk {
                        Some(chunk) => chunk.row(from[0], y, z, &mut row[..width]),
                        None => row[..width].fill(Voxel::EMPTY),
                    }
                    for (offset, voxel) in row[..width].iter().enumerate() {
                        let x = c[0] * CHUNK + from[0] + offset as i32;
                        each([x, c[1] * CHUNK + y, c[2] * CHUNK + z], *voxel);
                    }
                }
            }
        });
    }

    /// Calls `each` with every chunk a box of voxels touches, and the part of the box
    /// in it, as places in the chunk.
    fn for_chunks(
        &self,
        low: [i32; 3],
        high: [i32; 3],
        mut each: impl FnMut([i32; 3], [i32; 3], [i32; 3]),
    ) {
        for c in chunks_of(low, high) {
            let (from, to) = part(c, low, high);
            each(c, from, to);
        }
    }

    // ----- What changed -----

    /// The grid's revision now. Every change made after this is read has a later one.
    pub fn revision(&self) -> u64 {
        self.seen.set(true);
        self.revision
    }

    /// The chunks whose own voxels changed after a revision, the oldest change first.
    /// A chunk that now holds nothing is among them.
    pub fn changed_since(&self, revision: u64) -> impl Iterator<Item = [i32; 3]> + '_ {
        after(&self.content_log, revision)
    }

    /// The chunks whose mesh changed after a revision, the oldest change first: those
    /// with a changed voxel of their own or near enough their sides. A chunk whose
    /// mesh is now empty is among them. From revision 0 it is every chunk that has
    /// ever had a mesh.
    pub fn meshes_changed_since(&self, revision: u64) -> impl Iterator<Item = [i32; 3]> + '_ {
        after(&self.mesh_log, revision)
    }

    /// Starts a write: its changes get a revision nothing has read yet.
    fn begin(&mut self) {
        if self.seen.get() {
            self.revision += 1;
            self.seen.set(false);
        }
    }

    /// Records that voxels of a chunk changed, somewhere from voxel `low` to voxel
    /// `high` of the grid.
    fn stamp(&mut self, chunk: [i32; 3], low: [i32; 3], high: [i32; 3]) {
        let revision = self.revision;
        let stamp = self.stamps.entry(chunk).or_default();
        if stamp.content != revision {
            self.content_log.remove(&(stamp.content, chunk));
            self.content_log.insert((revision, chunk));
            stamp.content = revision;
        }
        let from = low.map(|v| (v - MESH_PAD).div_euclid(CHUNK));
        let to = high.map(|v| (v + MESH_PAD).div_euclid(CHUNK));
        for x in from[0]..=to[0] {
            for y in from[1]..=to[1] {
                for z in from[2]..=to[2] {
                    let at = [x, y, z];
                    let stamp = self.stamps.entry(at).or_default();
                    if stamp.mesh != revision {
                        self.mesh_log.remove(&(stamp.mesh, at));
                        self.mesh_log.insert((revision, at));
                        stamp.mesh = revision;
                    }
                }
            }
        }
    }

    fn stamp_whole(&mut self, chunk: [i32; 3]) {
        let low = chunk.map(|c| c * CHUNK);
        self.stamp(chunk, low, low.map(|v| v + CHUNK - 1));
    }

    // ----- Writing -----

    /// Sets one voxel.
    pub fn set(&mut self, at: [i32; 3], voxel: Voxel) {
        let voxel = voxel.normalised();
        let c = chunk_of(at);
        // The quick way, for a chunk already being written to.
        if let Some(chunk) = self.chunks.get_mut(&c).filter(|chunk| chunk.is_dense()) {
            let index = Chunk::index(
                at[0].rem_euclid(CHUNK),
                at[1].rem_euclid(CHUNK),
                at[2].rem_euclid(CHUNK),
            );
            if chunk.dense()[index] == voxel {
                return;
            }
            chunk.put(index, voxel);
            if chunk.is_empty() {
                self.chunks.remove(&c);
            }
            self.begin();
            self.stamp(c, at, at);
            return;
        }
        self.edit(at, at, |_, _| voxel);
    }

    /// Sets every voxel of a box, from voxel `low` to voxel `high`, both counted in.
    pub fn fill(&mut self, low: [i32; 3], high: [i32; 3], voxel: Voxel) {
        let voxel = voxel.normalised();
        if (0..3).any(|a| low[a] > high[a]) {
            return;
        }
        self.begin();
        // Emptying needs to look only at chunks that hold something.
        let chunks: Vec<[i32; 3]> = if voxel == Voxel::EMPTY {
            let (from, to) = (chunk_of(low), chunk_of(high));
            let inside = |c: &[i32; 3]| (0..3).all(|a| from[a] <= c[a] && c[a] <= to[a]);
            self.chunks.keys().filter(|c| inside(c)).copied().collect()
        } else {
            chunks_of(low, high).collect()
        };
        for c in chunks {
            let (from, to) = part(c, low, high);
            let whole = from == [0; 3] && to == [CHUNK - 1; 3];
            if !whole {
                self.edit_chunk(c, low, high, &mut |_, _| voxel);
                continue;
            }
            let same = match self.chunks.get(&c) {
                Some(chunk) => chunk.uniform() == Some(voxel),
                None => voxel == Voxel::EMPTY,
            };
            if same {
                continue;
            }
            if voxel == Voxel::EMPTY {
                self.chunks.remove(&c);
            } else {
                self.chunks.insert(c, Chunk::filled(voxel));
            }
            self.stamp_whole(c);
        }
        self.trim();
    }

    /// Changes the voxels of a box, from voxel `low` to voxel `high`, both counted in:
    /// `each` is given every voxel's place and what it holds, and returns what it is
    /// to hold. The order is not fixed. Only chunks it changes count as changed.
    pub fn edit(
        &mut self,
        low: [i32; 3],
        high: [i32; 3],
        mut each: impl FnMut([i32; 3], Voxel) -> Voxel,
    ) {
        if (0..3).any(|a| low[a] > high[a]) {
            return;
        }
        self.begin();
        for c in chunks_of(low, high) {
            self.edit_chunk(c, low, high, &mut each);
        }
        self.trim();
    }

    fn edit_chunk(
        &mut self,
        c: [i32; 3],
        low: [i32; 3],
        high: [i32; 3],
        each: &mut impl FnMut([i32; 3], Voxel) -> Voxel,
    ) {
        let base = c.map(|v| v * CHUNK);
        let (from, to) = part(c, low, high);
        let width = (to[0] - from[0] + 1) as usize;
        let mut chunk = self.chunks.remove(&c);
        let was_dense = chunk.as_ref().is_some_and(Chunk::is_dense);
        // A write of many rows to a chunk of many runs is quicker unpacked.
        let rows = ((to[1] - from[1] + 1) * (to[2] - from[2] + 1)) as usize;
        if let Some(chunk) = chunk.as_mut() {
            if rows * chunk.run_count() > SPLICE_LIMIT {
                chunk.dense();
            }
        }
        let mut old = [Voxel::EMPTY; CHUNK as usize];
        let mut new = [Voxel::EMPTY; CHUNK as usize];
        // The box of voxels that changed, as places in the chunk.
        let mut changed: Option<([i32; 3], [i32; 3])> = None;
        for y in from[1]..=to[1] {
            for z in from[2]..=to[2] {
                match &chunk {
                    Some(chunk) => chunk.row(from[0], y, z, &mut old[..width]),
                    None => old[..width].fill(Voxel::EMPTY),
                }
                // The part of the row that changes.
                let mut span: Option<(usize, usize)> = None;
                for (offset, &before) in old[..width].iter().enumerate() {
                    let x = from[0] + offset as i32;
                    let after = each([base[0] + x, base[1] + y, base[2] + z], before).normalised();
                    new[offset] = after;
                    if after != before {
                        span = Some((span.map_or(offset, |s| s.0), offset));
                    }
                }
                let Some((first, last)) = span else {
                    continue;
                };
                chunk
                    .get_or_insert_with(|| Chunk::filled(Voxel::EMPTY))
                    .write_row(
                        from[0] + first as i32,
                        y,
                        z,
                        &old[first..=last],
                        &new[first..=last],
                    );
                let ends = [
                    [from[0] + first as i32, y, z],
                    [from[0] + last as i32, y, z],
                ];
                let (lowest, highest) = changed.get_or_insert((ends[0], ends[1]));
                for a in 0..3 {
                    lowest[a] = lowest[a].min(ends[0][a]);
                    highest[a] = highest[a].max(ends[1][a]);
                }
            }
        }
        if let Some(mut chunk) = chunk.filter(|chunk| !chunk.is_empty()) {
            if !was_dense {
                chunk.settle();
            }
            if chunk.is_dense() && !was_dense {
                self.dense.push_back(c);
            }
            self.chunks.insert(c, chunk);
        }
        if let Some((lowest, highest)) = changed {
            let global = |p: [i32; 3]| std::array::from_fn(|a| base[a] + p[a]);
            self.stamp(c, global(lowest), global(highest));
        }
    }

    /// A grid of its own that holds what this one does in a box, from voxel `low` to voxel
    /// `high`, both counted in, each voxel in the place it has here. It costs by what the
    /// box holds, not by its size.
    pub fn copy(&self, low: [i32; 3], high: [i32; 3]) -> Grid {
        let mut copied = Grid::new();
        for (at, chunk) in self.chunks_in(low, high) {
            let (from, to) = part(at, low, high);
            if from == [0; 3] && to == [CHUNK - 1; 3] {
                copied.insert(at, chunk.clone());
                continue;
            }
            let base = at.map(|v| v * CHUNK);
            let global = |p: [i32; 3]| std::array::from_fn(|a| base[a] + p[a]);
            copied.edit(global(from), global(to), |place, _| self.voxel(place));
        }
        copied.pack();
        copied
    }

    /// Puts what `copied` holds in a box, from voxel `low` to voxel `high`, into this grid,
    /// with `low` going to `to`. `empties` says whether its empty voxels empty those here;
    /// without, they leave them. What would go further than `reach` voxels from the origin
    /// is left out.
    pub fn paste(
        &mut self,
        copied: &Grid,
        low: [i32; 3],
        high: [i32; 3],
        to: [i32; 3],
        reach: i32,
        empties: bool,
    ) {
        let by: [i32; 3] = std::array::from_fn(|a| to[a] - low[a]);
        let least = |v: [i32; 3]| std::array::from_fn(|a| (v[a] + by[a]).max(-reach));
        let most = |v: [i32; 3]| std::array::from_fn(|a| (v[a] + by[a]).min(reach - 1));
        if empties {
            // The chunks here that nothing is put in: the rest are written below.
            let (from, to): ([i32; 3], [i32; 3]) = (least(low), most(high));
            let held: Vec<[i32; 3]> = self.chunks_in(from, to).map(|(at, _)| at).collect();
            for at in held {
                let (first, last) = part(at, from, to);
                let base = at.map(|v| v * CHUNK);
                let global = |p: [i32; 3]| std::array::from_fn(|a| base[a] + p[a]);
                self.edit(global(first), global(last), |place, _| {
                    copied.voxel(std::array::from_fn(|a| place[a] - by[a]))
                });
            }
        }
        for (at, _) in copied.chunks_in(low, high) {
            let (first, last) = part(at, low, high);
            let base = at.map(|v| v * CHUNK);
            let global = |p: [i32; 3]| std::array::from_fn(|a| base[a] + p[a]);
            self.edit(least(global(first)), most(global(last)), |place, old| {
                let new = copied.voxel(std::array::from_fn(|a| place[a] - by[a]));
                if new == Voxel::EMPTY && !empties {
                    old
                } else {
                    new
                }
            });
        }
    }

    /// The chunks that hold anything of those a box of voxels touches.
    fn chunks_in(&self, low: [i32; 3], high: [i32; 3]) -> impl Iterator<Item = ([i32; 3], &Chunk)> {
        let (from, to) = (chunk_of(low), chunk_of(high));
        self.chunks()
            .filter(move |(at, _)| (0..3).all(|a| from[a] <= at[a] && at[a] <= to[a]))
    }

    /// Empties the grid.
    pub fn clear(&mut self) {
        self.begin();
        let all: Vec<[i32; 3]> = self.chunks.keys().copied().collect();
        self.chunks.clear();
        self.dense.clear();
        for c in all {
            self.stamp_whole(c);
        }
    }

    /// Puts a whole chunk in the grid. One that holds nothing takes the chunk out.
    pub(crate) fn insert(&mut self, at: [i32; 3], chunk: Chunk) {
        let same = match self.chunks.get(&at) {
            Some(old) => *old == chunk,
            None => chunk.is_empty(),
        };
        if same {
            return;
        }
        self.begin();
        if chunk.is_empty() {
            self.chunks.remove(&at);
        } else {
            self.chunks.insert(at, chunk);
        }
        self.stamp_whole(at);
    }

    /// Makes the grid hold what another does. Only chunks that differ count as
    /// changed.
    pub fn assign(&mut self, other: Grid) {
        let gone: Vec<[i32; 3]> = self
            .chunks
            .keys()
            .filter(|at| !other.chunks.contains_key(*at))
            .copied()
            .collect();
        for at in gone {
            self.insert(at, Chunk::filled(Voxel::EMPTY));
        }
        for (at, chunk) in other.chunks {
            self.insert(at, chunk);
        }
    }

    /// Packs every chunk that was unpacked for writing, which frees most of what
    /// they hold.
    pub fn pack(&mut self) {
        for chunk in self.chunks.values_mut() {
            chunk.pack();
        }
        self.dense.clear();
    }

    /// Packs the chunks written to longest ago, once too many are unpacked.
    fn trim(&mut self) {
        while self.dense.len() > DENSE_LIMIT {
            if let Some(chunk) = self.dense.pop_front().and_then(|c| self.chunks.get_mut(&c)) {
                chunk.settle();
            }
        }
    }
}

/// The chunks a box of voxels touches.
fn chunks_of(low: [i32; 3], high: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    let (from, to) = (chunk_of(low), chunk_of(high));
    (from[0]..=to[0]).flat_map(move |x| {
        (from[1]..=to[1]).flat_map(move |y| (from[2]..=to[2]).map(move |z| [x, y, z]))
    })
}

/// The part of a box of voxels that is in a chunk, as places in the chunk.
fn part(chunk: [i32; 3], low: [i32; 3], high: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    (
        std::array::from_fn(|a| (low[a] - chunk[a] * CHUNK).max(0)),
        std::array::from_fn(|a| (high[a] - chunk[a] * CHUNK).min(CHUNK - 1)),
    )
}

fn after(log: &BTreeSet<(u64, [i32; 3])>, revision: u64) -> impl Iterator<Item = [i32; 3]> + '_ {
    let from = (revision.saturating_add(1), [i32::MIN; 3]);
    log.range(from..).map(|entry| entry.1)
}
