//! The terrain's water, read from the live grid's liquid occupancy: where a ray meets
//! it, how much of an upright span is under it, and where its surface is.
//!
//! A voxel holding water fills a box about its centre. Towards a neighbour that also
//! holds water the box reaches the voxel's face; towards one with none it reaches half
//! the voxel's width times the occupancy, so full water stops at its voxel's faces.
//! That is the water [mesh](placewright_terrain::Mesher) less its rounded edges.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_terrain::{Chunk, Grid, Live, CHUNK, CHUNK_STUDS, VOXEL_STUDS};

/// The chunks that hold water, kept from the grid's change record.
#[derive(Debug, Default)]
pub(crate) struct WaterChunks {
    chunks: BTreeSet<[i32; 3]>,
    /// The lowest and highest chunk along each axis, if there are any.
    bounds: Option<([i32; 3], [i32; 3])>,
}

impl WaterChunks {
    /// Whether no chunk holds water.
    pub(crate) fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// How many chunks hold water.
    pub(crate) fn len(&self) -> usize {
        self.chunks.len()
    }

    pub(crate) fn contains(&self, chunk: [i32; 3]) -> bool {
        self.chunks.contains(&chunk)
    }

    pub(crate) fn clear(&mut self) {
        self.chunks.clear();
        self.bounds = None;
    }

    /// Takes in a chunk whose voxels changed. True if it held water or holds it now.
    pub(crate) fn update(&mut self, grid: &Grid, chunk: [i32; 3]) -> bool {
        let has = grid.chunk(chunk).is_some_and(|c| c.liquid_voxels() > 0);
        let had = if has {
            !self.chunks.insert(chunk)
        } else {
            self.chunks.remove(&chunk)
        };
        had || has
    }

    /// Works the bounds out again, after updates.
    pub(crate) fn rebound(&mut self) {
        self.bounds = None;
        for &chunk in &self.chunks {
            let (low, high) = self.bounds.get_or_insert((chunk, chunk));
            for axis in 0..3 {
                low[axis] = low[axis].min(chunk[axis]);
                high[axis] = high[axis].max(chunk[axis]);
            }
        }
    }

    /// Whether any chunk from `low` to `high`, both counted in, holds water.
    pub(crate) fn any_in(&self, low: [i32; 3], high: [i32; 3]) -> bool {
        let Some((least, most)) = self.bounds else {
            return false;
        };
        if (0..3).any(|axis| high[axis] < least[axis] || low[axis] > most[axis]) {
            return false;
        }
        for x in low[0].max(least[0])..=high[0].min(most[0]) {
            for y in low[1].max(least[1])..=high[1].min(most[1]) {
                for z in low[2].max(least[2])..=high[2].min(most[2]) {
                    if self.chunks.contains(&[x, y, z]) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// The chunk that holds a voxel.
pub(crate) fn chunk_of(voxel: [i32; 3]) -> [i32; 3] {
    voxel.map(|v| v.div_euclid(CHUNK))
}

/// The voxel that holds a point.
fn voxel_of(point: [f32; 3]) -> [i32; 3] {
    point.map(|v| (v / VOXEL_STUDS).floor() as i32)
}

/// Reads voxels' water, keeping the last chunk it looked up.
struct Reader<'a> {
    grid: &'a Grid,
    last: Option<([i32; 3], Option<&'a Chunk>)>,
    /// How many voxels have been read.
    reads: u64,
}

impl<'a> Reader<'a> {
    fn new(grid: &'a Grid) -> Self {
        Reader {
            grid,
            last: None,
            reads: 0,
        }
    }

    /// The water in a voxel, in 255ths.
    fn liquid(&mut self, at: [i32; 3]) -> u8 {
        let chunk_at = chunk_of(at);
        let chunk = match self.last {
            Some((kept, chunk)) if kept == chunk_at => chunk,
            _ => {
                let chunk = self
                    .grid
                    .chunk(chunk_at)
                    .filter(|chunk| chunk.liquid_voxels() > 0);
                self.last = Some((chunk_at, chunk));
                chunk
            }
        };
        let Some(chunk) = chunk else {
            return 0;
        };
        self.reads += 1;
        let [x, y, z] = at.map(|v| v.rem_euclid(CHUNK));
        chunk.voxel(x, y, z).liquid
    }

    /// The box the water of a voxel fills, as its low and high corners, if it holds
    /// any.
    fn water_box(&mut self, at: [i32; 3]) -> Option<([f32; 3], [f32; 3])> {
        let here = self.liquid(at);
        if here == 0 {
            return None;
        }
        let reach = half_reach(here);
        let mut low = [0.0; 3];
        let mut high = [0.0; 3];
        for axis in 0..3 {
            let mut step = at;
            let face = at[axis] as f32 * VOXEL_STUDS;
            let centre = face + VOXEL_STUDS / 2.0;
            step[axis] = at[axis] - 1;
            low[axis] = if self.liquid(step) > 0 {
                face
            } else {
                centre - reach
            };
            step[axis] = at[axis] + 1;
            high[axis] = if self.liquid(step) > 0 {
                face + VOXEL_STUDS
            } else {
                centre + reach
            };
        }
        Some((low, high))
    }
}

/// How far water of that occupancy reaches from its voxel's centre towards a voxel
/// with none: half the voxel's width when full.
fn half_reach(liquid: u8) -> f32 {
    VOXEL_STUDS / 2.0 * f32::from(liquid) / 255.0
}

/// The span along Y the water of voxel `j` of a column fills, from the water in it and
/// in the voxels below and above.
fn span(j: i32, below: u8, here: u8, above: u8) -> (f32, f32) {
    let face = j as f32 * VOXEL_STUDS;
    let centre = face + VOXEL_STUDS / 2.0;
    let reach = half_reach(here);
    let low = if below > 0 { face } else { centre - reach };
    let high = if above > 0 {
        face + VOXEL_STUDS
    } else {
        centre + reach
    };
    (low, high)
}

/// How much of the upright span from `low` to `high` at `x`, `z` is in water, from 0
/// to 1, and how many voxels were read to tell.
pub(crate) fn wet_fraction(grid: &Grid, x: f32, z: f32, low: f32, high: f32) -> (f32, u64) {
    let mut reader = Reader::new(grid);
    let (i, k) = (
        (x / VOXEL_STUDS).floor() as i32,
        (z / VOXEL_STUDS).floor() as i32,
    );
    let (j0, j1) = (
        (low / VOXEL_STUDS).floor() as i32,
        (high / VOXEL_STUDS).floor() as i32,
    );
    let mut below = reader.liquid([i, j0 - 1, k]);
    let mut here = reader.liquid([i, j0, k]);
    let mut wet = 0.0;
    let mut point = None;
    for j in j0..=j1 {
        let above = reader.liquid([i, j + 1, k]);
        if here > 0 {
            let (bottom, top) = span(j, below, here, above);
            if high - low <= f32::EPSILON {
                point = Some(bottom <= low && low <= top);
            }
            wet += (top.min(high) - bottom.max(low)).max(0.0);
        }
        below = here;
        here = above;
    }
    let fraction = match point {
        Some(inside) => f32::from(u8::from(inside)),
        None if high > low => (wet / (high - low)).clamp(0.0, 1.0),
        None => 0.0,
    };
    (fraction, reader.reads)
}

/// The height of the water's surface over a point in water, or nothing for a point
/// that is not. Looks at most `most` voxels up.
pub(crate) fn surface_over(grid: &Grid, point: [f32; 3], most: i32) -> Option<f32> {
    let mut reader = Reader::new(grid);
    let [i, j, k] = voxel_of(point);
    let mut below = reader.liquid([i, j - 1, k]);
    let mut here = reader.liquid([i, j, k]);
    if here == 0 {
        return None;
    }
    let mut above = reader.liquid([i, j + 1, k]);
    let (bottom, top) = span(j, below, here, above);
    if point[1] < bottom || point[1] > top {
        return None;
    }
    let mut j = j;
    while above > 0 && j < point_voxel(point[1]) + most {
        j += 1;
        below = here;
        here = above;
        above = reader.liquid([i, j + 1, k]);
    }
    Some(span(j, below, here, above).1)
}

fn point_voxel(y: f32) -> i32 {
    (y / VOXEL_STUDS).floor() as i32
}

/// Where a ray first enters water, within `reach` studs: the distance and the water's
/// outward direction there. `direction` is of length 1. A ray that starts in water
/// meets it only where it enters it again.
pub(crate) fn cast(
    grid: &Grid,
    chunks: &WaterChunks,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Option<(f32, [f32; 3])> {
    let (least, most) = chunks.bounds?;
    let low = least.map(|c| c as f32 * CHUNK_STUDS);
    let high = most.map(|c| (c + 1) as f32 * CHUNK_STUDS);
    let (start, end, _) = slab(origin, direction, low, high)?;
    let start = start.max(0.0);
    let end = end.min(reach);
    if start > end {
        return None;
    }
    let mut reader = Reader::new(grid);
    let at = |t: f32| [0, 1, 2].map(|axis| origin[axis] + direction[axis] * t);
    // Whether the ray is in water where it now is.
    let mut wet = start == 0.0
        && reader
            .water_box(voxel_of(origin))
            .is_some_and(|(low, high)| (0..3).all(|a| low[a] <= origin[a] && origin[a] <= high[a]));
    let mut t = start;
    while t <= end {
        let nudge = (t.abs() * 1e-6).max(1e-4);
        let voxel = voxel_of(at(t + nudge));
        let chunk = chunk_of(voxel);
        if !chunks.contains(chunk) {
            // A chunk with no water is crossed at once.
            let corner = chunk.map(|c| c as f32 * CHUNK_STUDS);
            t = exit(origin, direction, corner, CHUNK_STUDS).max(t + nudge);
            wet = false;
            continue;
        }
        let corner = voxel.map(|v| v as f32 * VOXEL_STUDS);
        let leave = exit(origin, direction, corner, VOXEL_STUDS).max(t + nudge);
        match reader
            .water_box(voxel)
            .and_then(|(low, high)| slab(origin, direction, low, high))
        {
            Some((enter, out, axis)) if out >= t - nudge && enter <= leave + nudge => {
                let entering = !wet || enter > t + nudge;
                if entering && enter >= 0.0 {
                    if enter > reach {
                        return None;
                    }
                    let mut normal = [0.0; 3];
                    normal[axis] = -direction[axis].signum();
                    return Some((enter.max(t), normal));
                }
                wet = out >= leave - nudge;
            }
            _ => wet = false,
        }
        t = leave;
    }
    None
}

/// Where a ray enters and leaves a box, and the axis of the face it enters by.
fn slab(
    origin: [f32; 3],
    direction: [f32; 3],
    low: [f32; 3],
    high: [f32; 3],
) -> Option<(f32, f32, usize)> {
    let (mut enter, mut leave, mut axis) = (f32::NEG_INFINITY, f32::INFINITY, 0);
    for a in 0..3 {
        if direction[a] == 0.0 {
            if origin[a] < low[a] || origin[a] > high[a] {
                return None;
            }
            continue;
        }
        let (mut near, mut far) = (
            (low[a] - origin[a]) / direction[a],
            (high[a] - origin[a]) / direction[a],
        );
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        if near > enter {
            enter = near;
            axis = a;
        }
        leave = leave.min(far);
    }
    (enter <= leave).then_some((enter, leave, axis))
}

/// How far along a ray it leaves the cube of side `side` whose low corner is
/// `corner`.
fn exit(origin: [f32; 3], direction: [f32; 3], corner: [f32; 3], side: f32) -> f32 {
    let mut leave = f32::INFINITY;
    for a in 0..3 {
        if direction[a] > 0.0 {
            leave = leave.min((corner[a] + side - origin[a]) / direction[a]);
        } else if direction[a] < 0.0 {
            leave = leave.min((corner[a] - origin[a]) / direction[a]);
        }
    }
    leave
}

/// What a host asks of the terrain's water: where its surface is. Cheap to clone,
/// and holds no borrow of the world. It reads the terrain's live voxels, so it sees a
/// write at once.
#[derive(Clone, Debug)]
pub struct TerrainWater {
    live: Rc<RefCell<Live>>,
}

impl TerrainWater {
    pub(crate) fn new(live: Rc<RefCell<Live>>) -> Self {
        TerrainWater { live }
    }

    /// The height of the water's surface over a point in water, looking at most 64
    /// voxels up; nothing for a point not in water or while the voxels are being
    /// written.
    pub fn surface_over(&self, point: [f32; 3]) -> Option<f32> {
        if !point.iter().all(|n| n.is_finite()) {
            return None;
        }
        surface_over(self.live.try_borrow().ok()?.grid(), point, 64)
    }

    /// How much of the upright span from `low` to `high` over `x`, `z` is in water,
    /// from 0 to 1.
    pub fn wet_fraction(&self, x: f32, z: f32, low: f32, high: f32) -> f32 {
        if ![x, z, low, high].iter().all(|n| n.is_finite()) || high < low {
            return 0.0;
        }
        self.live
            .try_borrow()
            .map_or(0.0, |live| wet_fraction(live.grid(), x, z, low, high).0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_terrain::{Material, Voxel};

    fn water(liquid: u8) -> Voxel {
        Voxel {
            material: Material::AIR,
            solid: 0,
            liquid,
        }
    }

    /// A pool of full water 3 voxels deep over voxels 0 to 3 along X and Z: its top is
    /// at 12.
    fn pool() -> (Grid, WaterChunks) {
        let mut grid = Grid::new();
        grid.fill([0, 0, 0], [3, 2, 3], water(255));
        let mut chunks = WaterChunks::default();
        for chunk in grid.changed_since(0).collect::<Vec<_>>() {
            chunks.update(&grid, chunk);
        }
        chunks.rebound();
        (grid, chunks)
    }

    #[test]
    fn a_ray_down_meets_the_top_and_one_in_water_passes_out() {
        let (grid, chunks) = pool();
        let (distance, normal) =
            cast(&grid, &chunks, [6.0, 40.0, 6.0], [0.0, -1.0, 0.0], 100.0).unwrap();
        assert!((distance - 28.0).abs() < 1e-3, "{distance}");
        assert_eq!(normal, [0.0, 1.0, 0.0]);
        // Too short to reach it.
        assert!(cast(&grid, &chunks, [6.0, 40.0, 6.0], [0.0, -1.0, 0.0], 27.0).is_none());
        // From inside, up and out: nothing.
        assert!(cast(&grid, &chunks, [6.0, 6.0, 6.0], [0.0, 1.0, 0.0], 100.0).is_none());
        // From the side, slanting.
        let d = [1.0f32, 0.0, 0.0];
        let (distance, normal) = cast(&grid, &chunks, [-10.0, 5.0, 7.0], d, 100.0).unwrap();
        assert!((distance - 10.0).abs() < 1e-3);
        assert_eq!(normal, [-1.0, 0.0, 0.0]);
    }

    #[test]
    fn half_full_water_on_top_reaches_half_as_far() {
        let (mut grid, _) = pool();
        grid.fill([0, 3, 0], [3, 3, 3], water(128));
        let surface = surface_over(&grid, [6.0, 2.0, 6.0], 64).unwrap();
        // The voxel's centre is at 14; half full reaches about a stud above it.
        assert!(
            (surface - (14.0 + 2.0 * 128.0 / 255.0)).abs() < 1e-4,
            "{surface}"
        );
        assert!(surface_over(&grid, [6.0, 20.0, 6.0], 64).is_none());
        let (fraction, _) = wet_fraction(&grid, 6.0, 6.0, 10.0, 18.0);
        assert!(
            (fraction - (surface - 10.0) / 8.0).abs() < 1e-4,
            "{fraction}"
        );
    }
}
