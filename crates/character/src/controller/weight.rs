//! How a character weighs on a loose part it stands on.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::vector::{add, cross, sub};
use placewright_core::{DataModel, InstanceId};
use placewright_physics::{BodyId, Load, Motion, Physics, PhysicsWorld};

use super::body::Shape;
use super::walk::STICK_DISTANCE;

/// The most a character presses with, in its own weights, while what it stands on
/// throws it up.
const MOST_WEIGHTS: f32 = 4.0;

/// How far a foot moves, in studs, and by what share the push changes, before what
/// sleeps under it is woken.
const STEPPED: f32 = 0.02;
const SHIFTED: f32 = 0.01;

/// What a character did to its floor in the last step.
#[derive(Clone, Copy, Debug)]
pub(super) struct Press {
    pub(super) floor: BodyId,
    point: [f32; 3],
    force: f32,
    /// How fast the floor went up under it; none while it took the landing.
    rise: Option<f32>,
}

/// Has a character press on the loose part it stands on, through its feet: with its
/// weight, and as it lands with what stops its fall. The controller moves the character
/// along with its floor and not by a contact, so its push is found from how the floor
/// moved: what falls away under it is pressed less, and what lifts it more.
pub(super) fn press<W: PhysicsWorld>(
    model: &DataModel,
    physics: &mut Physics<W>,
    (humanoid, root): (InstanceId, InstanceId),
    shape: &Shape,
    mass: f32,
    last: Option<Press>,
    dt: f32,
) -> Option<Press> {
    let stands = matches!(
        humanoid::state(model, humanoid),
        HumanoidState::Running
            | HumanoidState::Landed
            | HumanoidState::GettingUp
            | HumanoidState::RunningNoPhysics
            | HumanoidState::StrafingNoPhysics
            | HumanoidState::Seated
    );
    if !stands || !mass.is_finite() || mass <= 0.0 || dt <= 0.0 {
        return None;
    }
    let world = physics.world();
    let id = BodyId::Instance(root);
    let hit = world.ground(id, shape.float + STICK_DISTANCE)?;
    let floor = hit.body;
    if world.motion(floor) != Some(Motion::Dynamic) {
        return None;
    }
    let [x, y, z] = world.transform(id)?.position;
    let point = [x, y - shape.height / 2.0 - hit.distance, z];
    let arm = sub(point, world.center_of_mass(floor)?);
    let rise = add(
        world.linear_velocity(floor)?,
        cross(world.angular_velocity(floor)?, arm),
    )[1];
    // How much of the floor a push there has to move.
    let turn = cross(arm, [0.0, 1.0, 0.0]);
    let turned = world.turned_by(floor, turn);
    let give = 1.0 / world.mass(floor)?.max(f32::EPSILON)
        + turn.iter().zip(turned).map(|(a, b)| a * b).sum::<f32>();
    let share = 1.0 / (1.0 + mass * give);
    let gravity = world.gravity().max(0.0);
    let last = last.filter(|last| last.floor == floor);
    let (force, landing) = match last {
        Some(last) => {
            let lifted = last.rise.map_or(0.0, |before| (rise - before) / dt);
            let most = MOST_WEIGHTS * mass * gravity;
            let wanted = (mass * (gravity + lifted)).clamp(0.0, most);
            // Changed by no more than its floor can answer, so the two do not chase
            // each other.
            (last.force + share * (wanted - last.force), 0.0)
        }
        None => {
            let falling = model
                .read(root)
                .finite_vector(humanoid::ROOT_VELOCITY)
                .map_or(0.0, |velocity| rise - velocity[1]);
            // The two go on together.
            (share * mass * gravity, share * mass * falling.max(0.0) / dt)
        }
    };
    let moved = last.is_none_or(|last| {
        let step = sub(point, last.point);
        step.iter().map(|n| n * n).sum::<f32>() > STEPPED * STEPPED
            || (force - last.force).abs() > SHIFTED * mass * gravity
    });
    if moved {
        physics.world_mut().wake(floor);
    }
    physics.press(Load {
        on: floor,
        force: [0.0, -(force + landing), 0.0],
        point,
    });
    // The place last pressed at stays until it is left, so that a slow walk is felt.
    let point = match last {
        Some(last) if !moved => last.point,
        _ => point,
    };
    Some(Press {
        floor,
        point,
        force,
        rise: (landing == 0.0).then_some(rise),
    })
}
