//! Climbing trusses and ladders.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::vector::{dot, scale};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, PhysicsWorld, RayHit};

use super::body::{turn_towards, yaw_towards, Body};
use super::speed::climbing_due;
use super::walk::{enter, flat, floor_under, jump_speed, Tick, HEIGHT_SLACK, TURN_RATE};

/// How fast a character climbs, as a share of its `WalkSpeed`, as documented.
pub const CLIMB_SPEED: f32 = 0.7;

/// How far ahead of its body a character takes hold of what it climbs, in studs.
pub const CLIMB_REACH: f32 = 0.75;

/// The space between two rungs of a ladder of parts, in studs: less is a wall, more is
/// a window.
pub const RUNG_GAP: [f32; 2] = [0.25, 2.5];

/// How far a rung may stand ahead of another, in studs. Steps stand further.
const RUNG_DEPTH: f32 = 0.5;

/// How far apart the rays that look for rungs are, in studs.
const RAY_STEP: f32 = 0.25;

/// How long a character that let go may not take hold again, in seconds.
const LET_GO_SECONDS: f32 = 0.5;

/// How fast one is brought to where it holds on, per second.
const HOLD_GAIN: f32 = 10.0;

/// What a character has before it to climb.
struct Hold {
    /// How far ahead of the middle of its body it is.
    distance: f32,
    /// The way out of it over the ground, if it has one.
    out: Option<[f32; 3]>,
}

/// Looks for something to climb the way `ahead` points. One that `climbs` already holds
/// on by the last rung.
fn hold<W: PhysicsWorld>(
    model: &DataModel,
    world: &W,
    body: &Body,
    ahead: [f32; 3],
    climbs: bool,
) -> Option<Hold> {
    let id = BodyId::Instance(body.root);
    let [x, y, z] = world.transform(id)?.position;
    let shape = &body.shape;
    let feet = y - shape.height / 2.0 - shape.float;
    let reach = shape.radius + CLIMB_REACH;
    let top = shape.float + shape.height;
    let mut last: Option<(f32, f32)> = None;
    let mut ladder: Option<Hold> = None;
    let mut height = RAY_STEP / 2.0;
    while height < top {
        let hit = world.cast_ray([x, feet + height, z], ahead, reach, Some(id));
        if let Some(hit) = hit.filter(|hit| hit.normal[1].abs() < 0.7) {
            let found = Hold {
                distance: hit.distance,
                out: outwards(&hit),
            };
            let truss = matches!(hit.body, BodyId::Instance(part)
                if model.is_a(part, "TrussPart").unwrap_or(false));
            // A rung above the hips holds nobody on alone.
            if truss || (climbs && height < shape.float + shape.height / 2.0) {
                return Some(found);
            }
            if let Some((under, distance)) = last {
                let gap = height - under - RAY_STEP;
                let rung = (distance - hit.distance).abs() <= RUNG_DEPTH;
                if rung && ladder.is_none() && (RUNG_GAP[0]..=RUNG_GAP[1]).contains(&gap) {
                    ladder = Some(found);
                }
            }
            last = Some((height, hit.distance));
        }
        height += RAY_STEP;
    }
    ladder
}

fn outwards(hit: &RayHit) -> Option<[f32; 3]> {
    let [x, _, z] = hit.normal;
    let flat = x.hypot(z);
    (flat > 0.5).then(|| [x / flat, 0.0, z / flat])
}

/// One step of a character that climbs, or takes hold: true if it does. Walking
/// towards what it holds climbs, walking away climbs down, and a jump lets go.
pub(super) fn climb<W: PhysicsWorld>(
    model: &mut DataModel,
    world: &mut W,
    humanoid: InstanceId,
    body: &mut Body,
    tick: &Tick,
) -> bool {
    let direction = flat(body.way);
    let climbs = body.state == HumanoidState::Climbing;
    let may = humanoid::state_enabled(model, humanoid, HumanoidState::Climbing);
    let asked = dot(direction, direction).sqrt();
    if !may || body.no_climb > 0.0 || !(climbs || asked > 0.1) {
        return false;
    }
    let id = BodyId::Instance(body.root);
    let ahead = if climbs {
        [-body.yaw.sin(), 0.0, -body.yaw.cos()]
    } else {
        scale(direction, 1.0 / asked)
    };
    let speed = model.read(humanoid).number("WalkSpeed", 16.0).max(0.0) * CLIMB_SPEED;
    let velocity = world.linear_velocity(id).unwrap_or_default();
    let mut up = dot(direction, ahead);
    let Some(held) = hold(model, world, body, ahead, climbs) else {
        let may = humanoid::state_enabled(model, humanoid, HumanoidState::Freefall);
        if !(climbs && up > 0.1 && may) {
            return false;
        }
        // Over the top it steps onto what is there.
        body.no_climb = LET_GO_SECONDS;
        enter(model, humanoid, body, HumanoidState::Freefall);
        world.set_gravity_scale(id, 1.0);
        body.weightless = false;
        let walk = speed / CLIMB_SPEED;
        world.set_linear_velocity(id, [ahead[0] * walk, velocity[1], ahead[2] * walk]);
        return true;
    };
    if up < -0.1 && climbs {
        // At the bottom it walks off.
        let floor = floor_under(model, world, humanoid, body, HEIGHT_SLACK);
        if floor.is_some_and(|floor| floor.above <= HEIGHT_SLACK) {
            body.no_climb = LET_GO_SECONDS;
            return false;
        }
    } else if up.abs() <= 0.1 {
        up = 0.0;
    }
    if climbs && model.read(humanoid).flag("Jump", false) {
        let _ = model.set(humanoid, "Jump", Value::Bool(false));
        let leap = jump_speed(model, humanoid, tick.gravity);
        let may = humanoid::state_enabled(model, humanoid, HumanoidState::Jumping);
        if may && leap > 0.0 {
            let walk = speed / CLIMB_SPEED;
            body.no_climb = LET_GO_SECONDS;
            enter(model, humanoid, body, HumanoidState::Jumping);
            world.set_gravity_scale(id, 1.0);
            body.weightless = false;
            world.set_linear_velocity(id, [-ahead[0] * walk, leap, -ahead[2] * walk]);
            return true;
        }
    }

    enter(model, humanoid, body, HumanoidState::Climbing);
    let air = Value::enum_item("Material", 1792);
    let _ = model.set_unchecked(humanoid, "FloorMaterial", air);
    if let Some(out) = held.out {
        if let Some(yaw) = yaw_towards(-out[0], -out[2]) {
            body.yaw = turn_towards(body.yaw, yaw, TURN_RATE * tick.dt);
        }
    }
    body.tilt = 0.0;
    // Sideways as it was asked, and towards what it holds until it is against it.
    let side = [-ahead[2], 0.0, ahead[0]];
    let sideways = dot(direction, side) * speed;
    let closing = (held.distance - body.shape.radius - 0.05) * HOLD_GAIN;
    let closing = closing.clamp(-speed.max(4.0), speed.max(4.0));
    world.set_gravity_scale(id, 0.0);
    body.weightless = true;
    world.set_linear_velocity(
        id,
        [
            ahead[0] * closing + side[0] * sideways,
            up.clamp(-1.0, 1.0) * speed,
            ahead[2] * closing + side[2] * sideways,
        ],
    );
    if let Some(now) = climbing_due(velocity, body.reported_speed, !climbs) {
        body.reported_speed = now;
        model.fire_named(humanoid, "Climbing", &[Value::Number(f64::from(now))]);
    }
    true
}
