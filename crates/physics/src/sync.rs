//! Mirrors the parts under `Workspace` into a physics world and steps it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::value::vector::length;
use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_terrain::{Live, Material, Mesher, CHUNK_STUDS};

use crate::assembly::{self, Part, Welds};
use crate::constraint::Constraints;
use crate::material;
use crate::rapier::RapierWorld;
use crate::terrain::water::{self, TerrainWater, WaterChunks};
use crate::terrain::{self, TerrainMaterials};
use crate::world::{BodyId, BoxDesc, MemberDesc, Motion, PhysicsWorld, Surface};

/// The density of terrain water, in the units of a material's density: a part less
/// dense floats in it, and one more dense sinks.
pub const WATER_DENSITY: f32 = 1.0;

/// How fast water slows what moves in it, per second, for a body as dense as water
/// and wholly in it. A body less dense, or less deep, is slowed in proportion to the
/// water it displaces against its own mass.
pub const WATER_DRAG: f32 = 10.0;

/// The most points of a body, along each of its axes, tested against the water.
const MOST_WET_POINTS: usize = 4;

/// The widest a body's share tested at one point is along each axis, in studs.
const WET_POINT_SPAN: f32 = 2.0;

/// How many times the world is stepped for each call of [`Physics::step`]. At the
/// scheduler's 60 steps a second this simulates at 240 Hz.
pub const SUBSTEPS: u32 = 4;

/// The class every part derives from.
const PART_CLASS: &str = "BasePart";

/// The class of the joints that hold one part to another.
const JOINT_CLASS: &str = "Motor6D";

/// The voxel terrain: a part that is no box, whose body is the surface of its grid.
const TERRAIN_CLASS: &str = "Terrain";

/// The property that holds the terrain's grid.
const TERRAIN_GRID: &str = "SmoothGrid";

/// The part a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartHit {
    /// The part: a box's own, the `Terrain`, or for a character's body its root part.
    pub part: InstanceId,
    /// For the terrain, the number of the `Enum.Material` item of the voxel hit; for
    /// a part, nothing: its own `Material` tells.
    pub material: Option<u32>,
    /// How far along the ray, in studs.
    pub distance: f32,
    /// Where.
    pub point: [f32; 3],
    /// The surface's outward direction there, of length 1.
    pub normal: [f32; 3],
}

/// The properties a moving part's velocities are read from and written to.
const LINEAR_VELOCITY: &str = "AssemblyLinearVelocity";
const ANGULAR_VELOCITY: &str = "AssemblyAngularVelocity";

/// The unanchored parts another side simulates.
#[derive(Debug, Default)]
enum Followed {
    #[default]
    None,
    /// A client's: all but those its server gave it.
    AllBut(BTreeSet<InstanceId>),
    /// A server's: those it gave to clients.
    Only(BTreeSet<InstanceId>),
}

impl Followed {
    fn has(&self, id: InstanceId) -> bool {
        match self {
            Followed::None => false,
            Followed::AllBut(own) => !own.contains(&id),
            Followed::Only(given) => given.contains(&id),
        }
    }

    /// Whether every part but its own is another side's to move, as a client's are.
    fn leaves_the_rest(&self) -> bool {
        matches!(self, Followed::AllBut(_))
    }
}

/// What was last mirrored of one part.
struct Tracked {
    desc: BoxDesc,
    massless: bool,
    /// The part whose body this one is in, itself for one on its own, and where it is
    /// from that part.
    root: InstanceId,
    offset: CFrame,
    /// For a root, how many parts its body has.
    members: usize,
    /// The `CFrame` last read from the tree or written to it: any other is a script's.
    placed: CFrame,
    /// The sync pass that last saw the part.
    seen: u64,
    /// The velocities last read from the tree or written to it: any other value
    /// there is a script's.
    linear: Option<[f32; 3]>,
    angular: Option<[f32; 3]>,
}

/// The most chunks of the terrain's body one [`Physics::sync`] builds again, once the
/// body is there: the rest wait for the next. A body built new is built whole.
pub const TERRAIN_CHUNKS_PER_SYNC: usize = 32;

/// What was last mirrored of the terrain.
#[derive(Debug)]
struct TerrainBody {
    id: InstanceId,
    /// The terrain's voxels, shared with whatever else reads or writes them.
    live: Rc<RefCell<Live>>,
    /// The grid's revision when its changes were last read.
    revision: u64,
    /// The chunks whose mesh changed and whose colliders are yet to be built again,
    /// the oldest change first, and the same as a set.
    waiting: VecDeque<[i32; 3]>,
    waiting_set: BTreeSet<[i32; 3]>,
    /// The chunks that hold water.
    water: WaterChunks,
    /// The chunks whose voxels changed at the last sync and that held water or hold
    /// it now.
    water_changed: BTreeSet<[i32; 3]>,
}

/// The `Terrain` under `Workspace`, if there is one.
fn terrain_of(model: &DataModel) -> Option<InstanceId> {
    let workspace = model.service("Workspace")?;
    model
        .find_first_child_of_class(workspace, TERRAIN_CLASS)
        .ok()
        .flatten()
}

/// A physics world kept in step with one `DataModel`.
///
/// Every instance under `Workspace` whose class derives from `BasePart` is a box in the
/// world, from its `CFrame`, `Size`, `Anchored`, `CanCollide` and
/// `CustomPhysicalProperties`. An anchored part is fixed; an unanchored one is
/// simulated, and its `CFrame` is written back after each step.
///
/// The `Terrain` under `Workspace` is one fixed body: the surface of its live voxel
/// grid, one surface of triangles for each chunk and material, each made of that
/// material. Water is no part of it. A change to the grid builds again only the
/// chunks whose mesh changed, at most [`TERRAIN_CHUNKS_PER_SYNC`] a sync, or, for a
/// host that [builds it itself](Physics::leave_terrain_to_host), as many as its
/// budget allows.
#[derive(Debug)]
pub struct Physics<W: PhysicsWorld = RapierWorld> {
    world: W,
    tracked: BTreeMap<InstanceId, Tracked>,
    terrain: Option<TerrainBody>,
    /// Meshes the terrain's chunks.
    mesher: Mesher,
    /// How many chunks of the terrain's body have been built.
    terrain_chunk_builds: u64,
    /// The parts water now pushes.
    buoyed: BTreeSet<InstanceId>,
    /// How many points of bodies have been tested against the water, and how many
    /// voxels were read to do it.
    water_points: u64,
    water_reads: u64,
    /// Parts something else simulates.
    claimed: BTreeSet<InstanceId>,
    /// The welds between parts.
    welds: Welds,
    /// Parts welded to one something else moves, in an order they can be placed in:
    /// the part each hangs from, itself, and where it is from that.
    hanging: Vec<(InstanceId, InstanceId, CFrame)>,
    /// The constraints between parts.
    constraints: Constraints,
    /// Each part as last read, with the revision of its settings then and the step that
    /// last saw it.
    known: BTreeMap<InstanceId, (u64, Part, u64)>,
    /// The unanchored parts held where the tree puts them.
    follows: Followed,
    /// Whether the terrain's body is built only by [`Physics::build_terrain`].
    host_builds_terrain: bool,
    pass: u64,
    substeps: u32,
}

impl std::fmt::Debug for Tracked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.desc.fmt(f)
    }
}

impl Physics<RapierWorld> {
    /// An empty world.
    pub fn new() -> Self {
        Self::with_world(RapierWorld::new())
    }
}

impl Default for Physics<RapierWorld> {
    fn default() -> Self {
        Self::new()
    }
}

impl<W: PhysicsWorld> Physics<W> {
    /// Keeps the given world in step. It should hold no body of an instance.
    pub fn with_world(world: W) -> Self {
        Physics {
            world,
            tracked: BTreeMap::new(),
            terrain: None,
            mesher: Mesher::new(),
            terrain_chunk_builds: 0,
            buoyed: BTreeSet::new(),
            water_points: 0,
            water_reads: 0,
            claimed: BTreeSet::new(),
            welds: Welds::default(),
            hanging: Vec::new(),
            constraints: Constraints::default(),
            known: BTreeMap::new(),
            follows: Followed::None,
            host_builds_terrain: false,
            pass: 0,
            substeps: SUBSTEPS,
        }
    }

    /// The world, for queries and for bodies that are not parts.
    pub fn world(&self) -> &W {
        &self.world
    }

    /// The world, to add, move or push bodies that are not parts.
    pub fn world_mut(&mut self) -> &mut W {
        &mut self.world
    }

    /// How many times the world is stepped for each [`step`](Self::step).
    pub fn substeps(&self) -> u32 {
        self.substeps
    }

    /// Sets how many times the world is stepped for each [`step`](Self::step); at
    /// least once.
    pub fn set_substeps(&mut self, substeps: u32) {
        self.substeps = substeps.max(1);
    }

    /// Whether the instance has a body.
    pub fn tracks(&self, id: InstanceId) -> bool {
        self.tracked.contains_key(&id)
            || self
                .terrain
                .as_ref()
                .is_some_and(|terrain| terrain.id == id && self.world.contains(id.into()))
    }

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

    /// Names the parts something else simulates, such as the parts of a character.
    /// They are no boxes here and their `CFrame` is not written: whoever claims them
    /// gives them a body, or none. The box of a part claimed now is removed at once,
    /// so the claimer may use the part's [`BodyId`] for a body of its own. A part no
    /// longer claimed is a box again from the next [`sync`](Self::sync).
    pub fn set_claimed(&mut self, claimed: BTreeSet<InstanceId>) {
        for id in &claimed {
            if self.tracked.remove(id).is_some() {
                self.world.remove(BodyId::Instance(*id));
            }
        }
        self.claimed = claimed;
    }

    /// Leaves every unanchored part to another simulation, as a client leaves them
    /// to its game server: each is a fixed box where the tree puts it, moved only when
    /// its `CFrame` changes, never written back and never destroyed for falling. A
    /// character still stands on one and is blocked by it, but cannot push it.
    pub fn follow_unanchored(&mut self) {
        self.follow_all_but(BTreeSet::new());
    }

    /// As [`follow_unanchored`](Self::follow_unanchored), but for the parts the game
    /// server gave this client to simulate. Those move as a server's do, welded and
    /// constrained to each other alone, but are not destroyed for falling.
    pub fn follow_all_but(&mut self, own: BTreeSet<InstanceId>) {
        self.follows = Followed::AllBut(own);
    }

    /// Leaves these unanchored parts to the clients that simulate them, as a game server
    /// does: each stays where the tree puts it, and takes what is welded to it along. One
    /// that falls out of the world is destroyed as any other.
    pub fn follow_only(&mut self, given: BTreeSet<InstanceId>) {
        self.follows = Followed::Only(given);
    }

    /// The part whose body a part is in, itself for one on its own; `None` for one with
    /// no body.
    pub fn body_of(&self, id: InstanceId) -> Option<InstanceId> {
        self.tracked.get(&id).map(|tracked| tracked.root)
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

    /// Whether something else simulates the part.
    pub fn is_claimed(&self, id: InstanceId) -> bool {
        self.claimed.contains(&id)
    }

    /// Casts a ray among the bodies that belong to instances, as
    /// `Workspace:Raycast` does with `IgnoreWater` false: from `origin` along
    /// `direction`, whose length is how far the ray reaches. `skip` says yes for a part
    /// the ray passes through. Bodies are where the last step left them, and only
    /// bodies that collide are seen. The terrain's water stops the ray.
    pub fn cast_ray(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        skip: &dyn Fn(InstanceId) -> bool,
    ) -> Option<PartHit> {
        self.cast_ray_with(origin, direction, skip, false)
    }

    /// As [`cast_ray`](Self::cast_ray), with `RaycastParams.IgnoreWater`: when false
    /// the ray stops where it enters the terrain's water and names the `Terrain` and
    /// `Enum.Material.Water`; when true it passes through. A ray that starts in water
    /// meets it only where it enters it again. Water is where the grid had it at the
    /// last [`sync`](Self::sync), and a ray that skips the `Terrain` skips its water.
    pub fn cast_ray_with(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        skip: &dyn Fn(InstanceId) -> bool,
        ignore_water: bool,
    ) -> Option<PartHit> {
        let reach = length(direction);
        let skip_body = |body: BodyId| match body {
            BodyId::Instance(part) => skip(part),
            BodyId::Free(_) => true,
        };
        let hit = self
            .world
            .cast_ray_where(origin, direction, reach, &skip_body);
        if !ignore_water {
            let short = hit.map_or(reach, |hit| hit.distance);
            if let Some(wet) = self.water_hit(origin, direction, short, skip) {
                return Some(wet);
            }
        }
        let hit = hit?;
        match hit.body {
            BodyId::Instance(part) => Some(PartHit {
                part,
                material: self
                    .terrain_materials()
                    .and_then(|terrain| terrain.material(hit.body, hit.point)),
                distance: hit.distance,
                point: hit.point,
                normal: hit.normal,
            }),
            BodyId::Free(_) => None,
        }
    }

    /// Where a ray enters the terrain's water within `reach` studs, if it does.
    fn water_hit(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        reach: f32,
        skip: &dyn Fn(InstanceId) -> bool,
    ) -> Option<PartHit> {
        let terrain = self.terrain.as_ref()?;
        if terrain.water.is_empty()
            || skip(terrain.id)
            || !origin.iter().chain(&direction).all(|n| n.is_finite())
        {
            return None;
        }
        let length = length(direction);
        if length <= 0.0 {
            return None;
        }
        let unit = direction.map(|d| d / length);
        let live = terrain.live.try_borrow().ok()?;
        let (distance, normal) = water::cast(live.grid(), &terrain.water, origin, unit, reach)?;
        Some(PartHit {
            part: terrain.id,
            material: Some(Material::WATER.enum_value()),
            distance,
            point: [0, 1, 2].map(|axis| origin[axis] + unit[axis] * distance),
            normal,
        })
    }

    /// Brings the world up to date with the tree: gravity from `Workspace.Gravity`, a
    /// box for each part under `Workspace`, and no box for a part that has left it.
    /// [`step`](Self::step) does this first; call it alone to query the world before
    /// the first step.
    pub fn sync(&mut self, model: &DataModel) {
        self.pass += 1;
        let pass = self.pass;
        if let Some(workspace) = model.service("Workspace") {
            self.world.set_gravity(gravity(model));
            let all = model.descendants(workspace).unwrap_or_default();
            // A part a joint holds to another goes where that one goes: whoever
            // places jointed parts moves it, and it is no box of its own.
            let mut led: BTreeSet<InstanceId> =
                all.iter().filter_map(|id| held_part(model, *id)).collect();
            // Of the parts a character claims, only the one with its body is moved by
            // it. The rest, such as a hat, go where they are welded.
            let (moved, idle) = self
                .claimed
                .iter()
                .partition(|id| self.world.contains(BodyId::Instance(**id)));
            led.extend::<BTreeSet<InstanceId>>(moved);
            // Neither is one welded to such a part.
            let welds = self.welds.read(model, &all, self.follows.leaves_the_rest());
            self.hanging = if welds.is_empty() {
                Vec::new()
            } else {
                assembly::followers(&led, &idle, &welds)
            };
            led.extend(&self.claimed);
            led.extend(self.hanging.iter().map(|(_, part, _)| *part));
            let mut parts = BTreeMap::new();
            let mut order = Vec::new();
            for id in &all {
                if led.contains(id) {
                    continue;
                }
                let Some(part) = self.read_part(model, *id) else {
                    continue;
                };
                parts.insert(*id, part);
                order.push(*id);
            }
            // Where the server puts each part, a client leaves it: it welds only its own.
            let welds: Vec<_> = if self.follows.leaves_the_rest() {
                let own =
                    |weld: &assembly::Weld| !weld.parts.iter().any(|id| self.follows.has(*id));
                welds.into_iter().filter(own).collect()
            } else {
                welds
            };
            let groups = if welds.is_empty() {
                Vec::new()
            } else {
                assembly::group(&parts, &welds)
            };
            // Once they are grouped: what another side simulates is one body as here, and
            // stands where that side has it.
            for (id, part) in &mut parts {
                if self.follows.has(*id) {
                    part.desc.motion = Motion::Fixed;
                }
            }
            let grouped: BTreeSet<InstanceId> = groups
                .iter()
                .flat_map(|group| group.members.iter().map(|(id, _)| *id))
                .collect();
            for group in &groups {
                self.mirror(model, &parts, &group.members);
            }
            for id in order {
                if !grouped.contains(&id) {
                    self.mirror(model, &parts, &[(id, CFrame::IDENTITY)]);
                }
            }
            self.constraints
                .read(model, &all, &mut self.world, &self.claimed);
        }
        let terrain = terrain_of(model);
        // Once the body is there, a sync builds at most so many chunks again; a body
        // that is not there yet is built whole. A host that builds the body itself
        // has none built here.
        let host = self.host_builds_terrain;
        let new = !terrain.is_some_and(|id| self.world.contains(BodyId::Instance(id)));
        self.sync_terrain(model, terrain, &mut |built| {
            !host && (new || built < TERRAIN_CHUNKS_PER_SYNC)
        });
        self.known.retain(|_, (_, _, seen)| *seen == pass);
        let world = &mut self.world;
        self.tracked.retain(|id, tracked| {
            let keep = tracked.seen == pass;
            if !keep {
                world.remove(BodyId::Instance(*id));
            }
            keep
        });
    }

    /// A part as the tree has it now, or nothing for an instance that is none. Only its
    /// place is read anew if nothing else of it changed.
    fn read_part(&mut self, model: &DataModel, id: InstanceId) -> Option<Part> {
        let revision = model.settings_revision(id).ok()?;
        if let Some((last, part, seen)) = self.known.get_mut(&id) {
            if *last == revision {
                let cframe = model.read(id).cframe("CFrame")?;
                *seen = self.pass;
                part.desc.cframe = cframe;
                return Some(*part);
            }
        }
        let part = describe(model, id)?;
        self.known.insert(id, (revision, part, self.pass));
        Some(part)
    }

    /// Brings one body up to date with the tree: the parts welded into it, the root
    /// first, each with where it is from the root.
    fn mirror(
        &mut self,
        model: &DataModel,
        parts: &BTreeMap<InstanceId, Part>,
        members: &[(InstanceId, CFrame)],
    ) {
        let root = members[0].0;
        let lone = members.len() == 1;
        // A part a script moved takes the whole body along.
        let moved = members.iter().find_map(|(id, offset)| {
            let last = self.tracked.get(id)?;
            let now = parts[id].desc.cframe;
            (last.placed != now).then(|| {
                if lone {
                    now
                } else {
                    now.times(&offset.inverse())
                }
            })
        });
        let known = self.tracked.get(&root);
        let origin = moved
            .or_else(|| known.map(|root| root.desc.cframe))
            .unwrap_or(parts[&root].desc.cframe);
        let mut changed = moved.is_some() || known.is_none_or(|root| root.members != members.len());
        let motion = parts[&root].desc.motion;
        let mut wanted = Vec::with_capacity(members.len());
        for (id, offset) in members {
            let part = &parts[id];
            let last = self.tracked.get(id);
            let same_place = last.is_some_and(|last| last.root == root && last.offset == *offset);
            let cframe = match last {
                Some(last) if moved.is_none() && same_place => last.desc.cframe,
                _ if lone => origin,
                _ => origin.times(offset),
            };
            let desc = BoxDesc {
                cframe,
                motion,
                ..part.desc
            };
            let massless = part.massless && *id != root;
            changed |= !same_place
                || last.is_none_or(|last| last.desc != desc || last.massless != massless);
            wanted.push(MemberDesc {
                id: (*id).into(),
                desc,
                massless,
            });
        }
        if changed {
            self.world.set_assembly(&wanted);
        }
        let pass = self.pass;
        for ((id, offset), wanted) in members.iter().zip(&wanted) {
            let placed = parts[id].desc.cframe;
            let tracked = self.tracked.entry(*id).or_insert(Tracked {
                desc: wanted.desc,
                massless: wanted.massless,
                root,
                offset: *offset,
                members: 0,
                placed,
                seen: pass,
                linear: None,
                angular: None,
            });
            tracked.desc = wanted.desc;
            tracked.massless = wanted.massless;
            tracked.root = root;
            tracked.offset = *offset;
            tracked.members = if *id == root { members.len() } else { 0 };
            tracked.placed = placed;
            tracked.seen = pass;
        }
        if motion != Motion::Dynamic {
            return;
        }
        // A velocity a script set is the body's from now on. One that was never read is
        // taken only if it is not zero, so a part at rest that is replaced keeps what it
        // was doing. The root's own counts before the others'.
        for (id, _) in members.iter().rev() {
            let Some(tracked) = self.tracked.get_mut(id) else {
                continue;
            };
            let body = BodyId::Instance(*id);
            let read = |name: &str| model.read(*id).finite_vector(name);
            if let Some(linear) = read(LINEAR_VELOCITY) {
                if tracked
                    .linear
                    .map_or(linear != [0.0; 3], |last| last != linear)
                {
                    self.world.set_linear_velocity(body, linear);
                }
                tracked.linear = Some(linear);
            }
            if let Some(angular) = read(ANGULAR_VELOCITY) {
                if tracked
                    .angular
                    .map_or(angular != [0.0; 3], |last| last != angular)
                {
                    self.world.set_angular_velocity(body, angular);
                }
                tracked.angular = Some(angular);
            }
        }
    }

    /// The parts welded to one something else moves, in an order they can be placed in:
    /// the part each hangs from, itself, and where it is from that.
    pub fn hanging(&self) -> &[(InstanceId, InstanceId, CFrame)] {
        &self.hanging
    }

    /// Whether any part is welded to one something else moves.
    pub fn hangs(&self) -> bool {
        !self.hanging.is_empty()
    }

    /// Puts each part welded to one something else moves where that one now is. The
    /// host calls it once whatever moves those parts has; [`step`](Self::step) does it
    /// too.
    pub fn place_hanging(&self, model: &mut DataModel) {
        for (leader, part, offset) in &self.hanging {
            let Some(at) = model.read(*leader).cframe("CFrame") else {
                continue;
            };
            let place = Value::CFrame(at.times(offset));
            if model.get(*part, "CFrame").as_ref() != Ok(&place) {
                // Fails only for a part already gone, which needs nothing more.
                let _ = model.set_quietly(*part, "CFrame", place);
            }
        }
    }

    /// Gives the terrain the body of its live grid, after handing the grid the bytes
    /// of `SmoothGrid`. Only the chunks whose mesh changed are built again, the
    /// oldest change first, for as long as `build` says so of the number built so
    /// far. An empty grid leaves the terrain with no body at once.
    fn sync_terrain(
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
        for chunk in grid.meshes_changed_since(terrain.revision) {
            if terrain.waiting_set.insert(chunk) {
                terrain.waiting.push_back(chunk);
            }
        }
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
                terrain::surfaces(&self.mesher.mesh(grid, chunk).solid, grid)
            } else {
                Vec::new()
            };
            self.world.set_piece(body, chunk, surfaces);
            self.terrain_chunk_builds += 1;
        }
    }

    /// Gives each moving part in the terrain's water the push of the water it
    /// displaces, and slows it by the water's drag, for the step to come.
    ///
    /// A part is tested at up to [`MOST_WET_POINTS`] points along each of its axes,
    /// each standing for an equal share of its box, by how much of that share's
    /// upright span is in water at that point. The push on each point is the water's
    /// weight in that share of the part's volume, so a part tips to float as it
    /// would. Only parts whose box reaches a chunk that holds water are tested, and of
    /// those only the ones awake or in a chunk whose water just changed.
    fn buoy(&mut self) {
        let water = self
            .terrain
            .as_ref()
            .filter(|terrain| !terrain.water.is_empty());
        let Some(terrain) = water else {
            for id in std::mem::take(&mut self.buoyed) {
                let body = BodyId::Instance(id);
                self.world.set_push(body, [0.0; 3], [0.0; 3], 0.0);
                self.world.wake(body);
            }
            return;
        };
        let Ok(live) = terrain.live.try_borrow() else {
            return;
        };
        let grid = live.grid();
        let gravity = self.world.gravity();
        for (id, tracked) in &self.tracked {
            if tracked.desc.motion != Motion::Dynamic {
                continue;
            }
            let body = BodyId::Instance(*id);
            let Some(frame) = self.world.transform(body) else {
                continue;
            };
            let extent = tracked.desc.shape.extent(tracked.desc.size);
            let half = extent.map(|e| e.abs() / 2.0);
            let r = frame.rotation;
            let reach = [0, 1, 2].map(|i| (0..3).map(|j| r[i][j].abs() * half[j]).sum::<f32>());
            let low =
                [0, 1, 2].map(|i| ((frame.position[i] - reach[i]) / CHUNK_STUDS).floor() as i32);
            let high =
                [0, 1, 2].map(|i| ((frame.position[i] + reach[i]) / CHUNK_STUDS).floor() as i32);
            let changed = !terrain.water_changed.is_empty()
                && terrain
                    .water_changed
                    .iter()
                    .any(|c| (0..3).all(|axis| low[axis] <= c[axis] && c[axis] <= high[axis]));
            if !changed && self.world.is_asleep(body) {
                continue;
            }
            let in_water = terrain.water.any_in(low, high);
            if !in_water {
                if self.buoyed.remove(id) {
                    self.world.set_push(body, [0.0; 3], [0.0; 3], 0.0);
                }
                if changed {
                    self.world.wake(body);
                }
                continue;
            }

            // The push of the water, point by point.
            let counts = extent
                .map(|e| ((e.abs() / WET_POINT_SPAN).ceil() as usize).clamp(1, MOST_WET_POINTS));
            let share = [0, 1, 2].map(|axis| extent[axis].abs() / counts[axis] as f32);
            let upright = (0..3)
                .map(|j| r[1][j].abs() * share[j] / 2.0)
                .sum::<f32>()
                .max(1e-3);
            let points = counts[0] * counts[1] * counts[2];
            let mut wet_sum = 0.0;
            let mut torque = [0.0f32; 3];
            for a in 0..counts[0] {
                for b in 0..counts[1] {
                    for c in 0..counts[2] {
                        let local = [
                            -half[0] + share[0] * (a as f32 + 0.5),
                            -half[1] + share[1] * (b as f32 + 0.5),
                            -half[2] + share[2] * (c as f32 + 0.5),
                        ];
                        let offset =
                            [0, 1, 2].map(|i| (0..3).map(|j| r[i][j] * local[j]).sum::<f32>());
                        let point = [0, 1, 2].map(|i| frame.position[i] + offset[i]);
                        let (wet, reads) = water::wet_fraction(
                            grid,
                            point[0],
                            point[2],
                            point[1] - upright,
                            point[1] + upright,
                        );
                        self.water_reads += reads;
                        wet_sum += wet;
                        // An upward push at the point turns the part about its centre.
                        torque[0] -= offset[2] * wet;
                        torque[2] += offset[0] * wet;
                    }
                }
            }
            self.water_points += points as u64;
            let wet = wet_sum / points as f32;
            if wet <= 0.0 {
                if self.buoyed.remove(id) {
                    self.world.set_push(body, [0.0; 3], [0.0; 3], 0.0);
                }
                continue;
            }
            let volume = volume(tracked.desc.shape, extent);
            // The weight of the water in one point's share of the part.
            let each = WATER_DENSITY * volume / points as f32 * gravity;
            let force = [0.0, each * wet_sum, 0.0];
            // Round parts are pushed through their middle, which their points only
            // roughly stand for.
            let torque = match tracked.desc.shape {
                PartShape::Ball | PartShape::Cylinder => [0.0; 3],
                _ => torque.map(|t| t * each),
            };
            // The drag: velocities fall away at a rate set by the water the part
            // displaces against its own mass.
            let density = tracked.desc.surface.density.max(1e-3);
            let drag = WATER_DRAG * wet * WATER_DENSITY / density;
            self.world.set_push(body, force, torque, drag);
            self.buoyed.insert(*id);
            if changed {
                self.world.wake(body);
            }
        }
        let world = &mut self.world;
        let tracked = &self.tracked;
        self.buoyed.retain(|id| {
            let keep = tracked.contains_key(id);
            if !keep {
                world.set_push(BodyId::Instance(*id), [0.0; 3], [0.0; 3], 0.0);
            }
            keep
        });
    }

    /// One scheduler step of physics: [`sync`](Self::sync), simulate `dt` seconds in
    /// [`substeps`](Self::substeps) equal parts, write each moved unanchored part's
    /// transform to its `CFrame`, and destroy each unanchored part that fell below
    /// `Workspace.FallenPartsDestroyHeight`.
    ///
    /// The writes and the destruction queue their signals; the caller flushes them as
    /// it does for any other change.
    pub fn step(&mut self, model: &mut DataModel, dt: f64) {
        self.sync(model);
        for (weld, offset) in self.welds.took.drain(..) {
            // Fails only for a weld already gone, which needs nothing more.
            let _ = model.set_unchecked_quietly(weld, assembly::HELD_AT, Value::CFrame(offset));
        }
        self.buoy();
        let part = (dt / f64::from(self.substeps)) as f32;
        for _ in 0..self.substeps {
            self.constraints.solve(&mut self.world, part);
            self.world.step(part);
        }
        let floor = model.service("Workspace").and_then(|workspace| {
            let height = model.read(workspace).any_number("FallenPartsDestroyHeight");
            height.map(|height| height as f32)
        });
        let mut fallen = Vec::new();
        let leaves_the_rest = self.follows.leaves_the_rest();
        for (id, tracked) in &mut self.tracked {
            let now = if tracked.desc.motion == Motion::Dynamic {
                let Some(now) = self.world.transform(BodyId::Instance(*id)) else {
                    continue;
                };
                if !now.position.iter().all(|n| n.is_finite()) {
                    continue;
                }
                if !leaves_the_rest && floor.is_some_and(|floor| now.position[1] < floor) {
                    fallen.push(*id);
                    continue;
                }
                now
            } else if self.follows.has(*id)
                && !leaves_the_rest
                && floor.is_some_and(|floor| tracked.desc.cframe.position[1] < floor)
            {
                fallen.push(*id);
                continue;
            } else if tracked.placed != tracked.desc.cframe {
                // Welded to an anchored part, and put in its place.
                tracked.desc.cframe
            } else {
                continue;
            };
            if now != tracked.placed && model.set_quietly(*id, "CFrame", Value::CFrame(now)).is_ok()
            {
                tracked.placed = now;
            }
            tracked.desc.cframe = now;
            if tracked.desc.motion != Motion::Dynamic {
                continue;
            }
            // The velocities, for scripts to read: written when they change, so a
            // part that has come to rest is written once more, with none.
            let body = BodyId::Instance(*id);
            let velocities = [
                (
                    LINEAR_VELOCITY,
                    self.world.linear_velocity(body),
                    &mut tracked.linear,
                ),
                (
                    ANGULAR_VELOCITY,
                    self.world.angular_velocity(body),
                    &mut tracked.angular,
                ),
            ];
            for (name, now, last) in velocities {
                let Some(now) = now.filter(|v| v.iter().all(|n| n.is_finite())) else {
                    continue;
                };
                if *last != Some(now) && model.set_quietly(*id, name, Value::Vector3(now)).is_ok() {
                    *last = Some(now);
                }
            }
        }
        for id in fallen {
            self.tracked.remove(&id);
            self.world.remove(BodyId::Instance(id));
            // Fails only for an instance already gone, which needs nothing more.
            let _ = model.destroy(id);
        }
        self.place_hanging(model);
    }
}

/// The volume of a part's solid, from the box it fills.
fn volume(shape: PartShape, [x, y, z]: [f32; 3]) -> f32 {
    let (x, y, z) = (x.abs(), y.abs(), z.abs());
    match shape {
        PartShape::Block => x * y * z,
        PartShape::Ball => std::f32::consts::PI / 6.0 * x * y * z,
        PartShape::Cylinder => std::f32::consts::PI / 4.0 * x * y * z,
        PartShape::Wedge => x * y * z / 2.0,
        PartShape::CornerWedge => x * y * z / 3.0,
    }
}

/// The part an instance holds to another, if it is an enabled `Motor6D` between two
/// parts: its `Part1`.
fn held_part(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    if !model.is_a(id, JOINT_CLASS).ok()? || !model.read(id).flag("Enabled", true) {
        return None;
    }
    let part = |name: &str| model.read(id).instance_of(name, PART_CLASS);
    let (part0, part1) = (part("Part0")?, part("Part1")?);
    (part0 != part1).then_some(part1)
}

/// A part, or nothing for an instance that is not a simulated part.
fn describe(model: &DataModel, id: InstanceId) -> Option<Part> {
    if !model.is_a(id, PART_CLASS).ok()? || model.is_a(id, TERRAIN_CLASS).ok()? {
        return None;
    }
    let read = model.read(id);
    let cframe = read.cframe("CFrame")?;
    let size = read.vector("Size")?;
    let surface = match model.get(id, "CustomPhysicalProperties") {
        Ok(Value::PhysicalProperties(Some(custom))) => Surface {
            density: custom.density,
            friction: custom.friction,
            elasticity: custom.elasticity,
            friction_weight: custom.friction_weight,
            elasticity_weight: custom.elasticity_weight,
        },
        _ => read
            .item_name("Material")
            .map_or(Surface::PLASTIC, |name| material::surface(&name)),
    };
    let desc = BoxDesc {
        cframe,
        size,
        shape: PartShape::of(model, id),
        motion: if read.flag("Anchored", false) {
            Motion::Fixed
        } else {
            Motion::Dynamic
        },
        collides: read.flag("CanCollide", true),
        surface,
    };
    Some(Part {
        desc,
        massless: read.flag("Massless", false),
        priority: read.whole("RootPriority", 0) as i32,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::disallowed_types)] // The timing uses the wall clock.

    use super::*;
    use placewright_core::value::CFrame;
    use placewright_terrain::Voxel;

    /// A tree with a `Workspace` holding a `Terrain` and a lake: water 5 voxels deep,
    /// 320 studs square, its top at 20, over a floor of grass; and 100 plastic blocks
    /// 4 studs a side in it, 12 studs apart.
    fn lake() -> (DataModel, Physics) {
        let classes = std::rc::Rc::new(placewright_classdata::class_db());
        let mut model = DataModel::new(classes);
        let workspace = model.create_service("Workspace").unwrap();
        let terrain = model.create_unchecked("Terrain").unwrap();
        model.set_parent(terrain, Some(workspace)).unwrap();
        let mut physics = Physics::new();
        physics.sync(&model);
        {
            let live = model.attached::<RefCell<Live>>(terrain).unwrap();
            let mut live = live.borrow_mut();
            let grid = live.grid_mut();
            grid.fill([-40, -2, -40], [39, -1, 39], Voxel::full(Material::GRASS));
            let water = Voxel {
                material: Material::AIR,
                solid: 0,
                liquid: 255,
            };
            grid.fill([-40, 0, -40], [39, 4, 39], water);
        }
        for i in 0..100 {
            let x = (i % 10) as f32 * 12.0 - 54.0;
            let z = (i / 10) as f32 * 12.0 - 54.0;
            let block = model.create("Part").unwrap();
            let at = CFrame::from_position([x, 19.0, z]);
            model.set(block, "CFrame", Value::CFrame(at)).unwrap();
            model.set(block, "Size", Value::Vector3([4.0; 3])).unwrap();
            model.set_parent(block, Some(workspace)).unwrap();
        }
        physics.sync(&model);
        while physics.terrain_chunks_waiting() > 0 {
            physics.sync(&model);
        }
        (model, physics)
    }

    #[test]
    fn every_block_of_the_lake_is_pushed() {
        let (_, mut physics) = lake();
        physics.buoy();
        assert_eq!(physics.buoyed.len(), 100);
        assert_eq!(physics.water_work().0, 800);
    }

    #[test]
    #[ignore = "a timing, for a release build: cargo test --release -p placewright-physics --lib -- --ignored --nocapture"]
    fn time_the_water_on_a_hundred_blocks() {
        let (_, mut physics) = lake();
        let rounds = 1000;
        let started = std::time::Instant::now();
        for _ in 0..rounds {
            physics.buoy();
        }
        let elapsed = started.elapsed();
        let (points, reads) = physics.water_work();
        eprintln!(
            "100 blocks in water: {:?} a step, {} points and {} voxels read",
            elapsed / rounds,
            points / u64::from(rounds),
            reads / u64::from(rounds)
        );
    }
}
