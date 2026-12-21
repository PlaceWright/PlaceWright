//! Mirrors the parts under `Workspace` into a physics world and steps it.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_terrain::Grid;

use crate::material;
use crate::rapier::RapierWorld;
use crate::terrain::{self, TerrainMaterials};
use crate::world::{BodyId, BoxDesc, Motion, PhysicsWorld, Surface};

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

/// What was last mirrored of one part.
struct Tracked {
    desc: BoxDesc,
    /// The sync pass that last saw the part.
    seen: u64,
    /// The velocities last read from the tree or written to it: any other value
    /// there is a script's.
    linear: Option<[f32; 3]>,
    angular: Option<[f32; 3]>,
}

/// What was last mirrored of the terrain.
#[derive(Debug)]
struct TerrainBody {
    id: InstanceId,
    /// The grid's bytes as last read: the body is built again only when they change.
    bytes: Rc<[u8]>,
    /// The grid, if the bytes read as one.
    grid: Option<Rc<Grid>>,
}

/// A physics world kept in step with one `DataModel`.
///
/// Every instance under `Workspace` whose class derives from `BasePart` is a box in the
/// world, from its `CFrame`, `Size`, `Anchored`, `CanCollide` and
/// `CustomPhysicalProperties`. An anchored part is fixed; an unanchored one is
/// simulated, and its `CFrame` is written back after each step.
///
/// The `Terrain` under `Workspace` is one fixed body: the surface of the voxel grid
/// its `SmoothGrid` holds, one surface of triangles for each chunk and material,
/// each made of that material. Water is no part of it.
#[derive(Debug)]
pub struct Physics<W: PhysicsWorld = RapierWorld> {
    world: W,
    tracked: BTreeMap<InstanceId, Tracked>,
    terrain: Option<TerrainBody>,
    /// How many times the terrain's body has been built.
    terrain_builds: u64,
    /// Parts something else simulates.
    claimed: BTreeSet<InstanceId>,
    /// Whether unanchored parts are held where the tree puts them.
    follows: bool,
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
            terrain_builds: 0,
            claimed: BTreeSet::new(),
            follows: false,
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
        Some(TerrainMaterials::new(
            terrain.id,
            Rc::clone(terrain.grid.as_ref()?),
        ))
    }

    /// How many times the terrain's body has been built: once for each change of its
    /// grid's bytes that [`sync`](Self::sync) has seen.
    pub fn terrain_builds(&self) -> u64 {
        self.terrain_builds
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
        self.follows = true;
    }

    /// Whether something else simulates the part.
    pub fn is_claimed(&self, id: InstanceId) -> bool {
        self.claimed.contains(&id)
    }

    /// Casts a ray among the bodies that belong to instances, as
    /// `Workspace:Raycast` does: from `origin` along `direction`, whose length is how
    /// far the ray reaches. `skip` says yes for a part the ray passes through. Bodies
    /// are where the last step left them, and only bodies that collide are seen.
    pub fn cast_ray(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        skip: &dyn Fn(InstanceId) -> bool,
    ) -> Option<PartHit> {
        let reach = direction.iter().map(|d| d * d).sum::<f32>().sqrt();
        let skip_body = |body: BodyId| match body {
            BodyId::Instance(part) => skip(part),
            BodyId::Free(_) => true,
        };
        let hit = self
            .world
            .cast_ray_where(origin, direction, reach, &skip_body)?;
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

    /// Brings the world up to date with the tree: gravity from `Workspace.Gravity`, a
    /// box for each part under `Workspace`, and no box for a part that has left it.
    /// [`step`](Self::step) does this first; call it alone to query the world before
    /// the first step.
    pub fn sync(&mut self, model: &DataModel) {
        self.pass += 1;
        let pass = self.pass;
        if let Some(workspace) = model.service("Workspace") {
            if let Ok(Value::Number(gravity)) = model.get(workspace, "Gravity") {
                self.world.set_gravity(gravity as f32);
            }
            let all = model.descendants(workspace).unwrap_or_default();
            // A part a joint holds to another goes where that one goes: whoever
            // places jointed parts moves it, and it is no box of its own.
            let held: BTreeSet<InstanceId> =
                all.iter().filter_map(|id| held_part(model, *id)).collect();
            for id in all {
                if self.claimed.contains(&id) || held.contains(&id) {
                    continue;
                }
                let Some(mut desc) = describe(model, id) else {
                    continue;
                };
                if self.follows {
                    desc.motion = Motion::Fixed;
                }
                let tracked = match self.tracked.get_mut(&id) {
                    Some(tracked) => {
                        tracked.seen = pass;
                        if tracked.desc != desc {
                            tracked.desc = desc;
                            self.world.set_box(id.into(), &desc);
                        }
                        tracked
                    }
                    None => {
                        self.world.set_box(id.into(), &desc);
                        self.tracked.entry(id).or_insert(Tracked {
                            desc,
                            seen: pass,
                            linear: None,
                            angular: None,
                        })
                    }
                };
                // A velocity a script set is the body's from now on. One that was
                // never read is taken only if it is not zero, so a part at rest that
                // is replaced keeps what it was doing.
                if desc.motion == Motion::Dynamic {
                    let body = BodyId::Instance(id);
                    let read = |name: &str| match model.get(id, name) {
                        Ok(Value::Vector3(v)) if v.iter().all(|n| n.is_finite()) => Some(v),
                        _ => None,
                    };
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
        }
        let terrain = model.service("Workspace").and_then(|workspace| {
            model
                .find_first_child_of_class(workspace, TERRAIN_CLASS)
                .ok()
                .flatten()
        });
        self.sync_terrain(model, terrain);
        let world = &mut self.world;
        self.tracked.retain(|id, tracked| {
            let keep = tracked.seen == pass;
            if !keep {
                world.remove(BodyId::Instance(*id));
            }
            keep
        });
    }

    /// Gives the terrain the body of its grid, built again only when the grid's bytes
    /// have changed. Bytes that do not read as a grid leave it with no body.
    fn sync_terrain(&mut self, model: &DataModel, terrain: Option<InstanceId>) {
        let Some(id) = terrain else {
            if let Some(gone) = self.terrain.take() {
                self.world.remove(gone.id.into());
            }
            return;
        };
        let bytes: Rc<[u8]> = match model.get(id, TERRAIN_GRID) {
            Ok(Value::Bytes(bytes)) => bytes,
            _ => Rc::from(&[][..]),
        };
        if let Some(last) = &self.terrain {
            if last.id == id && (Rc::ptr_eq(&last.bytes, &bytes) || last.bytes == bytes) {
                return;
            }
            self.world.remove(last.id.into());
        }
        self.terrain_builds += 1;
        let grid = Grid::decode(&bytes).ok().map(Rc::new);
        if let Some(grid) = &grid {
            self.world.set_meshes(id.into(), terrain::meshes(grid));
        }
        self.terrain = Some(TerrainBody { id, bytes, grid });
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
        let part = (dt / f64::from(self.substeps)) as f32;
        for _ in 0..self.substeps {
            self.world.step(part);
        }
        let floor = model
            .service("Workspace")
            .and_then(|workspace| model.get(workspace, "FallenPartsDestroyHeight").ok())
            .and_then(|value| match value {
                Value::Number(height) => Some(height as f32),
                _ => None,
            });
        let mut fallen = Vec::new();
        for (id, tracked) in &mut self.tracked {
            if tracked.desc.motion != Motion::Dynamic {
                continue;
            }
            let Some(now) = self.world.transform(BodyId::Instance(*id)) else {
                continue;
            };
            if !now.position.iter().all(|n| n.is_finite()) {
                continue;
            }
            if floor.is_some_and(|floor| now.position[1] < floor) {
                fallen.push(*id);
                continue;
            }
            if now != tracked.desc.cframe
                && model.set_quietly(*id, "CFrame", Value::CFrame(now)).is_ok()
            {
                tracked.desc.cframe = now;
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
    }
}

/// The part an instance holds to another, if it is an enabled `Motor6D` between two
/// parts: its `Part1`.
fn held_part(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    if !model.is_a(id, JOINT_CLASS).ok()? || model.get(id, "Enabled") == Ok(Value::Bool(false)) {
        return None;
    }
    let part = |name: &str| match model.get(id, name) {
        Ok(Value::Instance(Some(part))) if model.is_a(part, PART_CLASS).unwrap_or(false) => {
            Some(part)
        }
        _ => None,
    };
    let (part0, part1) = (part("Part0")?, part("Part1")?);
    (part0 != part1).then_some(part1)
}

/// The box of a part, or nothing for an instance that is not a simulated part.
fn describe(model: &DataModel, id: InstanceId) -> Option<BoxDesc> {
    if !model.is_a(id, PART_CLASS).ok()? || model.is_a(id, TERRAIN_CLASS).ok()? {
        return None;
    }
    let Value::CFrame(cframe) = model.get(id, "CFrame").ok()? else {
        return None;
    };
    let Value::Vector3(size) = model.get(id, "Size").ok()? else {
        return None;
    };
    let flag = |name: &str, default: bool| match model.get(id, name) {
        Ok(Value::Bool(flag)) => flag,
        _ => default,
    };
    let surface = match model.get(id, "CustomPhysicalProperties") {
        Ok(Value::PhysicalProperties(Some(custom))) => Surface {
            density: custom.density,
            friction: custom.friction,
            elasticity: custom.elasticity,
            friction_weight: custom.friction_weight,
            elasticity_weight: custom.elasticity_weight,
        },
        _ => match model.get(id, "Material") {
            Ok(Value::Enum(item)) => model
                .class_db()
                .enum_item("Material", item.value)
                .map_or(Surface::PLASTIC, |item| material::surface(&item.name)),
            _ => Surface::PLASTIC,
        },
    };
    Some(BoxDesc {
        cframe,
        size,
        shape: PartShape::of(model, id),
        motion: if flag("Anchored", false) {
            Motion::Fixed
        } else {
            Motion::Dynamic
        },
        collides: flag("CanCollide", true),
        surface,
    })
}
