//! Pushing the loose parts characters walk into.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::{DataModel, InstanceId};
use placewright_physics::{BodyId, Motion, Physics, PhysicsWorld};

use super::body::shape_of;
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

/// Pushes the loose parts this side moves that a living character walks into, whichever
/// side moves the character.
///
/// One another side moves is a fixed capsule here, put where its own side says, and
/// that side holds this side's parts still: its character stops against them and never
/// presses into them. One this side moves would climb a low part rather than press on
/// it. So a moving part just ahead of the capsule, along the way the character walks,
/// is brought towards a little more than its walking speed by at most [`PUSH_FORCE`].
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
        let sweeps: &[[f32; 3]] = if ours { &[[0.0; 3]] } else { &[[0.0; 3], low] };
        let Some(hit) = sweeps.iter().find_map(|offset| {
            world.sweep(BodyId::Instance(*root), *offset, way, reach, &|b| !loose(b))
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
