//! Terrain too far off to be streamed to a client: each chunk in a few bytes, enough
//! to draw it from afar.
//!
//! A server that streams its terrain sends each client the voxels near its focus, and
//! of every chunk the *gist*: its voxels eight times as wide, 64 in all, which is what
//! [`Mesher::mesh_coarse`](crate::Mesher::mesh_coarse) at [`FAR_LEVEL`] draws a chunk
//! from. A client keeps the gists in a [`Far`], apart from the voxels it has been
//! streamed, so nothing collides with them and no script reads them, and draws a chunk
//! from its gist while it has no voxels for it.

use crate::grid::{Chunk, Grid, Voxel, CHUNK};
use crate::{DecodeError, Material};

/// The level of detail a chunk is drawn in from its gist: voxels 8 times as wide.
pub const FAR_LEVEL: u8 = 3;

/// The first byte of gists, where a stored grid has its version. No version of a stored
/// grid is this.
pub const FAR_BYTE: u8 = 0xFA;

/// How many voxels wide a wide voxel is, and how many there are along a chunk.
const WIDE: i32 = 1 << FAR_LEVEL;
const ACROSS: i32 = CHUNK / WIDE;
const ALL: usize = (ACROSS * ACROSS * ACROSS) as usize;

/// How far from the origin a gist's chunk may be, in chunks: past Studio's
/// `MaxExtents`, and near enough that its voxels' places are whole numbers of 32 bits.
const MOST: u32 = 1 << 20;

/// The bytes of a wide voxel in a run: how many alike, its slot, its solid, its water.
const RUN: usize = 4;

/// A chunk's gist as bytes: its place, three 32-bit little-endian integers, then its
/// wide voxels as runs, bottom to top, then along Z, then along X.
pub fn gist(grid: &Grid, at: [i32; 3]) -> Vec<u8> {
    let mut out: Vec<u8> = at.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut runs: Vec<(u8, Voxel)> = Vec::new();
    for voxel in wide_voxels(grid.chunk(at)) {
        match runs.last_mut() {
            Some(last) if last.1 == voxel => last.0 += 1,
            _ => runs.push((1, voxel)),
        }
    }
    for (count, voxel) in runs {
        out.extend([count, voxel.material.0, voxel.solid, voxel.liquid]);
    }
    out
}

/// A chunk's wide voxels: each the mean of the voxels it stands for, and the material
/// of the fullest, the highest of those alike.
fn wide_voxels(chunk: Option<&Chunk>) -> [Voxel; ALL] {
    let Some(chunk) = chunk else {
        return [Voxel::EMPTY; ALL];
    };
    if let Some(voxel) = chunk.uniform() {
        return [voxel; ALL];
    }
    let mut sums = [(0u32, 0u32); ALL];
    let mut fullest = [(0u8, Material::AIR); ALL];
    chunk.for_each(|x, y, z, voxel| {
        let at = (((y / WIDE) * ACROSS + z / WIDE) * ACROSS + x / WIDE) as usize;
        sums[at].0 += u32::from(voxel.solid);
        sums[at].1 += u32::from(voxel.liquid);
        if voxel.is_solid() && voxel.solid >= fullest[at].0 {
            fullest[at] = (voxel.solid, voxel.material);
        }
    });
    let each = (WIDE * WIDE * WIDE) as u32;
    // Rounded, but never to nothing: a little of something is still there.
    let mean = |sum: u32| ((sum + each / 2) / each).max(u32::from(sum > 0)) as u8;
    std::array::from_fn(|at| {
        Voxel {
            material: fullest[at].1,
            solid: mean(sums[at].0),
            liquid: mean(sums[at].1),
        }
        .normalised()
    })
}

/// The gists a client was sent, as a grid whose voxels are alike in cubes of 8 a side.
#[derive(Debug, Default)]
pub struct Far {
    grid: Grid,
}

impl Far {
    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.grid.is_empty()
    }

    /// Whether there is one for a chunk that holds anything.
    pub fn has(&self, at: [i32; 3]) -> bool {
        self.grid.chunk(at).is_some()
    }

    /// Takes in gists, as [`message`] lays them out: each in place of the one there was
    /// for its chunk. Nothing changes if the bytes cannot be read.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<(), DecodeError> {
        let short = || DecodeError::Truncated;
        let (&[mark, anew], mut rest) = bytes.split_first_chunk::<2>().ok_or_else(short)?;
        if mark != FAR_BYTE {
            return Err(DecodeError::Version(mark));
        }
        if anew > 1 {
            return Err(DecodeError::Version(anew));
        }
        let mut read = Vec::new();
        while !rest.is_empty() {
            let mut at = [0; 3];
            for axis in &mut at {
                let (four, after) = rest.split_first_chunk::<4>().ok_or_else(short)?;
                *axis = i32::from_le_bytes(*four);
                if axis.unsigned_abs() > MOST {
                    return Err(DecodeError::OutOfRange);
                }
                rest = after;
            }
            let mut wide = Vec::with_capacity(ALL);
            while wide.len() < ALL {
                let (run, after) = rest.split_first_chunk::<RUN>().ok_or_else(short)?;
                rest = after;
                let [count, slot, solid, liquid] = *run;
                if count == 0 || wide.len() + usize::from(count) > ALL || slot > 63 {
                    return Err(DecodeError::Overrun);
                }
                let voxel = Voxel {
                    material: Material(slot),
                    solid,
                    liquid,
                };
                wide.resize(wide.len() + usize::from(count), voxel.normalised());
            }
            read.push((at, widened(&wide).ok_or(DecodeError::Overrun)?));
        }
        if anew == 1 {
            self.grid.clear();
        }
        for (at, chunk) in read {
            self.grid.insert(at, chunk);
        }
        Ok(())
    }
}

/// A chunk of voxels alike in cubes, from its wide voxels.
fn widened(wide: &[Voxel]) -> Option<Chunk> {
    Chunk::from_runs((0..CHUNK).flat_map(|y| {
        (0..CHUNK).flat_map(move |z| {
            (0..ACROSS).map(move |x| {
                let at = ((y / WIDE) * ACROSS + z / WIDE) * ACROSS + x;
                (wide[at as usize], WIDE as u32)
            })
        })
    }))
}

/// Gists put together as [`Far::apply`] reads them. With `anew` the client lets go of
/// those it had first, as when the terrain is another one.
pub fn message<'a>(anew: bool, gists: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = vec![FAR_BYTE, u8::from(anew)];
    for gist in gists {
        out.extend_from_slice(gist);
    }
    out
}

/// The voxels a client draws: those it holds, and the gists of the chunks it does not.
///
/// It is a grid of its own, kept up with both, only while there are gists: with none
/// the client's own grid is drawn as it is.
#[derive(Debug, Default)]
pub struct Drawn {
    both: Option<Both>,
}

#[derive(Debug)]
struct Both {
    grid: Grid,
    /// The revisions of the voxels and of the gists it was last brought up to.
    held: u64,
    far: u64,
}

impl Drawn {
    /// The grid to draw, as of the last [`follow`](Self::follow).
    pub fn grid<'a>(&'a self, held: &'a Grid) -> &'a Grid {
        self.both.as_ref().map_or(held, |both| &both.grid)
    }

    /// The grid to draw, brought up to date, and whether it is another grid than the
    /// last time, whose revisions say nothing of this one's.
    pub fn follow<'a>(&'a mut self, held: &'a Grid, far: &Far) -> (&'a Grid, bool) {
        if far.is_empty() {
            let was = self.both.take().is_some();
            return (held, was);
        }
        let new = self.both.is_none();
        let both = self.both.get_or_insert_with(|| Both {
            grid: Grid::new(),
            held: 0,
            far: 0,
        });
        both.grid.set_bases(*held.bases());
        let (held_now, far_now) = (held.revision(), far.grid.revision());
        let changed = held.changed_since(both.held);
        for at in changed.chain(far.grid.changed_since(both.far)) {
            let chunk = held.chunk(at).or_else(|| far.grid.chunk(at));
            let chunk = chunk.cloned();
            both.grid
                .insert(at, chunk.unwrap_or_else(|| Chunk::filled(Voxel::EMPTY)));
        }
        both.held = held_now;
        both.far = far_now;
        (&both.grid, new)
    }

    /// Whether a chunk's mesh holds ground known only by its gist: the chunk is not
    /// held, and it or one its mesh reaches after it is drawn from one.
    pub fn is_far(&self, held: &Grid, at: [i32; 3]) -> bool {
        let Some(both) = &self.both else {
            return false;
        };
        let from_gist = |at: [i32; 3]| both.grid.chunk(at).is_some() && held.chunk(at).is_none();
        held.chunk(at).is_none()
            && (0..8)
                .any(|i| from_gist([at[0] + (i & 1), at[1] + ((i >> 1) & 1), at[2] + (i >> 2)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mesher;

    /// Rolling ground of rock over sand, with a pond.
    fn ground() -> Grid {
        let mut grid = Grid::new();
        grid.edit([-64, -40, -64], [95, 40, 95], |at, _| {
            let hill = 12.0 * ((at[0] as f32) * 0.07).sin() + 9.0 * ((at[2] as f32) * 0.05).cos();
            let full = (hill - at[1] as f32).clamp(0.0, 1.0);
            Voxel {
                material: if at[1] > 4 {
                    Material::GRASS
                } else {
                    Material(6)
                },
                solid: (full * 255.0) as u8,
                liquid: if at[1] < -6 && full < 1.0 { 255 } else { 0 },
            }
            .normalised()
        });
        grid
    }

    fn all(grid: &Grid) -> Vec<u8> {
        let gists: Vec<_> = grid.chunks().map(|(at, _)| gist(grid, at)).collect();
        message(true, gists.iter().map(Vec::as_slice))
    }

    #[test]
    fn a_chunk_drawn_from_its_gist_is_as_it_is_drawn_far_off_from_its_voxels() {
        let grid = ground();
        let mut far = Far::default();
        far.apply(&all(&grid)).unwrap();
        let mut mesher = Mesher::new();
        let mut corners = 0;
        for (at, _) in grid.chunks() {
            let whole = mesher.mesh_coarse(&grid, at, FAR_LEVEL);
            let from_gist = mesher.mesh_coarse(&far.grid, at, FAR_LEVEL);
            for (a, b) in [
                (whole.solid, from_gist.solid),
                (whole.water, from_gist.water),
            ] {
                assert_eq!(a.materials, b.materials, "{at:?}");
                // A face may be cut the other way where its diagonals are nearly alike.
                assert_eq!(a.indices.len(), b.indices.len(), "{at:?}");
                for (p, q) in a.positions.iter().zip(&b.positions) {
                    assert!((0..3).all(|i| (p[i] - q[i]).abs() < 0.2), "{p:?} {q:?}");
                }
                corners += a.positions.len();
            }
        }
        assert!(corners > 500, "{corners}");
    }

    #[test]
    fn a_gist_is_a_small_share_of_its_chunk() {
        let grid = ground();
        let whole = grid.encode().len();
        let far = all(&grid).len();
        assert!(far * 20 < whole, "{far} bytes of {whole}");
        let mut flat = Grid::new();
        flat.fill([0, 0, 0], [31, 11, 31], Voxel::full(Material::GRASS));
        assert_eq!(gist(&flat, [0, 0, 0]).len(), 12 + 3 * RUN);
    }

    #[test]
    fn what_is_held_is_drawn_and_the_rest_from_its_gist() {
        let grid = ground();
        let mut far = Far::default();
        let mut held = Grid::new();
        let mut drawn = Drawn::default();
        let near = [0, 0, 0];
        held.apply(&grid.encode_chunks([near])).unwrap();
        // With no gists the client's own grid is drawn.
        let (seen, new) = drawn.follow(&held, &far);
        assert!(std::ptr::eq(seen, &held) && !new);
        far.apply(&all(&grid)).unwrap();
        let (seen, new) = drawn.follow(&held, &far);
        assert!(new);
        assert_eq!(seen.chunk(near), grid.chunk(near));
        assert_eq!(seen.chunk_count(), grid.chunk_count());
        let revision = seen.revision();
        assert!(!drawn.is_far(&held, near));
        assert!(drawn.is_far(&held, [1, 0, 0]));
        // Another chunk comes, and the first goes again.
        held.apply(&grid.encode_chunks([[1, 0, 0]])).unwrap();
        held.apply(&Grid::new().encode_chunks([near])).unwrap();
        let (seen, new) = drawn.follow(&held, &far);
        assert!(!new);
        let changed: Vec<_> = seen.changed_since(revision).collect();
        assert_eq!(changed.len(), 2, "{changed:?}");
        assert_eq!(seen.chunk([1, 0, 0]), grid.chunk([1, 0, 0]));
        assert_eq!(seen.chunk(near), far.grid.chunk(near));
        // A gist of nothing takes the chunk away, and starting anew all of them.
        let gone = gist(&Grid::new(), near);
        far.apply(&message(false, [&gone[..]])).unwrap();
        assert!(!far.has(near) && far.has([0, 0, 1]));
        assert!(drawn.follow(&held, &far).0.chunk(near).is_none());
        far.apply(&message(true, [])).unwrap();
        assert!(far.is_empty());
        let (seen, new) = drawn.follow(&held, &far);
        assert!(new && std::ptr::eq(seen, &held));
    }

    #[test]
    fn bytes_that_do_not_read_change_nothing() {
        let grid = ground();
        let mut far = Far::default();
        let good = all(&grid);
        far.apply(&good).unwrap();
        let kept = far.grid.chunk_count();
        for bad in [
            &[][..],
            &[FAR_BYTE],
            &[1, 5],
            &[FAR_BYTE, 2],
            &good[..good.len() - 1],
            &[
                FAR_BYTE, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 65, 2, 255, 0,
            ],
            &[
                FAR_BYTE, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 255, 0,
            ],
        ] {
            assert!(far.apply(bad).is_err(), "{bad:?}");
            assert_eq!(far.grid.chunk_count(), kept);
        }
    }
}
