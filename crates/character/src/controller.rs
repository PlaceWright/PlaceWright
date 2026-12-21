//! The movement of every character in the tree: walking, jumping, falling, staying
//! upright, and the `Humanoid`'s states and signals.
//!
//! This is the client's half: it is the simulation of a player's own character. It
//! makes no character and removes none.
//!
//! A character is a `Humanoid` whose parent, other than `Workspace` itself, holds a
//! part named `HumanoidRootPart`. Its body in the physics world is one upright
//! capsule about the root part. The capsule does not stand on the floor: it is held
//! `HipHeight` above it, as the root part of a character is, so the legs are no part of
//! what collides and a low step is walked up.
//!
//! A living character another side moves has the same capsule, held where its root
//! part is: solid to the characters moved here, as Roblox's characters are to each
//! other, and moved only by that side's word.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_physics::{
    BodyId, CapsuleDesc, GroundHit, Motion, Physics, PhysicsWorld, Surface, TerrainMaterials,
    TerrainWater,
};

/// How far the capsule reaches above the root part, in studs: room for a head.
pub const HEAD_ROOM: f32 = 1.0;

/// How fast the horizontal velocity changes on the floor, in studs per second squared.
pub const GROUND_ACCELERATION: f32 = 120.0;

/// How fast the horizontal velocity changes in the air, in studs per second squared.
pub const AIR_ACCELERATION: f32 = 60.0;

/// How fast a character turns to face the way it walks, in radians per second.
pub const TURN_RATE: f32 = 4.0 * std::f32::consts::PI;

/// How fast an error in the standing height is taken out, per second: each second the
/// error would shrink by this many times its size.
pub const HEIGHT_GAIN: f32 = 20.0;

/// How far above its standing height a character that was on the floor still counts
/// as on it, in studs. Keeps it down over a step or the brow of a slope.
pub const STICK_DISTANCE: f32 = 0.5;

/// How far above its standing height a falling character lands, at least, in studs.
const LAND_DISTANCE: f32 = 0.05;

/// The upward speed above which a character in the air is rising and cannot land, in
/// studs per second.
const RISING_SPEED: f32 = 1.0;

/// The steepest floor the height is steered along ahead of time, as the upward part
/// of its normal. Steeper ones, such as the corner of a step, are left to the gain.
const STEER_NORMAL: f32 = 0.5;

/// The flattest floor, as the upward part of its normal, that must also lie under the
/// middle of the character to hold it. A flatter one holds it wherever it touches. This
/// is what tells a slope from the edge of a ledge, which the capsule touches the same
/// way.
const EDGE_NORMAL: f32 = 0.95;

/// An error in the standing height too small to act on, in studs. Without it the
/// arithmetic of the sweep keeps a standing character moving by hairs.
const HEIGHT_SLACK: f32 = 0.001;

/// How far under the water's surface the centre of a swimming character's root part
/// floats, in studs. A character whose root part's centre is this deep starts to
/// swim, and one whose centre comes out of the water stops.
pub const FLOAT_DEPTH: f32 = 1.0;

/// How fast a swimming character moves, as a share of its `WalkSpeed`.
pub const SWIM_SPEED: f32 = 1.0;

/// How fast a swimming character's velocity changes, in studs per second squared.
pub const SWIM_ACCELERATION: f32 = 60.0;

/// How fast a swimming character rises or sinks to its floating depth, in studs per
/// second for each stud it is off, and never faster than it swims.
pub const FLOAT_GAIN: f32 = 4.0;

/// How far below its floating depth a swimming character may be, in studs, and still
/// jump out of the water. Deeper, a jump swims up.
pub const JUMP_OUT_DEPTH: f32 = 0.5;

/// The number of `Water` in `Enum.Material`: a swimming character's `FloorMaterial`.
const WATER_MATERIAL: u32 = 2048;

/// A change of speed `Running` reports, in studs per second.
const SPEED_STEP: f32 = 0.1;

/// A speed that counts as standing still, in studs per second.
const STILL_SPEED: f32 = 0.01;

/// The class every part derives from.
const PART_CLASS: &str = "BasePart";

/// The capsule of a character, from its root part and its hip height.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    radius: f32,
    height: f32,
    /// How far the underside of the capsule is held above the floor.
    float: f32,
    /// The centre of the root part, measured up from the centre of the capsule.
    root_offset: f32,
}

/// What the controller keeps of one character between steps.
#[derive(Debug)]
struct Body {
    /// The `Model`, or whatever holds the `Humanoid`.
    character: InstanceId,
    root: InstanceId,
    shape: Shape,
    /// The turn about the vertical, in radians. Zero looks along -Z.
    yaw: f32,
    state: HumanoidState,
    /// The `CFrame` last written to the root part. Any other value is a script's.
    written: Option<CFrame>,
    /// The speed `Running` last reported.
    reported_speed: f32,
    /// Whether the body's gravity is off, as it is while the height is held.
    weightless: bool,
    /// The states entered since [`Characters::take_entered`] was last called.
    entered: Vec<HumanoidState>,
}

/// What is under a character.
#[derive(Clone, Copy)]
struct Floor {
    /// How far the character is above its standing height. Negative if below.
    above: f32,
    normal: [f32; 3],
    body: BodyId,
}

/// The controller of every character under `Workspace`.
#[derive(Default)]
pub struct Characters {
    bodies: BTreeMap<InstanceId, Body>,
    /// The living characters another side moves, by root part: each is held as a
    /// fixed capsule where its root part is.
    held: BTreeMap<InstanceId, Shape>,
    /// Says whether a character is this controller's to move, if not all are.
    only: Option<Only>,
}

/// Says whether the character, the instance that holds a `Humanoid`, is moved here.
type Only = Box<dyn Fn(&DataModel, InstanceId) -> bool>;

impl std::fmt::Debug for Characters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Characters")
            .field("bodies", &self.bodies)
            .finish_non_exhaustive()
    }
}

fn number(model: &DataModel, id: InstanceId, name: &str, default: f32) -> f32 {
    match model.get(id, name) {
        Ok(Value::Number(n)) if n.is_finite() => n as f32,
        Ok(Value::Int(n)) => n as f32,
        _ => default,
    }
}

fn flag(model: &DataModel, id: InstanceId, name: &str, default: bool) -> bool {
    match model.get(id, name) {
        Ok(Value::Bool(flag)) => flag,
        _ => default,
    }
}

fn cframe_of(model: &DataModel, part: InstanceId) -> Option<CFrame> {
    match model.get(part, "CFrame") {
        Ok(Value::CFrame(cframe)) => Some(cframe),
        _ => None,
    }
}

/// The upright frame at `position` turned by `yaw`.
fn upright(position: [f32; 3], yaw: f32) -> CFrame {
    let (sin, cos) = yaw.sin_cos();
    CFrame {
        position,
        rotation: [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]],
    }
}

/// The turn that looks along a direction over the ground, if it has one.
fn yaw_towards(x: f32, z: f32) -> Option<f32> {
    ((x * x + z * z).sqrt() > 1e-4).then(|| (-x).atan2(-z))
}

/// `from` moved towards `to` by at most `step`, the short way round.
fn turn_towards(from: f32, to: f32, step: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let difference = (to - from + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
    if difference.abs() <= step {
        to
    } else {
        from + step.copysign(difference)
    }
}

/// The capsule of a character with that root part and `Humanoid`.
fn shape_of(model: &DataModel, character: InstanceId, hum: InstanceId, root: InstanceId) -> Shape {
    let size = match model.get(root, "Size") {
        Ok(Value::Vector3(size)) if size.iter().all(|n| n.is_finite()) => size,
        _ => crate::build::ROOT_PART_SIZE,
    };
    let radius = (size[0] / 2.0).max(0.1);
    let height = (size[1] + HEAD_ROOM).max(radius * 2.0);
    let mut float = number(model, hum, "HipHeight", 0.0);
    // An R6 character stands on its legs as well: its hip height is measured from
    // their top.
    if matches!(model.get(hum, "RigType"), Ok(Value::Enum(item)) if item.value == 0) {
        if let Ok(Some(leg)) = model.find_first_child(character, "Left Leg") {
            if let Ok(Value::Vector3(leg)) = model.get(leg, "Size") {
                float += leg[1];
            }
        }
    }
    Shape {
        radius,
        height,
        float: float.max(0.0),
        // The undersides of the capsule and of the root part are level.
        root_offset: (size[1] - height) / 2.0,
    }
}

/// The characters under `Workspace`: each `Humanoid` with what holds it and its root
/// part.
fn find(model: &DataModel) -> Vec<(InstanceId, InstanceId, InstanceId)> {
    let Some(workspace) = model.service("Workspace") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut roots = BTreeSet::new();
    for id in model.descendants(workspace).unwrap_or_default() {
        if !model.is_a(id, CLASS).unwrap_or(false) {
            continue;
        }
        let Ok(Some(character)) = model.parent(id) else {
            continue;
        };
        if character == workspace {
            continue;
        }
        let Ok(Some(root)) = model.find_first_child(character, ROOT_PART_NAME) else {
            continue;
        };
        // One body for a root part: a second `Humanoid` beside the first moves nothing.
        if model.is_a(root, PART_CLASS).unwrap_or(false) && roots.insert(root) {
            found.push((id, character, root));
        }
    }
    found
}

impl Characters {
    /// A controller of no characters yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Leaves some characters to another simulation. `mine` is asked each step about
    /// each character, the instance that holds a `Humanoid`, and says whether this
    /// controller moves it. One it does not move gets no body here and nothing of it
    /// is written; its parts are still kept from physics, so they stay where the
    /// other simulation's word puts them.
    ///
    /// A client moves only its own player's character, and a game server only the
    /// characters no client moves.
    pub fn move_only(&mut self, mine: impl Fn(&DataModel, InstanceId) -> bool + 'static) {
        self.only = Some(Box::new(mine));
    }

    /// How many characters are being moved.
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    /// Whether no character is being moved.
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Whether the `Humanoid` is one being moved.
    pub fn controls(&self, humanoid: InstanceId) -> bool {
        self.bodies.contains_key(&humanoid)
    }

    /// The states each `Humanoid` being moved has entered since the last call, in
    /// the order entered. A client tells its server these, so that the server's copy
    /// passes through every state, the one-step `Jumping` included, however many
    /// steps a frame runs.
    pub fn take_entered(&mut self) -> Vec<(InstanceId, HumanoidState)> {
        let mut entered = Vec::new();
        for (humanoid, body) in &mut self.bodies {
            entered.extend(body.entered.drain(..).map(|state| (*humanoid, state)));
        }
        entered
    }

    /// One scheduler step of the simulation, characters included. The host calls this
    /// where it would call [`Physics::step`]:
    ///
    /// 1. [`drive`](Self::drive): what scripts asked of each `Humanoid` becomes the
    ///    velocity of its body.
    /// 2. [`Physics::step`]: the world moves.
    /// 3. [`settle`](Self::settle): each root part is put where its body now is.
    ///
    /// Driving comes first so that a `Move` or a jump asked for in this step's
    /// `Stepped` moves the character in this step, and settling last so that the root
    /// part and every other part are where the same moment of the world has them.
    pub fn step<W: PhysicsWorld>(
        &mut self,
        model: &mut DataModel,
        physics: &mut Physics<W>,
        dt: f64,
    ) {
        self.drive(model, physics, dt);
        physics.step(model, dt);
        self.settle(model, physics);
    }

    /// Before the world steps: finds the characters, gives each a body, and turns what
    /// its `Humanoid` was asked into the body's velocity. Changes of state and the
    /// signals that go with them are queued here.
    pub fn drive<W: PhysicsWorld>(
        &mut self,
        model: &mut DataModel,
        physics: &mut Physics<W>,
        dt: f64,
    ) {
        let mut found = find(model);

        // No part of a character is a box of its own: the capsule is its whole body.
        // A dead character is let go: only its root part is kept from the world.
        let mut claimed = BTreeSet::new();
        for (humanoid, character, root) in &found {
            if humanoid::state(model, *humanoid) == HumanoidState::Dead {
                claimed.insert(*root);
                continue;
            }
            for part in model.descendants(*character).unwrap_or_default() {
                if model.is_a(part, PART_CLASS).unwrap_or(false) {
                    claimed.insert(part);
                }
            }
        }
        physics.set_claimed(claimed);
        let mut others = Vec::new();
        if let Some(mine) = &self.only {
            let (ours, theirs): (Vec<_>, Vec<_>) = found
                .into_iter()
                .partition(|(_, character, _)| mine(model, *character));
            found = ours;
            others = theirs;
        }

        let alive: BTreeSet<InstanceId> = found.iter().map(|(humanoid, _, _)| *humanoid).collect();
        self.bodies.retain(|humanoid, body| {
            let keep = alive.contains(humanoid);
            if !keep {
                physics.world_mut().remove(BodyId::Instance(body.root));
            }
            keep
        });
        self.hold(model, physics.world_mut(), &others);
        push_loose(model, physics, &others, dt as f32);

        let gravity = model.service("Workspace").map_or(196.2, |workspace| {
            number(model, workspace, "Gravity", 196.2)
        });
        let tick = Tick {
            gravity,
            dt: dt as f32,
            terrain: physics.terrain_materials(),
            water: physics.terrain_water(),
        };
        for (humanoid, character, root) in found {
            if humanoid::state(model, humanoid) == HumanoidState::Dead {
                self.let_go(model, physics.world_mut(), humanoid);
                continue;
            }
            self.adopt(model, physics.world_mut(), humanoid, character, root);
            if let Some(body) = self.bodies.get_mut(&humanoid) {
                drive_one(model, physics.world_mut(), humanoid, body, &tick);
            }
        }
    }

    /// Holds each living character another side moves as a fixed capsule where its
    /// root part is, and lets go of those that are gone or dead.
    fn hold<W: PhysicsWorld>(
        &mut self,
        model: &DataModel,
        world: &mut W,
        others: &[(InstanceId, InstanceId, InstanceId)],
    ) {
        let mut living = BTreeSet::new();
        for (humanoid, character, root) in others {
            if humanoid::state(model, *humanoid) == HumanoidState::Dead {
                continue;
            }
            let Some(cframe) = cframe_of(model, *root) else {
                continue;
            };
            living.insert(*root);
            let shape = shape_of(model, *character, *humanoid, *root);
            let [x, y, z] = cframe.position;
            let centre = [x, y - shape.root_offset, z];
            let id = BodyId::Instance(*root);
            if self.held.get(root) == Some(&shape) && world.contains(id) {
                world.set_transform(id, CFrame::from_position(centre));
            } else {
                let mut desc = CapsuleDesc::new(centre, shape.radius, shape.height);
                desc.motion = Motion::Fixed;
                world.set_capsule(id, &desc);
                self.held.insert(*root, shape);
            }
        }
        let moved: BTreeSet<InstanceId> = self.bodies.values().map(|body| body.root).collect();
        self.held.retain(|root, _| {
            let keep = living.contains(root);
            // One that is now moved here keeps the body it was given.
            if !keep && !moved.contains(root) {
                world.remove(BodyId::Instance(*root));
            }
            keep
        });
    }

    /// Stops moving a character whose `Humanoid` is dead: the change of state is
    /// announced, it walks nowhere, and its body leaves the world. Its root part
    /// stays where it died; its other parts are the world's own from now on.
    fn let_go<W: PhysicsWorld>(
        &mut self,
        model: &mut DataModel,
        world: &mut W,
        humanoid: InstanceId,
    ) {
        let Some(body) = self.bodies.get_mut(&humanoid) else {
            return;
        };
        if body.state == HumanoidState::Dead {
            return;
        }
        enter(model, humanoid, body, HumanoidState::Dead);
        let _ = model.set_unchecked(humanoid, "MoveDirection", Value::Vector3([0.0; 3]));
        world.remove(BodyId::Instance(body.root));
        body.written = None;
    }

    /// Makes or mends the body of one character: a new character gets a capsule, one
    /// whose root part was changed for another or whose size changed gets a new one
    /// where it stands, and one whose root part a script moved is moved with it.
    fn adopt<W: PhysicsWorld>(
        &mut self,
        model: &DataModel,
        world: &mut W,
        humanoid: InstanceId,
        character: InstanceId,
        root: InstanceId,
    ) {
        let Some(cframe) = cframe_of(model, root) else {
            return;
        };
        let shape = shape_of(model, character, humanoid, root);
        let look = cframe.look_vector();

        if let Some(body) = self.bodies.get_mut(&humanoid) {
            let id = BodyId::Instance(body.root);
            let moved = body.written != Some(cframe);
            if body.root == root && body.shape == shape && world.contains(id) {
                if moved {
                    let centre = [
                        cframe.position[0],
                        cframe.position[1] - shape.root_offset,
                        cframe.position[2],
                    ];
                    world.set_transform(id, CFrame::from_position(centre));
                    body.yaw = yaw_towards(look[0], look[2]).unwrap_or(body.yaw);
                    body.written = Some(cframe);
                }
                return;
            }
            // Another root part or another size: a new capsule that keeps the speed.
            let velocity = world.linear_velocity(id);
            world.remove(id);
            body.character = character;
            body.root = root;
            body.shape = shape;
            body.weightless = false;
            body.written = Some(cframe);
            body.yaw = yaw_towards(look[0], look[2]).unwrap_or(body.yaw);
            add_capsule(world, root, &shape, &cframe);
            if let Some(velocity) = velocity {
                world.set_linear_velocity(BodyId::Instance(root), velocity);
            }
            return;
        }

        add_capsule(world, root, &shape, &cframe);
        self.bodies.insert(
            humanoid,
            Body {
                character,
                root,
                shape,
                yaw: yaw_towards(look[0], look[2]).unwrap_or(0.0),
                state: humanoid::state(model, humanoid),
                written: Some(cframe),
                reported_speed: 0.0,
                weightless: false,
                entered: Vec::new(),
            },
        );
    }

    /// After the world has stepped: writes where each body now is to its root part's
    /// `CFrame`, upright and turned the way the character faces. No event is queued,
    /// as for any part the simulation moves.
    pub fn settle<W: PhysicsWorld>(&mut self, model: &mut DataModel, physics: &Physics<W>) {
        for body in self.bodies.values_mut() {
            let Some(now) = physics.world().transform(BodyId::Instance(body.root)) else {
                continue;
            };
            let [x, y, z] = now.position;
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                continue;
            }
            let cframe = upright([x, y + body.shape.root_offset, z], body.yaw);
            if body.written != Some(cframe)
                && model
                    .set_quietly(body.root, "CFrame", Value::CFrame(cframe))
                    .is_ok()
            {
                // What is kept is what the tree holds, so that only a script's own
                // write reads as a move.
                body.written = cframe_of(model, body.root);
            }
            // The root part's velocity, for scripts to read and for the client to
            // tell its server.
            if let Some(velocity) = physics.world().linear_velocity(BodyId::Instance(body.root)) {
                if velocity.iter().all(|n| n.is_finite()) {
                    let value = Value::Vector3(velocity);
                    let _ = model.set_quietly(body.root, humanoid::ROOT_VELOCITY, value);
                }
            }
        }
    }
}

/// How far ahead of a character another side moves a loose part is pushed, in studs,
/// and how many seconds of its walking speed are added to that. The character stops
/// against where its own side last saw the part, which is behind where this side has
/// it by the time the word took to cross.
const PUSH_REACH: f32 = 0.25;
const PUSH_LEAD: f32 = 0.05;

/// How far above the floor the lower sweep for loose parts is made, in studs.
const FEET_CLEARANCE: f32 = 0.2;

/// How much faster than the character walks a part it pushes is sent ahead, so that
/// the part keeps ahead of it once rolling or sliding has taken its share.
const PUSH_AHEAD: f32 = 1.5;

/// The most force a walking character pushes a loose part with, in mass times studs
/// per second squared: about what moves a 4 stud plastic block over plastic at a
/// walk, and leaves a much larger one where it is.
pub const PUSH_FORCE: f32 = 20000.0;

/// Pushes the loose parts each living character another side moves walks into.
///
/// Such a character is a fixed capsule here, put where its own side says, and that
/// side holds the loose parts still where this side last told it: its character
/// stops against them and never presses into them. So the push is this side's: a
/// moving part just ahead of the capsule, along the way the character walks, is
/// brought towards a little more than its walking speed by at most [`PUSH_FORCE`].
fn push_loose<W: PhysicsWorld>(
    model: &DataModel,
    physics: &mut Physics<W>,
    others: &[(InstanceId, InstanceId, InstanceId)],
    dt: f32,
) {
    for (humanoid, character, root) in others {
        if humanoid::state(model, *humanoid) == HumanoidState::Dead {
            continue;
        }
        let shape = shape_of(model, *character, *humanoid, *root);
        let Ok(Value::Vector3(way)) = model.get(*humanoid, "MoveDirection") else {
            continue;
        };
        let length = (way[0] * way[0] + way[2] * way[2]).sqrt();
        if length.is_nan() || length <= 0.01 {
            continue;
        }
        let way = [way[0] / length, 0.0, way[2] / length];
        let walk = number(model, *humanoid, "WalkSpeed", 16.0).max(0.0) * length.min(1.0);
        let speed = walk * PUSH_AHEAD;
        // The capsule floats over the floor, so the sweep is made from lower down,
        // where the legs are, for parts too low to meet the capsule itself.
        let low = [0.0, -(shape.float - FEET_CLEARANCE).max(0.0), 0.0];
        // What it stands on is not pushed, loose or not.
        let world = physics.world();
        let under = world
            .ground(BodyId::Instance(*root), shape.float + STICK_DISTANCE)
            .map(|ground| ground.body);
        let loose = |body: BodyId| match body {
            BodyId::Instance(part) => {
                Some(body) != under
                    && physics.tracks(part)
                    && world.motion(body) == Some(Motion::Dynamic)
            }
            BodyId::Free(_) => false,
        };
        let reach = PUSH_REACH + walk * PUSH_LEAD;
        let Some(hit) = [[0.0; 3], low].into_iter().find_map(|offset| {
            world.sweep(BodyId::Instance(*root), offset, way, reach, &|b| !loose(b))
        }) else {
            continue;
        };
        let world = physics.world_mut();
        let (Some(velocity), Some(mass)) = (world.linear_velocity(hit.body), world.mass(hit.body))
        else {
            continue;
        };
        let along = velocity[0] * way[0] + velocity[2] * way[2];
        if along >= speed || mass.is_nan() || mass <= 0.0 {
            continue;
        }
        let gain = (speed - along).min(PUSH_FORCE * dt / mass);
        world.set_linear_velocity(
            hit.body,
            [
                velocity[0] + way[0] * gain,
                velocity[1],
                velocity[2] + way[2] * gain,
            ],
        );
    }
}

/// The capsule of a character whose root part is at `cframe`. The capsule has no
/// friction: the controller alone decides how it moves over the floor and along walls.
fn add_capsule<W: PhysicsWorld>(world: &mut W, root: InstanceId, shape: &Shape, cframe: &CFrame) {
    let [x, y, z] = cframe.position;
    let mut desc = CapsuleDesc::new([x, y - shape.root_offset, z], shape.radius, shape.height);
    desc.surface = Surface {
        friction: 0.0,
        elasticity: 0.0,
        ..Surface::PLASTIC
    };
    world.set_capsule(BodyId::Instance(root), &desc);
}

/// The speed a jump starts with, in studs per second.
fn jump_speed(model: &DataModel, humanoid: InstanceId, gravity: f32) -> f32 {
    let speed = if flag(model, humanoid, "UseJumpPower", true) {
        number(model, humanoid, "JumpPower", 50.0)
    } else {
        // The speed that rises `JumpHeight` against gravity.
        (2.0 * gravity.max(0.0) * number(model, humanoid, "JumpHeight", 7.2).max(0.0)).sqrt()
    };
    if speed.is_finite() {
        speed.max(0.0)
    } else {
        0.0
    }
}

/// The floor a character can stand on, if one is within `reach` of its standing
/// height. A floor steeper than `MaxSlopeAngle` is none.
fn floor_under<W: PhysicsWorld>(
    model: &DataModel,
    world: &W,
    humanoid: InstanceId,
    body: &Body,
    reach: f32,
) -> Option<Floor> {
    let hit: GroundHit = world.ground(BodyId::Instance(body.root), body.shape.float + reach)?;
    let slope = number(model, humanoid, "MaxSlopeAngle", 89.0).clamp(0.0, 89.0);
    // A hair of slack, so that a floor at exactly the angle is walked on.
    if hit.normal[1] < slope.to_radians().cos() - 1e-4 {
        return None;
    }
    if hit.normal[1] < EDGE_NORMAL {
        let shape = &body.shape;
        let centre = world.transform(BodyId::Instance(body.root))?.position;
        let far = shape.height / 2.0 + shape.float + reach + 3.0 * shape.radius;
        world.cast_ray(
            centre,
            [0.0, -1.0, 0.0],
            far,
            Some(BodyId::Instance(body.root)),
        )?;
    }
    Some(Floor {
        above: hit.distance - body.shape.float,
        normal: hit.normal,
        body: hit.body,
    })
}

/// What one step of the controller goes by.
struct Tick {
    gravity: f32,
    dt: f32,
    /// Which terrain material is where, if there is terrain.
    terrain: Option<TerrainMaterials>,
    /// Where the terrain's water is, if it has any.
    water: Option<TerrainWater>,
}

/// The `Material` of what a character stands on: for the terrain, the material of
/// the voxel at `point`, where it stands.
fn material_of(
    model: &DataModel,
    floor: BodyId,
    point: Option<[f32; 3]>,
    terrain: Option<&TerrainMaterials>,
) -> Value {
    if let Some(item) = point
        .zip(terrain)
        .and_then(|(point, terrain)| terrain.material(floor, point))
    {
        return Value::enum_item("Material", item);
    }
    let plastic = Value::enum_item("Material", 256);
    match floor {
        BodyId::Instance(part) => match model.get(part, "Material") {
            Ok(material @ Value::Enum(_)) => material,
            _ => plastic,
        },
        BodyId::Free(_) => plastic,
    }
}

pub(crate) fn fire(model: &mut DataModel, humanoid: InstanceId, signal: &str, args: &[Value]) {
    // Fails only for an instance that is gone, which has nobody listening.
    let _ = model.fire(humanoid, &Signal::named(signal), args);
}

/// Moves a `Humanoid` to another state and queues what announces it: the signal of
/// the state it leaves, `StateChanged`, then the signal of the state it enters. The
/// state is noted for [`Characters::take_entered`].
fn enter(model: &mut DataModel, humanoid: InstanceId, body: &mut Body, state: HumanoidState) {
    let old = body.state;
    if old == state {
        return;
    }
    body.state = state;
    body.entered.push(state);
    humanoid::set_state(model, humanoid, state);
    crate::follow::announce(model, humanoid, old, state);
}

/// One step of one character, before the world moves.
fn drive_one<W: PhysicsWorld>(
    model: &mut DataModel,
    world: &mut W,
    humanoid: InstanceId,
    body: &mut Body,
    tick: &Tick,
) {
    let (gravity, dt) = (tick.gravity, tick.dt);
    let id = BodyId::Instance(body.root);
    let Some(velocity) = world.linear_velocity(id) else {
        return;
    };
    if dt <= 0.0 || !dt.is_finite() {
        return;
    }

    // An anchored root part holds the character where it is.
    if flag(model, body.root, "Anchored", false) {
        world.set_gravity_scale(id, 0.0);
        world.set_linear_velocity(id, [0.0; 3]);
        body.weightless = true;
        return;
    }

    // What the script asked for since the last step.
    let before = body.state;
    let asked = humanoid::state(model, humanoid);
    let mut jump = false;
    if asked != body.state {
        // `ChangeState(Jumping)` jumps from anywhere, the air included.
        jump = asked == HumanoidState::Jumping;
        enter(model, humanoid, body, asked);
    }
    let was_jumping = body.state == HumanoidState::Jumping && !jump;

    // Water: a character deep enough in it swims, unless it may not. A jump near the
    // surface climbs out, and goes on below as any jump does.
    let depth = tick.water.as_ref().and_then(|water| {
        let centre = world.transform(id)?.position;
        let root = [centre[0], centre[1] + body.shape.root_offset, centre[2]];
        Some(water.surface_over(root)? - root[1])
    });
    let may_swim = !jump && humanoid::state_enabled(model, humanoid, HumanoidState::Swimming);
    if let Some(depth) = depth.filter(|_| may_swim) {
        let swims = if body.state == HumanoidState::Swimming {
            depth >= 0.0
        } else {
            depth >= FLOAT_DEPTH
                && velocity[1] <= RISING_SPEED
                && body.state != HumanoidState::Jumping
        };
        if swims {
            let asked_jump = flag(model, humanoid, "Jump", false);
            if asked_jump {
                let _ = model.set(humanoid, "Jump", Value::Bool(false));
            }
            let near_top = depth <= FLOAT_DEPTH + JUMP_OUT_DEPTH;
            if asked_jump
                && near_top
                && body.state == HumanoidState::Swimming
                && jump_speed(model, humanoid, gravity) > 0.0
            {
                jump = true;
            } else {
                swim(model, world, humanoid, body, tick, depth, asked_jump);
                return;
            }
        }
    }

    // The floor. A character on the floor stays on it over a small drop; one in the
    // air lands when it would pass its standing height within this step, and not
    // while it rises.
    let on_floor = matches!(
        body.state,
        HumanoidState::Running | HumanoidState::Landed | HumanoidState::RunningNoPhysics
    );
    let in_air = matches!(body.state, HumanoidState::Jumping | HumanoidState::Freefall);
    let reach = if on_floor {
        STICK_DISTANCE
    } else {
        LAND_DISTANCE.max(-velocity[1] * dt)
    };
    let rising = in_air && velocity[1] > RISING_SPEED;
    let floor = if rising || jump {
        None
    } else {
        floor_under(model, world, humanoid, body, reach).filter(|floor| floor.above <= reach)
    };

    // A jump asked for through the `Jump` property starts from the floor only, and
    // only once the character stands on it: one still falling is caught by the floor
    // up to a step's fall above its standing height, and a jump from there would rise
    // that much higher each time the key is held. The property is taken back either
    // way.
    if flag(model, humanoid, "Jump", false) {
        jump = jump || (floor.is_some() && on_floor);
        let _ = model.set(humanoid, "Jump", Value::Bool(false));
    }
    let leap = jump_speed(model, humanoid, gravity);
    if jump && leap <= 0.0 {
        jump = false;
    }

    // The state.
    if jump {
        enter(model, humanoid, body, HumanoidState::Jumping);
    } else if was_jumping {
        enter(model, humanoid, body, HumanoidState::Freefall);
    } else {
        match (body.state, floor.is_some()) {
            (HumanoidState::Freefall, true) => enter(model, humanoid, body, HumanoidState::Landed),
            (HumanoidState::Freefall, false) => {}
            (_, true) => enter(model, humanoid, body, HumanoidState::Running),
            (_, false) => enter(model, humanoid, body, HumanoidState::Freefall),
        }
    }
    let standing = floor.filter(|_| !jump);

    // The way to walk: along the ground, and no longer than 1.
    let [wx, _, wz] = humanoid::walk_direction(model, humanoid);
    let length = (wx * wx + wz * wz).sqrt();
    let direction = if length.is_finite() && length > 1e-4 {
        let scale = 1.0 / length.max(1.0);
        [wx * scale, 0.0, wz * scale]
    } else {
        [0.0; 3]
    };
    let _ = model.set_unchecked(humanoid, "MoveDirection", Value::Vector3(direction));
    let material = match standing {
        Some(floor) => {
            // Where the floor is under the middle of the capsule: near enough to
            // where it touches to name the voxel there.
            let point = world.transform(id).map(|now| {
                let [x, y, z] = now.position;
                let drop = body.shape.height / 2.0 + body.shape.float + floor.above;
                [x, y - drop, z]
            });
            material_of(model, floor.body, point, tick.terrain.as_ref())
        }
        None => Value::enum_item("Material", 1792),
    };
    let _ = model.set_unchecked(humanoid, "FloorMaterial", material);

    // The horizontal velocity moves towards the walk at a steady rate.
    let speed = number(model, humanoid, "WalkSpeed", 16.0).max(0.0);
    let (tx, tz) = (direction[0] * speed, direction[2] * speed);
    let rate = if standing.is_some() {
        GROUND_ACCELERATION
    } else {
        AIR_ACCELERATION
    };
    let (ex, ez) = (tx - velocity[0], tz - velocity[2]);
    let error = (ex * ex + ez * ez).sqrt();
    let (vx, vz) = if error <= rate * dt {
        (tx, tz)
    } else {
        let scale = rate * dt / error;
        (velocity[0] + ex * scale, velocity[2] + ez * scale)
    };

    // The vertical velocity: a jump, the held standing height, or the fall.
    let vy = if jump {
        leap
    } else if let Some(floor) = standing {
        // Along the floor, where it is a floor and not the corner of a step...
        let [nx, ny, nz] = floor.normal;
        let along = if ny >= STEER_NORMAL {
            -(nx * vx + nz * vz) / ny
        } else {
            0.0
        };
        // ...and towards the standing height: at once when it lands, which ends the
        // fall there, and at the gain's rate from then on.
        let landing = before == HumanoidState::Freefall;
        let gain = if landing {
            1.0 / dt
        } else {
            HEIGHT_GAIN.min(1.0 / dt)
        };
        let above = if floor.above.abs() < HEIGHT_SLACK {
            0.0
        } else {
            floor.above
        };
        along - above * gain
    } else {
        velocity[1]
    };
    let weightless = standing.is_some();
    if weightless != body.weightless {
        world.set_gravity_scale(id, if weightless { 0.0 } else { 1.0 });
        body.weightless = weightless;
    }
    world.set_linear_velocity(id, [vx, vy, vz]);

    // Facing the way it walks.
    if flag(model, humanoid, "AutoRotate", true) {
        if let Some(target) = yaw_towards(direction[0], direction[2]) {
            body.yaw = turn_towards(body.yaw, target, TURN_RATE * dt);
        }
    }

    // `Running` tells the speed over the ground when it changes.
    if body.state == HumanoidState::Running {
        let entered = before != HumanoidState::Running;
        if let Some(now) = running_due(velocity, body.reported_speed, entered) {
            body.reported_speed = now;
            fire(model, humanoid, "Running", &[Value::Number(f64::from(now))]);
        }
    }
}

/// One step of a swimming character, `depth` studs under the water's surface at the
/// centre of its root part: it moves the way it is asked, up and down too, at
/// [`SWIM_SPEED`] times its `WalkSpeed`, rises when `up`, floats towards
/// [`FLOAT_DEPTH`] otherwise, and is lifted by the ground near the shore.
fn swim<W: PhysicsWorld>(
    model: &mut DataModel,
    world: &mut W,
    humanoid: InstanceId,
    body: &mut Body,
    tick: &Tick,
    depth: f32,
    up: bool,
) {
    let (id, dt) = (BodyId::Instance(body.root), tick.dt);
    let before = body.state;
    enter(model, humanoid, body, HumanoidState::Swimming);

    // The way to swim, no longer than 1.
    let [wx, wy, wz] = humanoid::walk_direction(model, humanoid);
    let length = (wx * wx + wy * wy + wz * wz).sqrt();
    let direction = if length.is_finite() && length > 1e-4 {
        let scale = 1.0 / length.max(1.0);
        [wx * scale, wy * scale, wz * scale]
    } else {
        [0.0; 3]
    };
    let _ = model.set_unchecked(humanoid, "MoveDirection", Value::Vector3(direction));
    let water = Value::enum_item("Material", WATER_MATERIAL);
    let _ = model.set_unchecked(humanoid, "FloorMaterial", water);

    let speed = number(model, humanoid, "WalkSpeed", 16.0).max(0.0) * SWIM_SPEED;
    // Towards the floating depth, the less the more the swim is up or down.
    let float =
        ((depth - FLOAT_DEPTH) * FLOAT_GAIN).clamp(-speed, speed) * (1.0 - direction[1].abs());
    let mut target = [
        direction[0] * speed,
        direction[1] * speed + float,
        direction[2] * speed,
    ];
    if up {
        target[1] = target[1].max(speed);
    }
    let velocity = world.linear_velocity(id).unwrap_or([0.0; 3]);
    let error = [0, 1, 2].map(|axis| target[axis] - velocity[axis]);
    let size = error.iter().map(|e| e * e).sum::<f32>().sqrt();
    let reach = SWIM_ACCELERATION * dt;
    let mut next = if size <= reach {
        target
    } else {
        [0, 1, 2].map(|axis| velocity[axis] + error[axis] * reach / size)
    };
    // Near the shore the ground lifts it to where it would stand.
    if let Some(floor) = floor_under(model, world, humanoid, body, STICK_DISTANCE) {
        if floor.above < 0.0 {
            next[1] = next[1].max(-floor.above * HEIGHT_GAIN.min(1.0 / dt));
        }
    }
    if !body.weightless {
        world.set_gravity_scale(id, 0.0);
        body.weightless = true;
    }
    world.set_linear_velocity(id, next);

    if flag(model, humanoid, "AutoRotate", true) {
        if let Some(target) = yaw_towards(direction[0], direction[2]) {
            body.yaw = turn_towards(body.yaw, target, TURN_RATE * dt);
        }
    }

    // `Swimming` tells the speed when it changes.
    let entered = before != HumanoidState::Swimming;
    if let Some(now) = swimming_due(velocity, body.reported_speed, entered) {
        body.reported_speed = now;
        fire(
            model,
            humanoid,
            "Swimming",
            &[Value::Number(f64::from(now))],
        );
    }
}

/// The speed `Running` is due to tell, if it is due: on entering `Running`, and
/// while in it whenever the speed over the ground differs from the one last told by
/// more than a tenth of a stud a second, or stops being zero, or becomes zero.
pub(crate) fn running_due(velocity: [f32; 3], told: f32, entered: bool) -> Option<f32> {
    let measured = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
    speed_due(measured, told, entered)
}

/// The speed `Swimming` is due to tell, if it is due: as [`running_due`], for the
/// speed in every direction.
pub(crate) fn swimming_due(velocity: [f32; 3], told: f32, entered: bool) -> Option<f32> {
    let measured = velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
    speed_due(measured, told, entered)
}

fn speed_due(measured: f32, told: f32, entered: bool) -> Option<f32> {
    let now = if measured < STILL_SPEED {
        0.0
    } else {
        measured
    };
    let stopped = (now == 0.0) != (told == 0.0);
    (entered || stopped || (now - told).abs() > SPEED_STEP).then_some(now)
}
