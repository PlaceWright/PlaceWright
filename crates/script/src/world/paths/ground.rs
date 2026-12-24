//! The terrain as the search for ways takes it: the triangles of its ground and of the
//! surface of its water, by the tiles they are over.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId};
use placewright_path::{Builder, TILE};
use placewright_terrain::{Live, Mesh, Mesher, CHUNK_STUDS, VOXEL_STUDS};

/// The most chunks whose triangles are kept.
const MOST_CHUNKS: usize = 96;

/// What meshing a chunk costs, as the builder counts work.
const CHUNK_WORK: u32 = 8000;

/// How many tiles a chunk has along a side.
const TILES: i32 = CHUNK_STUDS as i32 / TILE;

type Triangle = [[f32; 3]; 3];

/// A chunk's triangles by tile: those of the ground with their material, and the
/// water's.
#[derive(Default)]
struct Chunk {
    ground: HashMap<[i32; 2], Vec<(Triangle, &'static str)>>,
    water: HashMap<[i32; 2], Vec<Triangle>>,
}

/// The terrain that is followed.
struct Followed {
    id: InstanceId,
    live: Rc<RefCell<Live>>,
    revision: u64,
}

#[derive(Default)]
pub(super) struct Ground {
    followed: Option<Followed>,
    /// The chunks that may have ground or water, by where they are seen from above.
    stacks: HashMap<[i32; 2], BTreeSet<i32>>,
    chunks: HashMap<[i32; 3], Rc<Chunk>>,
    /// The chunks kept, the oldest first.
    order: VecDeque<[i32; 3]>,
    mesher: Option<Mesher>,
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = Triangle> + '_ {
    let corners = mesh.indices.chunks_exact(3);
    corners.map(|corners| [0, 1, 2].map(|n| mesh.positions[corners[n] as usize]))
}

/// Calls `each` with every tile a triangle reaches into.
fn tiles(triangle: &Triangle, mut each: impl FnMut([i32; 2])) {
    let ends = [0, 2].map(|axis| {
        let all = triangle.map(|corner| corner[axis]);
        let low = all[0].min(all[1]).min(all[2]);
        let high = all[0].max(all[1]).max(all[2]);
        [low, high].map(|n| (n / TILE as f32).floor() as i32)
    });
    for z in ends[1][0]..=ends[1][1] {
        for x in ends[0][0]..=ends[0][1] {
            each([x, z]);
        }
    }
}

impl Ground {
    /// Reads what changed of the terrain, and calls `changed` with the two corners along
    /// the ground of each place where it did.
    pub(super) fn refresh(
        &mut self,
        model: &DataModel,
        mut changed: impl FnMut([f32; 2], [f32; 2]),
    ) {
        let terrain = model.service("Workspace").and_then(|workspace| {
            let found = model.find_first_child_of_class(workspace, "Terrain");
            found.ok().flatten()
        });
        let live = terrain.and_then(|id| Some((id, model.attached::<RefCell<Live>>(id).ok()?)));
        let same = match (&live, &self.followed) {
            (Some((id, live)), Some(last)) => last.id == *id && Rc::ptr_eq(live, &last.live),
            (None, None) => return,
            _ => false,
        };
        if !same {
            for stack in self.stacks.keys() {
                let (low, high) = around(*stack);
                changed(low, high);
            }
            *self = Ground::default();
            let Some((id, live)) = live else {
                return;
            };
            self.followed = Some(Followed {
                id,
                live,
                revision: 0,
            });
        }
        let Some(followed) = &mut self.followed else {
            return;
        };
        if let Some(bytes) = model.read(followed.id).bytes("SmoothGrid") {
            if let Ok(mut live) = followed.live.try_borrow_mut() {
                live.sync(&bytes);
            }
        }
        let Ok(live) = followed.live.try_borrow() else {
            return;
        };
        let grid = live.grid();
        let now = grid.revision();
        if now == followed.revision {
            return;
        }
        let mut stacks = BTreeSet::new();
        for chunk in grid.meshes_changed_since(followed.revision) {
            let stack = [chunk[0], chunk[2]];
            self.stacks.entry(stack).or_default().insert(chunk[1]);
            self.chunks.remove(&chunk);
            stacks.insert(stack);
        }
        followed.revision = now;
        self.order.retain(|chunk| self.chunks.contains_key(chunk));
        for stack in stacks {
            let (low, high) = around(stack);
            changed(low, high);
        }
    }

    /// Gives a tile the ground and the water over it, and says what that cost.
    pub(super) fn gather(&mut self, tile: [i32; 2], into: &mut Builder<'_>) -> u32 {
        let mut work = 0;
        // A chunk's faces reach a little past its far sides.
        for x in [tile[0] - 1, tile[0]] {
            for z in [tile[1] - 1, tile[1]] {
                let stack = [x, z].map(|n| n.div_euclid(TILES));
                // Each chunk once, though both tiles are often in one.
                let first = [tile[0] - 1, tile[1] - 1].map(|n| n.div_euclid(TILES));
                let twice = (x == tile[0] && stack[0] == first[0])
                    || (z == tile[1] && stack[1] == first[1]);
                if twice {
                    continue;
                }
                let levels = self.stacks.get(&stack).cloned().unwrap_or_default();
                for y in levels {
                    let chunk = self.chunk([stack[0], y, stack[1]], &mut work);
                    for (triangle, material) in chunk.ground.get(&tile).into_iter().flatten() {
                        let area = into.areas.number(material, &[]);
                        into.ground(triangle, area);
                    }
                    for triangle in chunk.water.get(&tile).into_iter().flatten() {
                        into.water(triangle);
                    }
                }
            }
        }
        work
    }

    fn chunk(&mut self, at: [i32; 3], work: &mut u32) -> Rc<Chunk> {
        if let Some(chunk) = self.chunks.get(&at) {
            return Rc::clone(chunk);
        }
        let mut made = Chunk::default();
        let live = self.followed.as_ref();
        if let Some(live) = live.and_then(|followed| followed.live.try_borrow().ok()) {
            let grid = live.grid();
            let mesh = self.mesher.get_or_insert_with(Mesher::new).mesh(grid, at);
            let materials = &mesh.solid.triangle_materials;
            for (triangle, material) in triangles(&mesh.solid).zip(materials) {
                let name = grid.base(*material).name();
                tiles(&triangle, |tile| {
                    let all = made.ground.entry(tile).or_default();
                    all.push((triangle, name));
                });
            }
            for triangle in triangles(&mesh.water) {
                tiles(&triangle, |tile| {
                    made.water.entry(tile).or_default().push(triangle);
                });
            }
        }
        *work += CHUNK_WORK;
        if self.order.len() >= MOST_CHUNKS {
            if let Some(oldest) = self.order.pop_front() {
                self.chunks.remove(&oldest);
            }
        }
        let made = Rc::new(made);
        self.chunks.insert(at, Rc::clone(&made));
        self.order.push_back(at);
        made
    }
}

/// The corners of the ground a stack of chunks may cover.
fn around(stack: [i32; 2]) -> ([f32; 2], [f32; 2]) {
    let low = stack.map(|n| n as f32 * CHUNK_STUDS - VOXEL_STUDS);
    (low, low.map(|n| n + CHUNK_STUDS + 3.0 * VOXEL_STUDS))
}
