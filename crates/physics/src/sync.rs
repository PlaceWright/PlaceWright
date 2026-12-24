//! Mirrors the parts under `Workspace` into a physics world and steps it.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::world::PartContact;
use placewright_core::{collision, DataModel, InstanceId, Value};
use placewright_terrain::Mesher;

use crate::air::Air;
use crate::assembly::{self, Part, Welds};
use crate::constraint::Constraints;
use crate::controllers::Drive;
use crate::load::Load;
use crate::movers::{turn_motor, Movers};
use crate::rapier::RapierWorld;
use crate::solids::touch::{self, Around, Touches};
use crate::solids::Solids;
use crate::terrain::body::{terrain_of, TerrainBody, TERRAIN_CHUNKS_PER_SYNC};
use crate::vehicles::Wheels;
use crate::world::{BodyId, BoxDesc, MemberDesc, Motion, PhysicsWorld, Rider};

/// How many times the world is stepped for each call of [`Physics::step`]. At the
/// scheduler's 60 steps a second this simulates at 240 Hz.
pub const SUBSTEPS: u32 = 4;

/// The properties a moving part's velocities are read from and written to.
pub(crate) const LINEAR_VELOCITY: &str = "AssemblyLinearVelocity";
pub(crate) const ANGULAR_VELOCITY: &str = "AssemblyAngularVelocity";

/// How far apart, in studs or as a share of a turn, two places of a part are when a
/// joint's owner and the world put it there each in their own way.
const SAME_PLACE: f32 = 1e-3;

/// The unanchored parts another side simulates.
#[derive(Debug, Default)]
pub(crate) enum Followed {
    #[default]
    None,
    /// A client's: all but those its server gave it.
    AllBut(BTreeSet<InstanceId>),
    /// A server's: those it gave to clients.
    Only(BTreeSet<InstanceId>),
}

impl Followed {
    pub(crate) fn has(&self, id: InstanceId) -> bool {
        match self {
            Followed::None => false,
            Followed::AllBut(own) => !own.contains(&id),
            Followed::Only(given) => given.contains(&id),
        }
    }

    /// Whether every part but its own is another side's to move, as a client's are.
    pub(crate) fn leaves_the_rest(&self) -> bool {
        matches!(self, Followed::AllBut(_))
    }
}

/// What was last mirrored of one part.
pub(crate) struct Tracked {
    pub(crate) desc: BoxDesc,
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
    pub(crate) world: W,
    pub(crate) tracked: BTreeMap<InstanceId, Tracked>,
    pub(crate) terrain: Option<TerrainBody>,
    /// The terrain's collision group.
    pub(crate) ground_group: Option<u8>,
    /// Meshes the terrain's chunks.
    pub(crate) mesher: Mesher,
    /// How many chunks of the terrain's body have been built.
    pub(crate) terrain_chunk_builds: u64,
    /// The parts water now pushes.
    pub(crate) buoyed: BTreeSet<InstanceId>,
    /// How many points of bodies have been tested against the water, and how many
    /// voxels were read to do it.
    pub(crate) water_points: u64,
    pub(crate) water_reads: u64,
    /// Parts something else simulates.
    pub(crate) claimed: BTreeSet<InstanceId>,
    /// The welds between parts.
    welds: Welds,
    /// Parts welded to one something else moves, in an order they can be placed in:
    /// the part each hangs from, itself, and where it is from that.
    hanging: Vec<(InstanceId, InstanceId, CFrame)>,
    /// The constraints between parts.
    constraints: Constraints,
    /// The older movers, and the joints that turn.
    movers: Movers,
    /// Every part as the tree has it, for queries and touches.
    pub(crate) solids: Solids,
    /// The parts of each `WorldModel` a script asked about, and at which sync it last did.
    pub(crate) models: BTreeMap<InstanceId, (Solids, u64)>,
    /// Which parts touch.
    touches: Touches,
    /// The parts listened to for touches, as of the last step.
    pub(crate) heard: BTreeSet<InstanceId>,
    /// The parts moved relative to what they are welded to since the last sync.
    pub(crate) reseated: BTreeSet<InstanceId>,
    /// The parts whose contacts are wanted, and those of the last step.
    pub(crate) watched: BTreeSet<InstanceId>,
    pub(crate) seen_contacts: Vec<PartContact>,
    /// The unanchored parts held where the tree puts them.
    pub(crate) follows: Followed,
    /// Whether the terrain's body is built only by [`Physics::build_terrain`].
    pub(crate) host_builds_terrain: bool,
    pub(crate) pass: u64,
    /// The pushes of the next step.
    pub(crate) loads: Vec<Load>,
    pub(crate) riders: Vec<Rider>,
    /// The air, where it pushes on parts.
    pub(crate) air: Air,
    /// What the managers of controllers push in this step.
    pub(crate) drives: Vec<Drive>,
    /// How fast each driven wheel now turns.
    pub(crate) wheels: Wheels,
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
    pub fn with_world(mut world: W) -> Self {
        let solids = Solids::default();
        world.share_hulls(Rc::clone(solids.hulls()));
        Physics {
            world,
            tracked: BTreeMap::new(),
            terrain: None,
            ground_group: None,
            mesher: Mesher::new(),
            terrain_chunk_builds: 0,
            buoyed: BTreeSet::new(),
            water_points: 0,
            water_reads: 0,
            claimed: BTreeSet::new(),
            welds: Welds::default(),
            hanging: Vec::new(),
            constraints: Constraints::default(),
            movers: Movers::default(),
            solids,
            models: BTreeMap::new(),
            touches: Touches::default(),
            heard: BTreeSet::new(),
            reseated: BTreeSet::new(),
            watched: BTreeSet::new(),
            seen_contacts: Vec::new(),
            follows: Followed::None,
            host_builds_terrain: false,
            pass: 0,
            loads: Vec::new(),
            riders: Vec::new(),
            air: Air::default(),
            drives: Vec::new(),
            wheels: Wheels::default(),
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

    /// Whether something else simulates the part.
    pub fn is_claimed(&self, id: InstanceId) -> bool {
        self.claimed.contains(&id)
    }

    /// Brings the world up to date with the tree: gravity from `Workspace.Gravity`, a
    /// box for each part under `Workspace`, and no box for a part that has left it.
    /// [`step`](Self::step) does this first; call it alone to query the world before
    /// the first step.
    pub fn sync(&mut self, model: &DataModel) {
        self.pass += 1;
        let pass = self.pass;
        self.solids.refresh(model);
        self.leave_models(model);
        self.world.set_groups(self.solids.groups.masks());
        if let Some(workspace) = model.service("Workspace") {
            self.world.set_gravity(gravity(model));
            let all = model.descendants(workspace).unwrap_or_default();
            // A limb a motor holds to a character goes where that one goes: whoever
            // places jointed parts moves it, and it is no box of its own.
            let welds =
                self.welds
                    .read(model, &all, self.follows.leaves_the_rest(), &self.reseated);
            let mut led = assembly::limbs(&self.claimed, &welds);
            // Of the parts a character claims, only the one with its body is moved by
            // it. The rest, such as a hat, go where they are welded.
            let (moved, idle) = self
                .claimed
                .iter()
                .partition(|id| self.world.contains(BodyId::Instance(**id)));
            led.extend::<BTreeSet<InstanceId>>(moved);
            // Neither is one welded to such a part.
            let plain: Vec<_> = welds.iter().filter(|weld| !weld.motor).copied().collect();
            self.hanging = if plain.is_empty() {
                Vec::new()
            } else {
                assembly::followers(&led, &idle, &plain)
            };
            led.extend(&self.claimed);
            led.extend(self.hanging.iter().map(|(_, part, _)| *part));
            let mut parts = BTreeMap::new();
            let mut order = Vec::new();
            for id in &all {
                if led.contains(id) {
                    continue;
                }
                let Some(part) = self.solids.part(*id).copied() else {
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
            let turned: BTreeSet<InstanceId> = welds
                .iter()
                .filter(|weld| weld.motor)
                .flat_map(|weld| weld.parts)
                .collect();
            for group in &groups {
                self.mirror(model, &parts, &group.members, &turned);
            }
            for id in order {
                if !grouped.contains(&id) {
                    self.mirror(model, &parts, &[(id, CFrame::IDENTITY)], &turned);
                }
            }
            self.constraints
                .read(model, &all, &mut self.world, &self.claimed);
            self.movers.read(
                model,
                workspace,
                &mut self.world,
                &self.claimed,
                &self.wheels,
            );
            // A character is in the group its root part is in.
            for id in &self.claimed {
                if self.world.contains(BodyId::Instance(*id)) {
                    let group = self.solids.part(*id).and_then(|part| part.desc.group);
                    self.world.set_group(BodyId::Instance(*id), group);
                }
            }
        }
        self.reseated.clear();
        let terrain = terrain_of(model);
        // Once the body is there, a sync builds at most so many chunks again; a body
        // that is not there yet is built whole. A host that builds the body itself
        // has none built here.
        let host = self.host_builds_terrain;
        let new = !terrain.is_some_and(|id| self.world.contains(BodyId::Instance(id)));
        self.sync_terrain(model, terrain, &mut |built| {
            !host && (new || built < TERRAIN_CHUNKS_PER_SYNC)
        });
        if let Some(id) = terrain {
            let group = collision::group_of(model, id);
            self.ground_group = self.solids.groups.number(&group);
            self.world
                .set_group(BodyId::Instance(id), self.ground_group);
        }
        let world = &mut self.world;
        self.tracked.retain(|id, tracked| {
            let keep = tracked.seen == pass;
            if !keep {
                world.remove(BodyId::Instance(*id));
            }
            keep
        });
        self.world.set_riders(&self.riders);
    }

    /// Brings one body up to date with the tree: the parts welded into it, the root
    /// first, each with where it is from the root.
    fn mirror(
        &mut self,
        model: &DataModel,
        parts: &BTreeMap<InstanceId, Part>,
        members: &[(InstanceId, CFrame)],
        turned: &BTreeSet<InstanceId>,
    ) {
        let root = members[0].0;
        let lone = members.len() == 1;
        // A part a script moved takes the whole body along.
        let moved = members.iter().find_map(|(id, offset)| {
            let last = self.tracked.get(id)?;
            let now = parts[id].desc.cframe;
            // One moved in its body was not moved with it, and where a motor's owner
            // puts a part is where it is but for the last digit.
            let same = last.placed == now
                || (!lone && self.reseated.contains(id))
                || (turned.contains(id) && near(&last.placed, &now));
            (!same).then(|| {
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
            // The surface of an anchored part given a velocity moves; the part stays.
            for (id, _) in members {
                let [linear, angular] = parts[id].belt;
                self.world.set_belt((*id).into(), linear, angular);
            }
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

    /// One scheduler step of physics: [`sync`](Self::sync), simulate `dt` seconds in
    /// [`substeps`](Self::substeps) equal parts, write each moved unanchored part's
    /// transform to its `CFrame`, and destroy each unanchored part that fell below
    /// `Workspace.FallenPartsDestroyHeight`.
    ///
    /// The writes and the destruction queue their signals; the caller flushes them as
    /// it does for any other change.
    pub fn step(&mut self, model: &mut DataModel, dt: f64) {
        self.solids.refresh(model);
        for motor in std::mem::take(&mut self.solids.turning) {
            if turn_motor(model, motor) {
                self.solids.turning.insert(motor);
            }
        }
        self.turn_wheels(model, dt as f32);
        self.sync(model);
        for (weld, offset) in self.welds.took.drain(..) {
            // Fails only for a weld already gone, which needs nothing more.
            let _ = model.set_unchecked_quietly(weld, assembly::HELD_AT, Value::CFrame(offset));
        }
        self.buoy();
        self.read_air(model);
        self.read_controllers(model);
        self.heard = touch::listened(model);
        self.seen_contacts.clear();
        let part = (dt / f64::from(self.substeps)) as f32;
        for substep in 0..self.substeps {
            self.constraints.solve(&mut self.world, part);
            self.movers.solve(&mut self.world, part);
            self.drive(part);
            self.press_on();
            self.blow(part);
            self.world.step(part);
            self.note_contacts(f64::from(substep + 1) * f64::from(part));
        }
        self.loads.clear();
        self.movers.tell(model, &self.world);
        let floor = model.service("Workspace").and_then(|workspace| {
            let read = model.read(workspace);
            let height = read.any_number("FallenPartsDestroyHeight");
            let height = height.filter(|_| read.flag("FallHeightEnabled", true));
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
                self.touches
                    .fly(*id, tracked.placed, now, tracked.desc.size);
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
            destroy_fallen(model, id);
        }
        self.place_hanging(model);
    }

    /// Notes who struck whom in the part of a step just made, `time` seconds into it.
    fn note_contacts(&mut self, time: f64) {
        if self.heard.is_empty() && self.watched.is_empty() {
            return;
        }
        // A character's capsule stands for no part: its limbs are what touches.
        let part = |body: BodyId| match body {
            BodyId::Instance(id) if !self.claimed.contains(&id) => Some(id),
            _ => None,
        };
        let wanted = |body: BodyId| {
            part(body).is_some_and(|id| self.heard.contains(&id) || self.watched.contains(&id))
        };
        for contact in self.world.contacts(&wanted) {
            let [Some(one), Some(two)] = contact.bodies.map(part) else {
                continue;
            };
            if self.heard.contains(&one) || self.heard.contains(&two) {
                self.touches.strike(one, two);
            }
            if self.watched.contains(&one) || self.watched.contains(&two) {
                self.seen_contacts.push(PartContact {
                    parts: [one, two],
                    time,
                    point: contact.point,
                    normal: contact.normal,
                    velocity: contact.velocity,
                    area: contact.area,
                });
            }
        }
    }

    /// Finds which parts began or ceased to touch since the last time and queues
    /// `Touched` and `TouchEnded` for whoever listens. The host calls it once a step,
    /// when every part, the limbs of characters among them, is where the step put it.
    pub fn touch(&mut self, model: &mut DataModel) {
        self.solids.refresh(model);
        let terrain = terrain_of(model);
        let world = &self.world;
        let around = Around {
            limbs: &self.claimed,
            terrain,
            on_ground: &|solid, within| {
                let ground = terrain.map(BodyId::Instance);
                ground.is_some_and(|ground| world.is_near(ground, &solid.form(), within))
            },
        };
        self.solids
            .touch(model, &mut self.touches, &self.heard, &around);
    }

    /// Whether anything listens for touches, so that [`touch`](Self::touch) has work.
    pub fn is_heard(&self) -> bool {
        !self.heard.is_empty()
    }
}

/// Whether two places are one but for rounding.
fn near(one: &CFrame, two: &CFrame) -> bool {
    let numbers = |at: &CFrame| {
        let turn = at.rotation.into_iter().flatten();
        at.position.into_iter().chain(turn).collect::<Vec<f32>>()
    };
    let (one, two) = (numbers(one), numbers(two));
    one.iter()
        .zip(&two)
        .all(|(a, b)| (a - b).abs() <= SAME_PLACE)
}

/// Destroys a part that fell out of the world, and each model it leaves with no part.
fn destroy_fallen(model: &mut DataModel, id: InstanceId) {
    let mut holder = model.parent(id).ok().flatten();
    // Fails only for an instance already gone, which needs nothing more.
    let _ = model.destroy(id);
    while let Some(above) = holder {
        if model.class_name(above).ok().as_deref() != Some("Model") {
            return;
        }
        let below = model.descendants(above).unwrap_or_default();
        if below
            .iter()
            .any(|id| model.is_a(*id, crate::solids::PART_CLASS) == Ok(true))
        {
            return;
        }
        holder = model.parent(above).ok().flatten();
        let _ = model.destroy(above);
    }
}
