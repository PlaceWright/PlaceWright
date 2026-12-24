//! Pushing the loose parts characters walk into.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::{DataModel, InstanceId};
use placewright_physics::{BodyId, Motion, Physics, PhysicsWorld};

use super::body::{shape_of, Shape};
use super::walk::STICK_DISTANCE;

/// How far ahead of a character a loose part is pushed, in studs, and how many seconds
/// of its walking speed are added to that. A character another side moves stops against
/// where that side last saw the part, which is behind where this side has it by the
/// time the word took to cross.
pub(super) const PUSH_REACH: f32 = 0.25;
pub(super) const PUSH_LEAD: f32 = 0.05;

/// How far above the floor the lower sweep for loose parts is made, in studs.
pub(super) const FEET_CLEARANCE: f32 = 0.2;

/// How much faster than the character walks a part it pushes is sent ahead, so that
/// the part keeps ahead of it once rolling or sliding has taken its share.
pub(super) const PUSH_AHEAD: f32 = 1.5;

/// The most force a walking character pushes a loose part with, in mass times studs
/// per second squared: about what moves a 4 stud plastic block over plastic at a
/// walk, and leaves a much larger one where it is.
pub const PUSH_FORCE: f32 = 20000.0;

/// The most bodies a character pushes in one step, and the slowest it goes, in studs a
/// second, to push any.
const MOST_PUSHED: usize = 8;
const SLOWEST: f32 = 0.1;

/// Pushes the loose parts this side moves that a living character walks into, whichever
/// side moves the character.
///
/// One another side moves is a fixed capsule here, put where its own side says, and
/// that side holds this side's parts still: its character stops against them and never
/// presses into them. One this side moves would climb a low part rather than press on
/// it. So each moving part just ahead of the capsule, along the way the character walks
/// or is thrown, is brought towards a little more than its speed by at most [`PUSH_FORCE`].
/// Each comes with whether this side moves it; such a one walks up on what is too low to
/// meet its capsule, as on any low step, and does not push it.
pub(super) fn push_loose<'a, W: PhysicsWorld>(
    model: &DataModel,
    physics: &mut Physics<W>,
    characters: impl Iterator<Item = (&'a (InstanceId, InstanceId, InstanceId), bool)>,
    dt: f32,
) {
    for ((humanoid, character, root), ours) in characters {
        if humanoid::state(model, *humanoid) == HumanoidState::Dead {
            continue;
        }
        let shape = shape_of(model, *character, *humanoid, *root);
        let asked = model.read(*humanoid).vector("MoveDirection");
        let asked = asked.unwrap_or_default();
        let share = (asked[0] * asked[0] + asked[2] * asked[2]).sqrt();
        // One that walks nowhere, thrown or carried along, pushes the way it goes.
        let (going, speed) = if share > 0.01 {
            let walk = model.read(*humanoid).number("WalkSpeed", 16.0).max(0.0);
            (asked, walk * share.min(1.0) * PUSH_AHEAD)
        } else {
            let velocity = model.read(*root).finite_vector(humanoid::ROOT_VELOCITY);
            let velocity = velocity.unwrap_or_default();
            let speed = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
            (velocity, speed)
        };
        let length = (going[0] * going[0] + going[2] * going[2]).sqrt();
        if !speed.is_finite() || speed < SLOWEST || length <= 0.0 {
            continue;
        }
        let way = [going[0] / length, 0.0, going[2] / length];
        // The capsule floats over the floor, so the sweep is made from lower down,
        // where the legs are, for parts too low to meet the capsule itself.
        let low = [0.0, -(shape.float - FEET_CLEARANCE).max(0.0), 0.0];
        let reach = PUSH_REACH + speed / PUSH_AHEAD * PUSH_LEAD;
        let sweeps: &[[f32; 3]] = if ours { &[[0.0; 3]] } else { &[[0.0; 3], low] };
        for body in met(physics, *root, &shape, way, reach, sweeps) {
            shove(physics.world_mut(), body, way, speed, dt);
        }
    }
}

/// The loose bodies a character meets within `reach` along `way`, the nearest first and
/// each once.
fn met<W: PhysicsWorld>(
    physics: &Physics<W>,
    root: InstanceId,
    shape: &Shape,
    way: [f32; 3],
    reach: f32,
    sweeps: &[[f32; 3]],
) -> Vec<BodyId> {
    let world = physics.world();
    let id = BodyId::Instance(root);
    // What it stands on is not pushed, loose or not.
    let under = world
        .ground(id, shape.float + STICK_DISTANCE)
        .map(|ground| ground.body);
    let whole = |body: BodyId| match body {
        BodyId::Instance(part) => physics.body_of(part).map(BodyId::Instance),
        BodyId::Free(_) => None,
    };
    let under = under.and_then(whole);
    let mut found: Vec<BodyId> = Vec::new();
    while found.len() < MOST_PUSHED {
        let skip = |body: BodyId| {
            let own = whole(body);
            own.is_none()
                || own == under
                || own.is_some_and(|own| found.contains(&own))
                || world.motion(body) != Some(Motion::Dynamic)
        };
        let hit = sweeps
            .iter()
            .find_map(|offset| world.sweep(id, *offset, way, reach, &skip));
        let Some(next) = hit.and_then(|hit| whole(hit.body)) else {
            break;
        };
        found.push(next);
    }
    found
}

/// Brings a body towards a speed along `way`, by at most [`PUSH_FORCE`].
fn shove<W: PhysicsWorld>(world: &mut W, body: BodyId, way: [f32; 3], speed: f32, dt: f32) {
    let (Some(velocity), Some(mass)) = (world.linear_velocity(body), world.mass(body)) else {
        return;
    };
    let along = velocity[0] * way[0] + velocity[2] * way[2];
    if along >= speed || mass.is_nan() || mass <= 0.0 {
        return;
    }
    let gain = (speed - along).min(PUSH_FORCE * dt / mass);
    let pushed = [
        velocity[0] + way[0] * gain,
        velocity[1],
        velocity[2] + way[2] * gain,
    ];
    world.set_linear_velocity(body, pushed);
}
