//! The states in which a character does not hold itself up, and getting up again.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::sensor;
use placewright_core::value::vector::{add, cross, scale};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, PhysicsWorld};

use super::body::{turn_and_lean, Body, Form, Rise, RISE_SECONDS};
use super::walk::{enter, material_of, Tick};

/// How long a character lies after falling down, and after going limp, in seconds.
pub const FALLEN_SECONDS: f32 = 3.0;
pub const RAGDOLL_SECONDS: f32 = 1.0;

/// How fast one that stood is tipped over as it lets go, in radians per second.
const TIP_SPEED: f32 = 2.5;

/// Whether a character in the state is left to physics.
fn is_loose(state: HumanoidState) -> bool {
    matches!(
        state,
        HumanoidState::FallingDown
            | HumanoidState::Ragdoll
            | HumanoidState::PlatformStanding
            | HumanoidState::Physics
            | HumanoidState::Flying
    )
}

/// One step of a character that is left to physics: true if it is. `PlatformStand` puts
/// it there and takes it out; one that fell down or went limp gets up by itself; and
/// one whose `EvaluateStateMachine` is off stays in the state it was in, and looks for
/// no floor.
pub(super) fn loose<W: PhysicsWorld>(
    model: &mut DataModel,
    world: &mut W,
    humanoid: InstanceId,
    body: &mut Body,
    tick: &Tick,
    before: HumanoidState,
) -> bool {
    let Some(at) = model.read(body.root).cframe("CFrame") else {
        return false;
    };
    let evaluates = model.read(humanoid).flag("EvaluateStateMachine", true);
    if evaluates {
        let stands = model.read(humanoid).flag("PlatformStand", false);
        let may = |state| humanoid::state_enabled(model, humanoid, state);
        let platform = HumanoidState::PlatformStanding;
        let next = match body.state {
            HumanoidState::PlatformStanding if !stands => Some(HumanoidState::GettingUp),
            HumanoidState::PlatformStanding => None,
            _ if stands && may(platform) => Some(platform),
            HumanoidState::FallingDown if body.since >= FALLEN_SECONDS => {
                Some(HumanoidState::GettingUp)
            }
            HumanoidState::Ragdoll if body.since >= RAGDOLL_SECONDS => {
                Some(HumanoidState::GettingUp)
            }
            _ => None,
        };
        // One that may not get up lies there, unless a platform let it go.
        match next {
            Some(HumanoidState::GettingUp) if !may(HumanoidState::GettingUp) => {
                if body.state == platform {
                    enter(model, humanoid, body, HumanoidState::Freefall);
                }
            }
            Some(state) => enter(model, humanoid, body, state),
            None => {}
        }
        if !is_loose(body.state) {
            stand_up(model, world, humanoid, body, &at);
            return false;
        }
    }

    // One whose forces come from a `ControllerManager` lies on nothing.
    let driven = !evaluates && sensor::manager_of(model, body.root).is_some();
    let form = if driven { Form::Driven } else { Form::Loose };
    if body.form != form {
        body.rise = None;
        body.reform(world, form, &at);
        let stood = matches!(before, HumanoidState::Running | HumanoidState::Landed);
        let falls = matches!(
            body.state,
            HumanoidState::FallingDown | HumanoidState::Ragdoll | HumanoidState::PlatformStanding
        );
        if stood && falls && !driven {
            let id = BodyId::Instance(body.root);
            let spin = scale(at.right_vector(), -TIP_SPEED);
            world.set_angular_velocity(id, spin);
            // About its feet, so its middle goes along.
            let middle = [0.0, (body.shape.height + body.shape.float) / 2.0, 0.0];
            let velocity = world.linear_velocity(id).unwrap_or_default();
            world.set_linear_velocity(id, add(velocity, cross(spin, middle)));
        }
    }
    let _ = model.set(humanoid, "Jump", Value::Bool(false));
    if !evaluates {
        return true;
    }
    let id = BodyId::Instance(body.root);
    let under = world.transform(id).and_then(|centre| {
        let reach = (body.shape.height + body.shape.float) / 2.0 + 0.2;
        world.cast_ray(centre.position, [0.0, -1.0, 0.0], reach, Some(id))
    });
    let material = match under {
        Some(hit) => material_of(model, hit.body, Some(hit.point), tick.terrain.as_ref()),
        None => Value::enum_item("Material", 1792),
    };
    let _ = model.set_unchecked(humanoid, "FloorMaterial", material);
    true
}

/// Gives a character that lay its capsule back, over the ground, and starts it on its
/// way up.
fn stand_up<W: PhysicsWorld>(
    model: &DataModel,
    world: &mut W,
    humanoid: InstanceId,
    body: &mut Body,
    at: &CFrame,
) {
    if !body.turns_freely() {
        return;
    }
    let id = BodyId::Instance(body.root);
    let half = body.shape.height / 2.0 + body.shape.root_offset;
    let ground = world.cast_ray(at.position, [0.0, -1.0, 0.0], half + 0.5, Some(id));
    let [x, mut y, z] = at.position;
    if let Some(ground) = ground {
        y = y.max(ground.point[1] + half + 0.05);
    }
    body.yaw = turn_and_lean(at).map_or(body.yaw, |(yaw, _)| yaw);
    body.tilt = 0.0;
    let velocity = world.linear_velocity(id).unwrap_or_default();
    body.reform(world, Form::Upright, &CFrame::from_position([x, y, z]));
    world.set_linear_velocity(id, velocity);
    if body.state == HumanoidState::GettingUp
        && humanoid::state_enabled(model, humanoid, HumanoidState::GettingUp)
    {
        body.rise = Some(Rise {
            from: *at,
            seconds: 0.0,
        });
    }
}

/// Moves a character on its way up on by a step: true while it is.
pub(super) fn rises(body: &mut Body, dt: f32) -> bool {
    if let Some(rise) = &mut body.rise {
        rise.seconds += dt;
        if rise.seconds >= RISE_SECONDS || body.state != HumanoidState::GettingUp {
            body.rise = None;
        }
    }
    body.rise.is_some()
}
