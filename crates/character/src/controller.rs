//! The movement of every character in the tree: walking, jumping, falling, swimming,
//! staying upright, and the `Humanoid`'s states and signals.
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
use placewright_core::value::vector::{length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::{DataModel, InstanceId, Value};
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

/// How far past the surface the underside of a swimming character's root part may come
/// before it stops swimming, in studs. One on the ground starts when that underside
/// reaches the water, so that it does not start and stop in turn at the edge.
pub const LEAVE_WATER: f32 = 0.2;

/// How far above the water that underside may be, in studs, for one in the air to be
/// taken into it.
const FALL_INTO_WATER: f32 = 0.35;

/// How far under the water's surface the centre of the root part of a character that
/// treads water floats, in studs. One that swims along lies with it at the surface.
pub const FLOAT_DEPTH: f32 = 0.75;

/// How fast a character that treads water deeper than it floats rises, in studs per
/// second, whatever its `WalkSpeed`, and how fast it sinks from above.
pub const RISE_SPEED: f32 = 4.9;
const SETTLE_SPEED: f32 = 6.0;

/// How fast it closes on its floating depth, in studs per second for each stud off.
const FLOAT_GAIN: f32 = 7.0;

/// How fast a swimming character moves, as a share of its `WalkSpeed`: under water, and
/// lying at the surface.
pub const SWIM_SPEED: f32 = 0.72;
pub const SURFACE_SWIM_SPEED: f32 = 0.775;

/// How fast one that swims is carried up as well, in studs per second, and the fastest
/// it swims up, whatever its `WalkSpeed`.
pub const SWIM_LIFT: f32 = 1.46;
pub const SWIM_UP_LIMIT: f32 = 10.4;

/// How steep a way to swim must be to leave the level, as the upward part of its
/// direction: about 27 degrees. A flatter one is swum level.
pub const DIVE_SLOPE: f32 = 0.46;

/// How far above the surface the centre of the root part of one that swims up stays, in
/// studs: swimming alone does not leave the water.
const BREACH: f32 = 0.4;

/// How fast a jump under water swims up, in studs per second, and how much it adds
/// while the character swims along.
pub const JUMP_SWIM_SPEED: f32 = 13.4;
const JUMP_SWIM_LIFT: f32 = 1.7;

/// How deep the centre of the root part may be, in studs, for a jump to leap from the
/// water instead: a voxel.
pub const JUMP_OUT_DEPTH: f32 = 4.0;

/// How fast water takes away the difference between a character's velocity and the one
/// it drifts at, per second, and how fast swimming brings it to the one it swims at.
const WATER_DRAG: f32 = 14.0;
const SWIM_RESPONSE: f32 = 40.0;

/// How fast a swimming body tips towards the way it swims and back, per second.
const TILT_RATE: f32 = 11.0;

/// The share of the slope swum at that the body takes.
const TILT_SHARE: f32 = 0.75;

/// How much nearer the ground a character lying flat is held than one standing, in
/// studs.
const PRONE_DROP: f32 = 0.8;

/// How fast a character that may not swim sinks, in studs per second, and how fast it
/// comes to that speed, per second.
pub const SINK_SPEED: f32 = 12.5;
const SINK_DRAG: f32 = 5.5;

/// The change of speed `Swimming` reports, as a share of the speed last told, and the
/// speed under which it tells zero, in studs per second.
const SWIM_SPEED_STEP: f32 = 0.05;
const SWIM_STILL_SPEED: f32 = 0.5;

/// The upward speed above which a character that has just left the water is not held by
/// ground under it, in studs per second: it leapt.
const LEAPING_SPEED: f32 = 20.0;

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
    /// How far the body leans over the way it faces, in radians: zero upright, a
    /// quarter turn face down along the water. Only swimming leans it.
    tilt: f32,
    state: HumanoidState,
    /// The `CFrame` last written to the root part. Any other value is a script's.
    written: Option<CFrame>,
    /// The velocity last written to the root part. Any other value is a script's, or
    /// what a push it gave the character comes to.
    told: Option<[f32; 3]>,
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

/// The frame of a root part at `position` turned by `yaw` and leaning `tilt` over the
/// way it faces.
fn leaning(position: [f32; 3], yaw: f32, tilt: f32) -> CFrame {
    if tilt == 0.0 {
        return CFrame::upright(position, yaw);
    }
    let (sin, cos) = yaw.sin_cos();
    let (st, ct) = tilt.sin_cos();
    CFrame {
        position,
        rotation: [
            [cos, -sin * st, sin * ct],
            [0.0, ct, st],
            [-sin, -cos * st, cos * ct],
        ],
    }
}

/// The turn and the lean of a frame: what [`leaning`] made it from.
fn turn_and_lean(cframe: &CFrame) -> Option<(f32, f32)> {
    let (look, up) = (cframe.look_vector(), cframe.up_vector());
    // Lying flat it looks straight down, and its top points the way it faces.
    let yaw = if up[1].abs() < 0.7 {
        yaw_towards(up[0], up[2])?
    } else {
        yaw_towards(look[0] * up[1], look[2] * up[1])?
    };
    let (sin, cos) = yaw.sin_cos();
    let ahead = -(up[0] * sin + up[2] * cos);
    Some((yaw, ahead.atan2(up[1])))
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
    let size = model
        .read(root)
        .finite_vector("Size")
        .unwrap_or(crate::build::ROOT_PART_SIZE);
    let radius = (size[0] / 2.0).max(0.1);
    let height = (size[1] + HEAD_ROOM).max(radius * 2.0);
    let mut float = model.read(hum).number("HipHeight", 0.0);
    // An R6 character stands on its legs as well: its hip height is measured from
    // their top.
    if matches!(model.get(hum, "RigType"), Ok(Value::Enum(item)) if item.value == 0) {
        if let Ok(Some(leg)) = model.find_first_child(character, "Left Leg") {
            if let Some(leg) = model.read(leg).vector("Size") {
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

        let gravity = gravity(model);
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
            let Some(cframe) = model.read(*root).cframe("CFrame") else {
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
        let Some(cframe) = model.read(root).cframe("CFrame") else {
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
                    // A swimmer moved keeps the lean it was given.
                    (body.yaw, body.tilt) = if body.state == HumanoidState::Swimming {
                        turn_and_lean(&cframe).unwrap_or((body.yaw, body.tilt))
                    } else {
                        (yaw_towards(look[0], look[2]).unwrap_or(body.yaw), 0.0)
                    };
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
                tilt: 0.0,
                state: humanoid::state(model, humanoid),
                written: Some(cframe),
                told: None,
                reported_speed: 0.0,
                weightless: false,
                entered: Vec::new(),
            },
        );
    }

    /// After the world has stepped: writes where each body now is to its root part's
    /// `CFrame`, turned the way the character faces, upright or leaning as it swims. No event is queued,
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
            let cframe = leaning([x, y + body.shape.root_offset, z], body.yaw, body.tilt);
            if body.written != Some(cframe)
                && model
                    .set_quietly(body.root, "CFrame", Value::CFrame(cframe))
                    .is_ok()
            {
                // What is kept is what the tree holds, so that only a script's own
                // write reads as a move.
                body.written = model.read(body.root).cframe("CFrame");
            }
            // The root part's velocity, for scripts to read and for the client to
            // tell its server.
            if let Some(velocity) = physics.world().linear_velocity(BodyId::Instance(body.root)) {
                if velocity.iter().all(|n| n.is_finite()) {
                    let value = Value::Vector3(velocity);
                    let _ = model.set_quietly(body.root, humanoid::ROOT_VELOCITY, value);
                    body.told = Some(velocity);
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
        let Some(way) = model.read(*humanoid).vector("MoveDirection") else {
            continue;
        };
        let length = (way[0] * way[0] + way[2] * way[2]).sqrt();
        if length.is_nan() || length <= 0.01 {
            continue;
        }
        let way = [way[0] / length, 0.0, way[2] / length];
        let walk = model.read(*humanoid).number("WalkSpeed", 16.0).max(0.0) * length.min(1.0);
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
    let speed = if model.read(humanoid).flag("UseJumpPower", true) {
        model.read(humanoid).number("JumpPower", 50.0)
    } else {
        // The speed that rises `JumpHeight` against gravity.
        (2.0 * gravity.max(0.0) * model.read(humanoid).number("JumpHeight", 7.2).max(0.0)).sqrt()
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
    let slope = model
        .read(humanoid)
        .number("MaxSlopeAngle", 89.0)
        .clamp(0.0, 89.0);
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

/// Gives the body of a character the velocity a script set on its root part, or pushed
/// it to. True if that sends it up: it leaves the ground.
fn take_push<W: PhysicsWorld>(model: &DataModel, world: &mut W, body: &mut Body) -> bool {
    let Some(now) = model.read(body.root).finite_vector(humanoid::ROOT_VELOCITY) else {
        return false;
    };
    let last = body.told.replace(now).unwrap_or([0.0; 3]);
    if now == last {
        return false;
    }
    world.set_linear_velocity(BodyId::Instance(body.root), now);
    now[1] > last[1].max(0.0) + RISING_SPEED
}

/// How the floor moves where a character stands on it: the speed of a loose part, and
/// that of the surface of an anchored one that has a velocity.
fn floor_velocity<W: PhysicsWorld>(world: &W, body: &Body, floor: &Floor) -> [f32; 3] {
    let shape = &body.shape;
    let under = world.transform(BodyId::Instance(body.root)).map(|now| {
        let [x, y, z] = now.position;
        [x, y - shape.height / 2.0 - shape.float - floor.above, z]
    });
    under
        .and_then(|point| world.point_velocity(floor.body, point))
        .filter(|velocity| velocity.iter().all(|n| n.is_finite()))
        .unwrap_or_default()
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
    let thrown = take_push(model, world, body);
    let Some(velocity) = world.linear_velocity(id) else {
        return;
    };
    if dt <= 0.0 || !dt.is_finite() {
        return;
    }

    // An anchored root part holds the character where it is.
    if model.read(body.root).flag("Anchored", false) {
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

    // Water: a character whose root part reaches it swims, unless it may not. A jump
    // near the surface leaps out, and goes on below as any jump does.
    let depth = tick.water.as_ref().and_then(|water| {
        let [x, y, z] = world.transform(id)?.position;
        let root = y + body.shape.root_offset;
        let slack = match body.state {
            HumanoidState::Swimming => LEAVE_WATER,
            HumanoidState::Freefall => FALL_INTO_WATER,
            _ => 0.0,
        };
        // Looked for where it was a step ago, as Studio finds it: one that leapt is in
        // the water a moment longer, long enough for a jump still held to leap again.
        let was = y - velocity[1] * dt;
        let under = [x, was - body.shape.height / 2.0 - slack, z];
        let surface = water
            .surface_over(under)
            .or_else(|| water.surface_over([x, root, z]))?;
        Some(surface - root)
    });
    let may_swim = humanoid::state_enabled(model, humanoid, HumanoidState::Swimming);
    if let Some(depth) = depth.filter(|_| may_swim && !jump && !was_jumping) {
        let asked_jump = model.read(humanoid).flag("Jump", false);
        if asked_jump {
            let _ = model.set(humanoid, "Jump", Value::Bool(false));
        }
        if asked_jump
            && depth < JUMP_OUT_DEPTH
            && before == HumanoidState::Swimming
            && jump_speed(model, humanoid, gravity) > 0.0
        {
            jump = true;
        } else {
            swim(model, world, humanoid, body, tick, depth, asked_jump);
            return;
        }
    }
    let sinking = depth.is_some() && !may_swim;
    body.tilt = lean_towards(body.tilt, 0.0, dt);

    // The floor. A character on the floor stays on it over a small drop; one in the
    // air lands when it would pass its standing height within this step, and not
    // while it rises.
    let on_floor = matches!(
        body.state,
        HumanoidState::Running
            | HumanoidState::Landed
            | HumanoidState::RunningNoPhysics
            | HumanoidState::Swimming
            | HumanoidState::GettingUp
    );
    let left_water = matches!(
        body.state,
        HumanoidState::Swimming | HumanoidState::GettingUp
    );
    let in_air = matches!(body.state, HumanoidState::Jumping | HumanoidState::Freefall);
    let reach = if on_floor {
        STICK_DISTANCE
    } else {
        LAND_DISTANCE.max(-velocity[1] * dt)
    };
    let rising = thrown
        || (in_air && velocity[1] > RISING_SPEED)
        || (left_water && velocity[1] > LEAPING_SPEED);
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
    if model.read(humanoid).flag("Jump", false) {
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
            // Out of the water it gets up first. One a script has just told to swim
            // does so for the step.
            (HumanoidState::Swimming, _) if before == HumanoidState::Swimming => {
                enter(model, humanoid, body, HumanoidState::GettingUp);
            }
            (HumanoidState::Swimming, _) => {}
            (_, true) => enter(model, humanoid, body, HumanoidState::Running),
            (_, false) => enter(model, humanoid, body, HumanoidState::Freefall),
        }
    }
    let standing = floor.filter(|_| !jump);
    let carried = standing.map_or([0.0; 3], |floor| floor_velocity(world, body, &floor));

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
    let speed = model.read(humanoid).number("WalkSpeed", 16.0).max(0.0);
    let (tx, tz) = (
        direction[0] * speed + carried[0],
        direction[2] * speed + carried[2],
    );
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
            -(nx * (vx - carried[0]) + nz * (vz - carried[2])) / ny
        } else {
            0.0
        } + carried[1];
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
    } else if sinking {
        // The water it may not swim in bears most of its weight and slows it.
        velocity[1] + (-SINK_SPEED - velocity[1]) * closing(SINK_DRAG, dt)
    } else {
        velocity[1]
    };
    let weightless = standing.is_some() || (sinking && !jump);
    if weightless != body.weightless {
        world.set_gravity_scale(id, if weightless { 0.0 } else { 1.0 });
        body.weightless = weightless;
    }
    world.set_linear_velocity(id, [vx, vy, vz]);

    // Facing the way it walks.
    if model.read(humanoid).flag("AutoRotate", true) {
        if let Some(target) = yaw_towards(direction[0], direction[2]) {
            body.yaw = turn_towards(body.yaw, target, TURN_RATE * dt);
        }
    }

    // `Running` tells the speed over the ground when it changes.
    if body.state == HumanoidState::Running {
        let entered = before != HumanoidState::Running;
        let over = sub(velocity, carried);
        if let Some(now) = running_due(over, body.reported_speed, entered) {
            body.reported_speed = now;
            model.fire_named(humanoid, "Running", &[Value::Number(f64::from(now))]);
        }
    }
}

/// The share of a difference taken away in `dt` seconds at a rate per second.
fn closing(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

/// `from` brought towards `to` as a swimming body tips, and set level once near.
fn lean_towards(from: f32, to: f32, dt: f32) -> f32 {
    let next = from + (to - from) * closing(TILT_RATE, dt);
    if (next - to).abs() < 0.005 {
        to
    } else {
        next
    }
}

/// The velocity a character that swims `way`, of length 1 at most, comes to with the
/// centre of its root part `depth` studs under the surface, and how far its body leans.
fn swim_velocity(way: [f32; 3], length: f32, walk: f32, depth: f32, up: bool) -> ([f32; 3], f32) {
    let quarter = std::f32::consts::FRAC_PI_2;
    let slope = way[1] / length;
    let flat = (way[0] * way[0] + way[2] * way[2]).sqrt();
    let speed = walk * SWIM_SPEED;
    let lift = if up {
        SWIM_LIFT + JUMP_SWIM_LIFT
    } else {
        SWIM_LIFT
    };
    if slope.abs() < DIVE_SLOPE {
        // Level, as fast as it was asked to swim in all, and up until it lies at the
        // surface, where it is a little faster.
        let near = (1.0 - depth * 2.0).clamp(0.0, 1.0);
        let speed = speed + walk * (SURFACE_SWIM_SPEED - SWIM_SPEED) * near;
        let along = speed * length / flat;
        let rise = (depth * FLOAT_GAIN).clamp(-SETTLE_SPEED, lift);
        return ([way[0] * along, rise, way[2] * along], quarter);
    }
    let rise = (way[1] * speed + lift)
        .min(SWIM_UP_LIMIT.max(lift))
        .min((depth + BREACH) * FLOAT_GAIN);
    let lean = quarter - slope.clamp(-1.0, 1.0).asin() * TILT_SHARE;
    ([way[0] * speed, rise, way[2] * speed], lean)
}

/// One step of a swimming character, the centre of its root part `depth` studs under
/// the water's surface, or above it when negative: it swims the way it is asked, up and
/// down too if that way is steep enough, treads water at [`FLOAT_DEPTH`] when asked for
/// none, rises faster when `up`, and is held off the ground near the shore. Its body
/// lies along the way it swims.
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
    let asked = humanoid::walk_direction(model, humanoid);
    let full = length(asked);
    let moving = full.is_finite() && full > 1e-4;
    let direction = if moving {
        scale(asked, 1.0 / full.max(1.0))
    } else {
        [0.0; 3]
    };
    let _ = model.set_unchecked(humanoid, "MoveDirection", Value::Vector3(direction));
    // Nothing holds it, as in Studio.
    let air = Value::enum_item("Material", 1792);
    let _ = model.set_unchecked(humanoid, "FloorMaterial", air);

    let walk = model.read(humanoid).number("WalkSpeed", 16.0).max(0.0);
    let (target, lean) = if moving {
        swim_velocity(direction, full.min(1.0), walk, depth, up)
    } else if up {
        ([0.0, JUMP_SWIM_SPEED, 0.0], 0.0)
    } else {
        let rise = ((depth - FLOAT_DEPTH) * FLOAT_GAIN).clamp(-SETTLE_SPEED, RISE_SPEED);
        ([0.0, rise, 0.0], 0.0)
    };
    let velocity = world.linear_velocity(id).unwrap_or([0.0; 3]);
    let speed = length(velocity);
    // Water takes hold of a body by how much of it is under. One that comes in faster
    // than it swims is slowed by the water alone.
    let wet = f32::midpoint(depth, 1.0).clamp(0.0, 1.0);
    let swims = (moving || up) && speed < walk.max(SWIM_UP_LIMIT) * 1.5;
    let rate = if swims { SWIM_RESPONSE } else { WATER_DRAG } * wet;
    let share = closing(rate, dt);
    let mut next = [0, 1, 2].map(|axis| velocity[axis] + (target[axis] - velocity[axis]) * share);
    if !swims {
        // What is above the surface weighs what it does in the air.
        next[1] -= tick.gravity * (-depth).clamp(0.0, 1.0) * dt;
    }
    // Near the shore the ground holds it up, lower the flatter it lies.
    if let Some(floor) = floor_under(model, world, humanoid, body, STICK_DISTANCE) {
        let above = floor.above + PRONE_DROP * body.tilt.sin().max(0.0);
        if above < 0.0 {
            next[1] = next[1].max(-above * HEIGHT_GAIN.min(1.0 / dt));
        }
    }
    if !body.weightless {
        world.set_gravity_scale(id, 0.0);
        body.weightless = true;
    }
    world.set_linear_velocity(id, next);

    // It lies along the way it swims whatever `AutoRotate` says, as in Studio.
    body.tilt = lean_towards(body.tilt, lean, dt);
    if let Some(target) = yaw_towards(direction[0], direction[2]) {
        body.yaw = turn_towards(body.yaw, target, TURN_RATE * dt);
    }

    // `Swimming` tells the speed when it changes.
    let entered = before != HumanoidState::Swimming;
    if let Some(now) = swimming_due(velocity, body.reported_speed, entered) {
        body.reported_speed = now;
        model.fire_named(humanoid, "Swimming", &[Value::Number(f64::from(now))]);
    }
}

/// The speed `Running` is due to tell, if it is due: on entering `Running`, and
/// while in it whenever the speed over the ground differs from the one last told by
/// more than a tenth of a stud a second, or stops being zero, or becomes zero.
pub(crate) fn running_due(velocity: [f32; 3], told: f32, entered: bool) -> Option<f32> {
    let measured = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
    speed_due(measured, told, entered)
}

/// The speed `Swimming` is due to tell, if it is due: on entering `Swimming`, and while
/// in it whenever the speed in every direction differs from the one last told by more
/// than a twentieth of it, or stops being zero, or becomes zero. Under half a stud a
/// second counts as zero.
pub(crate) fn swimming_due(velocity: [f32; 3], told: f32, entered: bool) -> Option<f32> {
    let measured = length(velocity);
    let now = if measured < SWIM_STILL_SPEED {
        0.0
    } else {
        measured
    };
    let stopped = (now == 0.0) != (told == 0.0);
    (entered || stopped || (now - told).abs() > told * SWIM_SPEED_STEP).then_some(now)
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
