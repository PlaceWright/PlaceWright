//! One step of a swimming character.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::vector::{length, scale};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, PhysicsWorld};

use super::speed::swimming_due;
use super::walk::{enter, floor_under, Tick, HEIGHT_GAIN, STICK_DISTANCE, TURN_RATE};
use super::{turn_towards, yaw_towards, Body};

/// How far past the surface the underside of a swimming character's root part may come
/// before it stops swimming, in studs. One on the ground starts when that underside
/// reaches the water, so that it does not start and stop in turn at the edge.
pub const LEAVE_WATER: f32 = 0.2;

/// How far above the water that underside may be, in studs, for one in the air to be
/// taken into it.
pub(super) const FALL_INTO_WATER: f32 = 0.35;

/// How far under the water's surface the centre of the root part of a character that
/// treads water floats, in studs. One that swims along lies with it at the surface.
pub const FLOAT_DEPTH: f32 = 0.75;

/// How fast a character that treads water deeper than it floats rises, in studs per
/// second, whatever its `WalkSpeed`, and how fast it sinks from above.
pub const RISE_SPEED: f32 = 4.9;
pub(super) const SETTLE_SPEED: f32 = 6.0;

/// How fast it closes on its floating depth, in studs per second for each stud off.
pub(super) const FLOAT_GAIN: f32 = 7.0;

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
pub(super) const BREACH: f32 = 0.4;

/// How fast a jump under water swims up, in studs per second, and how much it adds
/// while the character swims along.
pub const JUMP_SWIM_SPEED: f32 = 13.4;
pub(super) const JUMP_SWIM_LIFT: f32 = 1.7;

/// How deep the centre of the root part may be, in studs, for a jump to leap from the
/// water instead: a voxel.
pub const JUMP_OUT_DEPTH: f32 = 4.0;

/// How fast water takes away the difference between a character's velocity and the one
/// it drifts at, per second, and how fast swimming brings it to the one it swims at.
pub(super) const WATER_DRAG: f32 = 14.0;
pub(super) const SWIM_RESPONSE: f32 = 40.0;

/// How fast a swimming body tips towards the way it swims and back, per second.
pub(super) const TILT_RATE: f32 = 11.0;

/// The share of the slope swum at that the body takes.
pub(super) const TILT_SHARE: f32 = 0.75;

/// How much nearer the ground a character lying flat is held than one standing, in
/// studs.
pub(super) const PRONE_DROP: f32 = 0.8;

/// How fast a character that may not swim sinks, in studs per second, and how fast it
/// comes to that speed, per second.
pub const SINK_SPEED: f32 = 12.5;
pub(super) const SINK_DRAG: f32 = 5.5;

/// The share of a difference taken away in `dt` seconds at a rate per second.
pub(super) fn closing(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

/// `from` brought towards `to` as a swimming body tips, and set level once near.
pub(super) fn lean_towards(from: f32, to: f32, dt: f32) -> f32 {
    let next = from + (to - from) * closing(TILT_RATE, dt);
    if (next - to).abs() < 0.005 {
        to
    } else {
        next
    }
}

/// The velocity a character that swims `way`, of length 1 at most, comes to with the
/// centre of its root part `depth` studs under the surface, and how far its body leans.
pub(super) fn swim_velocity(
    way: [f32; 3],
    length: f32,
    walk: f32,
    depth: f32,
    up: bool,
) -> ([f32; 3], f32) {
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
pub(super) fn swim<W: PhysicsWorld>(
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
