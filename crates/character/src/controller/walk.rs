//! One step of a character on its feet or in the air.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{
    BodyId, CapsuleDesc, GroundHit, PhysicsWorld, Surface, TerrainMaterials, TerrainWater,
};

use super::speed::running_due;
use super::swim::{
    closing, lean_towards, swim, FALL_INTO_WATER, JUMP_OUT_DEPTH, LEAVE_WATER, SINK_DRAG,
    SINK_SPEED,
};
use super::{turn_towards, yaw_towards, Body, Floor, Shape};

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
pub(super) const LAND_DISTANCE: f32 = 0.05;

/// The upward speed above which a character in the air is rising and cannot land, in
/// studs per second.
pub(super) const RISING_SPEED: f32 = 1.0;

/// The steepest floor the height is steered along ahead of time, as the upward part
/// of its normal. Steeper ones, such as the corner of a step, are left to the gain.
pub(super) const STEER_NORMAL: f32 = 0.5;

/// The flattest floor, as the upward part of its normal, that must also lie under the
/// middle of the character to hold it. A flatter one holds it wherever it touches. This
/// is what tells a slope from the edge of a ledge, which the capsule touches the same
/// way.
pub(super) const EDGE_NORMAL: f32 = 0.95;

/// An error in the standing height too small to act on, in studs. Without it the
/// arithmetic of the sweep keeps a standing character moving by hairs.
pub(super) const HEIGHT_SLACK: f32 = 0.001;

/// The upward speed above which a character that has just left the water is not held by
/// ground under it, in studs per second: it leapt.
pub(super) const LEAPING_SPEED: f32 = 20.0;

/// The capsule of a character whose root part is at `cframe`. The capsule has no
/// friction: the controller alone decides how it moves over the floor and along walls.
pub(super) fn add_capsule<W: PhysicsWorld>(
    world: &mut W,
    root: InstanceId,
    shape: &Shape,
    cframe: &CFrame,
) {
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
pub(super) fn jump_speed(model: &DataModel, humanoid: InstanceId, gravity: f32) -> f32 {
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
pub(super) fn floor_under<W: PhysicsWorld>(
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
pub(super) struct Tick {
    pub(super) gravity: f32,
    pub(super) dt: f32,
    /// Which terrain material is where, if there is terrain.
    pub(super) terrain: Option<TerrainMaterials>,
    /// Where the terrain's water is, if it has any.
    pub(super) water: Option<TerrainWater>,
}

/// The `Material` of what a character stands on: for the terrain, the material of
/// the voxel at `point`, where it stands.
pub(super) fn material_of(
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
pub(super) fn enter(
    model: &mut DataModel,
    humanoid: InstanceId,
    body: &mut Body,
    state: HumanoidState,
) {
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
pub(super) fn drive_one<W: PhysicsWorld>(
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
    let rising =
        (in_air && velocity[1] > RISING_SPEED) || (left_water && velocity[1] > LEAPING_SPEED);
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
        if let Some(now) = running_due(velocity, body.reported_speed, entered) {
            body.reported_speed = now;
            model.fire_named(humanoid, "Running", &[Value::Number(f64::from(now))]);
        }
    }
}
