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

mod body;
mod climb;
mod errand;
mod figure;
mod loose;
mod push;
mod seat;
mod speed;
mod swim;
mod walk;
mod weight;

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS, ROOT_PART_NAME};
use placewright_core::ownership::Ownership;
use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, CapsuleDesc, Motion, Physics, PhysicsWorld, Rider};

pub use body::{HEAD_ROOM, RISE_SECONDS};
pub use climb::{CLIMB_REACH, CLIMB_SPEED, RUNG_GAP};
pub use errand::{ARRIVAL, WALK_SECONDS};
pub use loose::{FALLEN_SECONDS, RAGDOLL_SECONDS};
pub use push::PUSH_FORCE;
pub(crate) use speed::{climbing_due, running_due, swimming_due};
pub use swim::{
    DIVE_SLOPE, FLOAT_DEPTH, JUMP_OUT_DEPTH, JUMP_SWIM_SPEED, LEAVE_WATER, RISE_SPEED, SINK_SPEED,
    SURFACE_SWIM_SPEED, SWIM_LIFT, SWIM_SPEED, SWIM_UP_LIMIT,
};
pub use walk::{AIR_ACCELERATION, GROUND_ACCELERATION, HEIGHT_GAIN, STICK_DISTANCE, TURN_RATE};

use body::{shape_of, turn_and_lean, yaw_towards, Body, Form, Shape};
use errand::Errands;
use figure::{figure_of, keep_collisions, Figure, Knowledge, Stand};
use push::push_loose;
use walk::{drive_one, enter, flat, Tick};
use weight::{press, Press};

/// The property of the root part that holds how fast it turns.
const ROOT_SPIN: &str = "AssemblyAngularVelocity";

/// The class every part derives from.
const PART_CLASS: &str = "BasePart";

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
    /// The characters another side moves that sit in a seat: each is where the seat has
    /// it, by `Humanoid` with its root part.
    riders: Vec<(InstanceId, InstanceId)>,
    errands: Errands,
    /// What each does to the loose part it stands on, by `Humanoid`.
    presses: BTreeMap<InstanceId, Press>,
    /// The living characters of the last step: each `Humanoid` with what holds it.
    living: Vec<(InstanceId, InstanceId)>,
    /// What is under each character.
    knowledge: Knowledge,
    /// What the parts kept from the world were last found from: each `Humanoid` with its
    /// root part and the number of changes under its character.
    claimed_for: Vec<(InstanceId, InstanceId, u64)>,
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

/// The characters under `Workspace`: each `Humanoid` with what holds it and its root
/// part.
fn find(model: &DataModel) -> Vec<(InstanceId, InstanceId, InstanceId)> {
    let Some(workspace) = model.service("Workspace") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut roots = BTreeSet::new();
    for id in model.under(workspace, CLASS) {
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
        // A dead character is let go: only the root part of one that came apart is kept
        // from the world, and one whose joints hold falls over as the one body it is.
        let claimed_for = found.iter().map(|(humanoid, character, root)| {
            let below = model.below_revision(*character).unwrap_or_default();
            (*humanoid, *root, below)
        });
        let claimed_for: Vec<_> = claimed_for.collect();
        if self.claimed_for != claimed_for {
            self.claimed_for = claimed_for;
            self.claim(model, physics, &found);
        }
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
        let mut figures = BTreeMap::new();
        for (humanoid, character, root) in found.iter().chain(&others) {
            if humanoid::state(model, *humanoid) != HumanoidState::Dead {
                let stand = match self.bodies.get(humanoid).map(|body| body.form) {
                    Some(Form::Loose) => Stand::Whole,
                    Some(Form::Seated) => Stand::Parts,
                    None if humanoid::seated_frame(model, *humanoid, *root).is_some() => {
                        Stand::Parts
                    }
                    _ => Stand::Capsule,
                };
                let known = self.knowledge.of(model, *character);
                let figure = figure_of(model, physics, known, *root, stand);
                figures.insert(*humanoid, figure);
            }
        }
        self.hold(model, physics.world_mut(), &others, &figures);
        let everyone = found
            .iter()
            .chain(&others)
            .map(|(humanoid, _, _)| *humanoid);
        let everyone: BTreeSet<InstanceId> = everyone.collect();
        self.errands.keep(|humanoid| everyone.contains(&humanoid));
        let owners = Ownership::of(model);
        for (humanoid, character, root) in &others {
            if humanoid::state(model, *humanoid) == HumanoidState::Dead {
                continue;
            }
            // One a client simulates for this side is still told here where to go.
            let given = (owners.as_ref()).is_some_and(|owners| owners.is_given(*character));
            let errand = (self.errands).step(model, *humanoid, *root, dt as f32, given);
            if given {
                let way = errand.unwrap_or_else(|| humanoid::walk_direction(model, *humanoid));
                let way = Value::Vector3(flat(way));
                let _ = model.set_unchecked(*humanoid, "MoveDirection", way);
            }
        }
        let ours = found.iter().map(|one| (one, true));
        let theirs = others.iter().map(|one| (one, false));
        push_loose(model, physics, ours.chain(theirs), dt as f32);

        let gravity = gravity(model);
        let tick = Tick {
            gravity,
            dt: dt as f32,
            terrain: physics.terrain_materials(),
            water: physics.terrain_water(),
        };
        for (humanoid, character, root) in found.iter().copied() {
            if humanoid::state(model, humanoid) == HumanoidState::Dead {
                self.let_go(model, physics.world_mut(), humanoid);
                continue;
            }
            self.adopt(model, physics.world_mut(), humanoid, character, root);
            if let (Some(body), Some(figure)) = (self.bodies.get(&humanoid), figures.get(&humanoid))
            {
                if let Some(at) = model.read(root).cframe("CFrame") {
                    figure.dress(physics.world_mut(), root, &body.centre(&at));
                }
            }
            let errand = self.errands.step(model, humanoid, root, tick.dt, true);
            let way = errand.unwrap_or_else(|| humanoid::walk_direction(model, humanoid));
            if let Some(body) = self.bodies.get_mut(&humanoid) {
                body.way = way;
                drive_one(model, physics.world_mut(), humanoid, body, &tick);
            }
        }
        self.weigh(
            model,
            physics,
            found.iter().chain(&others),
            &figures,
            tick.dt,
        );
    }

    /// Keeps the parts of the living characters from the world.
    fn claim<W: PhysicsWorld>(
        &mut self,
        model: &DataModel,
        physics: &mut Physics<W>,
        found: &[(InstanceId, InstanceId, InstanceId)],
    ) {
        let mut claimed = BTreeSet::new();
        self.living.clear();
        for (humanoid, character, root) in found {
            if humanoid::state(model, *humanoid) == HumanoidState::Dead {
                if model.read(*humanoid).flag("BreakJointsOnDeath", true) {
                    claimed.insert(*root);
                }
                continue;
            }
            self.living.push((*humanoid, *character));
            claimed.extend(&self.knowledge.of(model, *character).parts);
        }
        let all: BTreeSet<InstanceId> = found.iter().map(|one| one.1).collect();
        self.knowledge.keep(|character| all.contains(&character));
        physics.set_claimed(claimed);
    }

    /// Has every living character weigh on what it stands or sits on.
    fn weigh<'a, W: PhysicsWorld>(
        &mut self,
        model: &DataModel,
        physics: &mut Physics<W>,
        everyone: impl Iterator<Item = &'a (InstanceId, InstanceId, InstanceId)>,
        figures: &BTreeMap<InstanceId, Figure>,
        dt: f32,
    ) {
        let mut riders = Vec::new();
        let mut presses = BTreeMap::new();
        for (humanoid, character, root) in everyone {
            let Some(figure) = figures.get(humanoid) else {
                continue;
            };
            let shape = shape_of(model, *character, *humanoid, *root);
            let ours = self.bodies.get(humanoid);
            let sits = ours.map_or_else(
                || humanoid::seated_frame(model, *humanoid, *root).is_some(),
                |body| body.form == Form::Seated,
            );
            if sits {
                riders.extend(rider(model, *humanoid, *root, &shape, figure));
                continue;
            }
            if ours.is_some_and(Body::turns_freely) {
                continue;
            }
            let last = self.presses.get(humanoid).copied();
            let who = (*humanoid, *root);
            if let Some(now) = press(model, physics, who, &shape, figure.mass, last, dt) {
                presses.insert(*humanoid, now);
            }
        }
        // What is no longer stood on comes up again, which it does not asleep.
        for (humanoid, last) in &self.presses {
            if presses
                .get(humanoid)
                .is_none_or(|now| now.floor != last.floor)
            {
                physics.world_mut().wake(last.floor);
            }
        }
        self.presses = presses;
        physics.set_riders(riders);
    }

    /// Holds each living character another side moves as a fixed capsule where its
    /// root part is, and lets go of those that are gone or dead.
    fn hold<W: PhysicsWorld>(
        &mut self,
        model: &DataModel,
        world: &mut W,
        others: &[(InstanceId, InstanceId, InstanceId)],
        figures: &BTreeMap<InstanceId, Figure>,
    ) {
        let mut living = BTreeSet::new();
        self.riders.clear();
        for (humanoid, character, root) in others {
            if humanoid::state(model, *humanoid) == HumanoidState::Dead {
                continue;
            }
            if humanoid::seated_frame(model, *humanoid, *root).is_some() {
                self.riders.push((*humanoid, *root));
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
            if let Some(figure) = figures.get(humanoid) {
                figure.dress(world, *root, &CFrame::from_position(centre));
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
    /// announced, it walks nowhere, and its body leaves the world. The root part of one
    /// that came apart stays where it died; its other parts are the world's own from now
    /// on.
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
        body.form = Form::Upright;
        body.rise = None;
    }

    /// Makes or mends the body of one character: a new character gets a capsule, one
    /// whose root part was changed for another or whose size changed gets a new one
    /// where it stands, and one whose root part a script moved or gave a velocity is
    /// moved with it.
    fn adopt<W: PhysicsWorld>(
        &mut self,
        model: &DataModel,
        world: &mut W,
        humanoid: InstanceId,
        character: InstanceId,
        root: InstanceId,
    ) {
        let read = model.read(root);
        let Some(cframe) = read.cframe("CFrame") else {
            return;
        };
        let velocity = read.finite_vector(humanoid::ROOT_VELOCITY);
        let velocity = velocity.unwrap_or_default();
        let spin = read.finite_vector(ROOT_SPIN).unwrap_or_default();
        let shape = shape_of(model, character, humanoid, root);
        let look = cframe.look_vector();
        let id = BodyId::Instance(root);

        let Some(body) = self.bodies.get_mut(&humanoid) else {
            let mut body = Body {
                character,
                root,
                shape,
                form: Form::Upright,
                yaw: yaw_towards(look[0], look[2]).unwrap_or(0.0),
                tilt: 0.0,
                state: humanoid::state(model, humanoid),
                since: 0.0,
                written: Some(cframe),
                written_velocity: velocity,
                written_spin: spin,
                reported_speed: 0.0,
                weightless: false,
                rise: None,
                way: [0.0; 3],
                launched: false,
                floor_rise: 0.0,
                no_climb: 0.0,
                left_seat: None,
                entered: Vec::new(),
            };
            body.place(world, &cframe);
            world.set_linear_velocity(id, velocity);
            self.bodies.insert(humanoid, body);
            return;
        };

        let there = world.contains(id) || body.form == Form::Seated;
        if body.root != root || body.shape != shape || !there {
            // Another root part or another size: a new body that keeps the speed.
            let was = world.linear_velocity(BodyId::Instance(body.root));
            world.remove(BodyId::Instance(body.root));
            body.character = character;
            body.root = root;
            body.shape = shape;
            body.place(world, &cframe);
            world.set_linear_velocity(id, was.unwrap_or(velocity));
        } else if body.written != Some(cframe) {
            world.set_transform(id, body.centre(&cframe));
        }
        if body.written != Some(cframe) {
            body.rise = None;
            // A swimmer moved keeps the lean it was given.
            (body.yaw, body.tilt) = if body.state == HumanoidState::Swimming {
                turn_and_lean(&cframe).unwrap_or((body.yaw, body.tilt))
            } else {
                (yaw_towards(look[0], look[2]).unwrap_or(body.yaw), 0.0)
            };
            body.written = Some(cframe);
        }
        // A velocity a script gave the root part is the body's from now on.
        if velocity != body.written_velocity {
            world.set_linear_velocity(id, velocity);
            body.launched = velocity[1] > body.written_velocity[1];
            body.written_velocity = velocity;
        }
        if spin != body.written_spin && body.turns_freely() {
            world.set_angular_velocity(id, spin);
            body.written_spin = spin;
        }
    }

    /// After the world has stepped: writes where each body now is to its root part's
    /// `CFrame`, turned the way the character faces, upright or leaning as
    /// it swims, or as it lies. No event is queued, as for any part the simulation moves.
    pub fn settle<W: PhysicsWorld>(&mut self, model: &mut DataModel, physics: &Physics<W>) {
        for (humanoid, root) in &self.riders {
            if let Some(at) = humanoid::seated_frame(model, *humanoid, *root) {
                let _ = model.set_quietly(*root, "CFrame", Value::CFrame(at));
            }
        }
        for (humanoid, character) in &self.living {
            keep_collisions(model, *humanoid, *character, &mut self.knowledge);
        }
        for (humanoid, body) in &mut self.bodies {
            let id = BodyId::Instance(body.root);
            let world = physics.world();
            // A dead one's root part is a part like any other.
            if body.state == HumanoidState::Dead {
                continue;
            }
            let (cframe, velocity) = if body.form == Form::Seated {
                (
                    humanoid::seated_frame(model, *humanoid, body.root),
                    humanoid::seat_of(model, *humanoid)
                        .and_then(|seat| model.read(seat).vector(humanoid::ROOT_VELOCITY)),
                )
            } else {
                let now = world.transform(id);
                (now.map(|now| body.root_at(&now)), world.linear_velocity(id))
            };
            let Some(cframe) = cframe.filter(|at| at.position.iter().all(|n| n.is_finite())) else {
                continue;
            };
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
            if let Some(velocity) = velocity.filter(|v| v.iter().all(|n| n.is_finite())) {
                let value = Value::Vector3(velocity);
                let _ = model.set_quietly(body.root, humanoid::ROOT_VELOCITY, value);
                body.written_velocity = velocity;
            }
            let spin = if body.turns_freely() {
                world.angular_velocity(id).unwrap_or_default()
            } else {
                [0.0; 3]
            };
            if spin != body.written_spin && spin.iter().all(|n| n.is_finite()) {
                let _ = model.set_quietly(body.root, ROOT_SPIN, Value::Vector3(spin));
                body.written_spin = spin;
            }
        }
    }
}

/// A character as the rider of its seat.
fn rider(
    model: &DataModel,
    humanoid: InstanceId,
    root: InstanceId,
    shape: &Shape,
    figure: &Figure,
) -> Option<Rider> {
    let seat = humanoid::seat_of(model, humanoid)?;
    let at = humanoid::seated_frame(model, humanoid, root)?;
    let place = model.read(seat).cframe("CFrame")?;
    Some(Rider {
        root: BodyId::Instance(root),
        on: BodyId::Instance(seat),
        offset: place.inverse().times(&at),
        size: shape.sitting_size(),
        mass: figure.mass,
        // Seen from where the root part is now: it may not have reached its seat.
        solids: figure.solids(&model.read(root).cframe("CFrame")?, true),
    })
}
