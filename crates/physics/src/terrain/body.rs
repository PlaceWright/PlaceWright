//! The terrain's body, kept up to date with its live voxel grid.

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId};
use placewright_terrain::{Live, Material, SLOTS};

use super::water::{TerrainWater, WaterChunks};
use super::{slot_surfaces, SlotSurfaces, TerrainMaterials};
use crate::solids::TERRAIN_CLASS;
use crate::sync::Physics;
use crate::terrain;
use crate::world::{BodyId, PhysicsWorld};

/// The property that holds the terrain's grid.
const TERRAIN_GRID: &str = "SmoothGrid";

/// The property that holds the terrain's material slots.
const TERRAIN_SLOTS: &str = "Materials";

/// The most chunks of the terrain's body one [`Physics::sync`] builds again, once the
/// body is there: the rest wait for the next. A body built new is built whole.
pub const TERRAIN_CHUNKS_PER_SYNC: usize = 32;

/// What was last mirrored of the terrain.
#[derive(Debug)]
pub(crate) struct TerrainBody {
    pub(crate) id: InstanceId,
    /// The terrain's voxels, shared with whatever else reads or writes them.
    pub(crate) live: Rc<RefCell<Live>>,
    /// The grid's revision when its changes were last read.
    revision: u64,
    /// The chunks whose mesh changed and whose colliders are yet to be built again,
    /// the oldest change first, and the same as a set.
    waiting: VecDeque<[i32; 3]>,
    waiting_set: BTreeSet<[i32; 3]>,
    /// How each slot's ground rubs and bounces, and what it was worked out from: the
    /// slots' revision, and how often `MaterialService` had changed.
    made_of: Option<((u64, u64), SlotSurfaces)>,
    /// The chunks that hold water.
    pub(crate) water: WaterChunks,
    /// The chunks whose voxels changed at the last sync and that held water or hold
    /// it now.
    pub(crate) water_changed: BTreeSet<[i32; 3]>,
}

/// The `Terrain` under `Workspace`, if there is one.
pub(crate) fn terrain_of(model: &DataModel) -> Option<InstanceId> {
    let workspace = model.service("Workspace")?;
    model
        .find_first_child_of_class(workspace, TERRAIN_CLASS)
        .ok()
        .flatten()
}

impl<W: PhysicsWorld> Physics<W> {
    /// Which terrain material is where, if the terrain has a body.
    pub fn terrain_materials(&self) -> Option<TerrainMaterials> {
        let terrain = self.terrain.as_ref()?;
        self.world
            .contains(terrain.id.into())
            .then(|| TerrainMaterials::new(terrain.id, Rc::clone(&terrain.live)))
    }

    /// Where the terrain's water is, if any chunk held water at the last
    /// [`sync`](Self::sync).
    pub fn terrain_water(&self) -> Option<TerrainWater> {
        let terrain = self.terrain.as_ref()?;
        (!terrain.water.is_empty()).then(|| TerrainWater::new(Rc::clone(&terrain.live)))
    }

    /// How many chunks of the terrain held water at the last [`sync`](Self::sync).
    pub fn water_chunks(&self) -> usize {
        self.terrain
            .as_ref()
            .map_or(0, |terrain| terrain.water.len())
    }

    /// The work water has cost the steps so far: how many points of bodies were tested
    /// against it, and how many voxels were read to do it.
    pub fn water_work(&self) -> (u64, u64) {
        (self.water_points, self.water_reads)
    }

    /// How many chunks of the terrain's body have been built, counting each time one
    /// is built again.
    pub fn terrain_chunk_builds(&self) -> u64 {
        self.terrain_chunk_builds
    }

    /// How many chunks of the terrain whose mesh changed wait to be built again by a
    /// later [`sync`](Self::sync).
    pub fn terrain_chunks_waiting(&self) -> usize {
        self.terrain
            .as_ref()
            .map_or(0, |terrain| terrain.waiting.len())
    }

    /// Leaves the building of the terrain's body to the host, which calls
    /// [`build_terrain`](Self::build_terrain) with a budget of its own, as a client
    /// does once a frame so that a large terrain never holds up a frame: from then on
    /// [`sync`](Self::sync) only notes the chunks whose mesh changed.
    pub fn leave_terrain_to_host(&mut self) {
        self.host_builds_terrain = true;
    }

    /// Brings the terrain's body up to date with the tree, as [`sync`](Self::sync)
    /// does, building the chunks that wait, the oldest change first, for as long as
    /// `more` says so. Returns how many chunks still wait. The host's clock is the
    /// budget: `more` is asked before each chunk.
    pub fn build_terrain(&mut self, model: &DataModel, more: &mut dyn FnMut() -> bool) -> usize {
        let terrain = terrain_of(model);
        self.sync_terrain(model, terrain, &mut |_| more());
        self.terrain_chunks_waiting()
    }

    /// Gives the terrain the body of its live grid, after handing the grid the bytes
    /// of `SmoothGrid`. Only the chunks whose mesh changed are built again, the
    /// oldest change first, for as long as `build` says so of the number built so
    /// far. An empty grid leaves the terrain with no body at once.
    pub(crate) fn sync_terrain(
        &mut self,
        model: &DataModel,
        terrain: Option<InstanceId>,
        build: &mut dyn FnMut(usize) -> bool,
    ) {
        let live = terrain.and_then(|id| Some((id, model.attached::<RefCell<Live>>(id).ok()?)));
        let Some((id, live)) = live else {
            if let Some(gone) = self.terrain.take() {
                self.world.remove(gone.id.into());
            }
            return;
        };
        if let Some(last) = &self.terrain {
            if last.id != id || !Rc::ptr_eq(&last.live, &live) {
                self.world.remove(last.id.into());
                self.terrain = None;
            }
        }
        let terrain = self.terrain.get_or_insert_with(|| TerrainBody {
            id,
            live,
            revision: 0,
            waiting: VecDeque::new(),
            waiting_set: BTreeSet::new(),
            made_of: None,
            water: WaterChunks::default(),
            water_changed: BTreeSet::new(),
        });
        terrain.water_changed.clear();
        // Bytes seen before change nothing; with no bytes, the grid is what was
        // written to it.
        if let Some(bytes) = model.read(id).bytes(TERRAIN_GRID) {
            let Ok(mut live) = terrain.live.try_borrow_mut() else {
                return;
            };
            live.sync(&bytes);
        }
        // The slots a place stores; with none stored they are the defaults, or what a
        // script set.
        if let Some(bytes) = model.read(id).bytes(TERRAIN_SLOTS) {
            if !bytes.is_empty() {
                let Ok(mut live) = terrain.live.try_borrow_mut() else {
                    return;
                };
                live.sync_slots(&bytes, || None);
            }
        }
        let Ok(live) = terrain.live.try_borrow() else {
            return;
        };
        let grid = live.grid();
        let now = grid.revision();
        // The water is followed from the same record, by the chunks' own voxels.
        for chunk in grid.changed_since(terrain.revision) {
            if terrain.water.update(grid, chunk) {
                terrain.water_changed.insert(chunk);
            }
        }
        if !terrain.water_changed.is_empty() {
            terrain.water.rebound();
        }
        let mut wait = |chunk| {
            if terrain.waiting_set.insert(chunk) {
                terrain.waiting.push_back(chunk);
            }
        };
        grid.meshes_changed_since(terrain.revision)
            .for_each(&mut wait);
        let from = (live.slots_revision(), self.solids.material_changes);
        if terrain.made_of.as_ref().is_none_or(|(was, _)| *was != from) {
            let made_of = slot_surfaces(model, live.slots());
            if let Some((_, was)) = &terrain.made_of {
                // Ground of a slot that now rubs otherwise is built again: its chunk,
                // and those before it, whose faces reach into it.
                let differs = |slot: Material| {
                    let slot = usize::from(slot.0).min(SLOTS - 1);
                    was[slot] != made_of[slot]
                };
                for (at, chunk) in grid.chunks() {
                    if chunk.holds_any(differs) {
                        (0..8).for_each(|i| {
                            wait([at[0] - (i & 1), at[1] - ((i >> 1) & 1), at[2] - (i >> 2)])
                        });
                    }
                }
            }
            terrain.made_of = Some((from, made_of));
        }
        let Some((_, made_of)) = &terrain.made_of else {
            return;
        };
        terrain.revision = now;
        let body = BodyId::Instance(id);
        if grid.is_empty() {
            self.world.remove(body);
            terrain.waiting.clear();
            terrain.waiting_set.clear();
            terrain.water.clear();
            return;
        }
        let mut built = 0;
        while !terrain.waiting.is_empty() && build(built) {
            built += 1;
            let Some(chunk) = terrain.waiting.pop_front() else {
                break;
            };
            terrain.waiting_set.remove(&chunk);
            let surfaces = if terrain::may_have_ground(grid, chunk) {
                terrain::surfaces(&self.mesher.mesh(grid, chunk).solid, made_of)
            } else {
                Vec::new()
            };
            self.world.set_piece(body, chunk, surfaces);
            self.terrain_chunk_builds += 1;
        }
    }
}
