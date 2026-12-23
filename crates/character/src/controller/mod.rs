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

mod push;
mod speed;
mod swim;
mod walk;

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, CapsuleDesc, Motion, Physics, PhysicsWorld};

pub use push::PUSH_FORCE;
pub(crate) use speed::{running_due, swimming_due};
pub use swim::{
    DIVE_SLOPE, FLOAT_DEPTH, JUMP_OUT_DEPTH, JUMP_SWIM_SPEED, LEAVE_WATER, RISE_SPEED, SINK_SPEED,
    SURFACE_SWIM_SPEED, SWIM_LIFT, SWIM_SPEED, SWIM_UP_LIMIT,
};
pub use walk::{AIR_ACCELERATION, GROUND_ACCELERATION, HEIGHT_GAIN, STICK_DISTANCE, TURN_RATE};

use push::push_loose;
use walk::{add_capsule, drive_one, enter, Tick};

/// How far the capsule reaches above the root part, in studs: room for a head.
pub const HEAD_ROOM: f32 = 1.0;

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
                }
            }
        }
    }
}
