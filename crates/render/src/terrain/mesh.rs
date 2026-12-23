//! The surface of a terrain, already meshed, in chunks.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::terrain::TERRAIN_MATERIALS;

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

/// A triangle whose corners are of several materials.
#[cfg(test)]
pub(crate) fn one_triangle() -> TerrainTriangles {
    TerrainTriangles {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 3.0]],
        normals: vec![[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        ups: Vec::new(),
        materials: vec![0, 3, 200],
        indices: vec![0, 1, 2],
        triangle_materials: vec![16],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bounds_hold_every_corner() {
        assert_eq!(
            one_triangle().bounds(),
            Some(([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]))
        );
        assert_eq!(TerrainTriangles::default().bounds(), None);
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
}
