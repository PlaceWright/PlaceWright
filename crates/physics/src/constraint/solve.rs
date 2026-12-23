//! What each constraint does in the next part of a step, from where its attachments
//! are now.

use std::f32::consts::FRAC_PI_2;

use placewright_core::constraint::tilted;
use placewright_core::value::vector::{
    add, angle_about, angle_between, cross, direction, dot, length, scale, sub,
};
use placewright_core::value::CFrame;

use crate::world::{JointAxis, PhysicsWorld};

pub(crate) use super::rows::Slot;
use super::rows::{capped, frame_along, Out, Rows, FREE, LOCKED};
use super::spec::{Align, Drive, Kind, Limit, Relative, Spec, Winch};

/// Where in a step a force that follows the bodies is taken from, as a share of the
/// step ahead. The world holds a force still through a step and moves the bodies in
/// four parts of it; taken from here, a spring or an orbit neither gains nor loses.
const FORCE_LEAD: f32 = 0.375;

/// How stiff a spring may be against the mass it moves: at most this share of what one
/// step could take back at once.
const STIFFEST: f32 = 0.25;

/// What a spring's speed counts for beside the way a mover has left, when it is asked
/// whether it may rest: one that swings slowly is not to stop on its way.
const SPRUNG_REST: f32 = 0.5;

/// How much of the way left a rigid mover goes in a step.
const RIGID_SHARE: f32 = 0.5;

use JointAxis::{Free, Locked};

/// Works out a constraint's joints and forces.
pub(crate) fn solve<W: PhysicsWorld>(
    spec: &Spec,
    slots: &mut [Slot; 4],
    frames: [CFrame; 2],
    world: &W,
    dt: f32,
) -> Out {
    let mut rows = Rows::new(spec, frames, world, dt);
    let [first, second] = frames;
    match spec.kind {
        Kind::BallSocket {
            cone,
            twist,
            restitution,
            friction,
        } => {
            let rub = if friction > 0.0 {
                let turning = first.vector_to_object(rows.turning());
                let most = world.gravity().abs() * dt;
                [0, 1, 2].map(|axis| JointAxis::Driven {
                    velocity: slots[2].trimmed(axis, 0.0, turning[axis], most),
                    max_force: friction,
                    limits: None,
                })
            } else {
                FREE
            };
            rows.hold(0, LOCKED, rub);
            if let Some(most) = cone {
                let axes = [first.right_vector(), second.right_vector()];
                rows.cone(1, &mut slots[0], axes, most, restitution);
            }
            if let Some(limits) = twist {
                hold_twist(&mut rows, 2, &mut slots[1], limits, restitution);
            }
        }
        Kind::Hinge(axle) => {
            let axis = first.right_vector();
            let now = angle_about(axis, first.up_vector(), second.up_vector());
            let speed = dot(rows.turning(), axis);
            let turn = rows.axle(&axle, &mut slots[0], now, speed, true);
            rows.hold(0, LOCKED, [turn, Locked, Locked]);
        }
        Kind::Prismatic(axle) => {
            let axis = first.right_vector();
            let (now, speed) = (dot(rows.apart(), axis), dot(rows.speed_apart(), axis));
            let slide = rows.axle(&axle, &mut slots[0], now, speed, false);
            rows.hold(0, [slide, Locked, Locked], LOCKED);
        }
        Kind::Cylindrical {
            slide,
            turn,
            inclination,
        } => {
            let axis = first.right_vector();
            let (now, speed) = (dot(rows.apart(), axis), dot(rows.speed_apart(), axis));
            let slide = rows.axle(&slide, &mut slots[0], now, speed, false);
            rows.hold(0, [slide, Locked, Locked], FREE);
            let about = tilted(&first, inclination);
            let axis = about.right_vector();
            let now = angle_about(axis, about.up_vector(), second.up_vector());
            let speed = dot(rows.turning(), axis);
            let turn = rows.axle(&turn, &mut slots[1], now, speed, true);
            let [one, two] = spec.ends.map(|end| end.local);
            rows.hold_from(
                1,
                tilted(&one, inclination),
                two,
                FREE,
                [turn, Locked, Locked],
            );
        }
        Kind::Universal { cone, restitution } => {
            rows.hold(0, LOCKED, FREE);
            let (one, two) = (first.up_vector(), second.up_vector());
            if let Some(axis) = direction(cross(one, two)) {
                // The turn that would square the second axes.
                let off = FRAC_PI_2 - angle_between(one, two);
                let frame = frame_along(second.position, axis);
                let turned = frame.times(&about_x(off));
                rows.joint(1, turned, frame, FREE, [Locked, Free, Free]);
            }
            if let Some(most) = cone {
                let axes = [first.right_vector(), second.right_vector()];
                rows.cone(2, &mut slots[0], axes, most, restitution);
            }
        }
        Kind::Plane => rows.hold(0, [Locked, Free, Free], FREE),
        Kind::Rod { length, cones } => hold_rod(&mut rows, length, cones),
        Kind::Rope {
            length,
            restitution,
            winch,
        } => {
            rows.span(0, &mut slots[0], [-1.0, length], restitution);
            match winch {
                Some(winch) => reel(&mut rows, &mut slots[1], &winch, length),
                None => slots[1].length = None,
            }
        }
        Kind::Spring {
            free,
            stiffness,
            damping,
            max_force,
            limits,
        } => {
            let apart = rows.apart();
            let along = direction(apart).unwrap_or([0.0, 1.0, 0.0]);
            let speed = dot(rows.speed_apart(), along);
            rows.still(speed.abs() * SPRUNG_REST);
            let yields = rows.sides[0].yields_at(first.position, along, world)
                + rows.sides[1].yields_at(second.position, along, world);
            let pull = sprung(
                length(apart) - free,
                speed,
                yields,
                [stiffness, damping],
                dt,
            )
            .clamp(-max_force, max_force);
            rows.push(0, scale(along, pull), first.position, [0.0; 3]);
            rows.push(1, scale(along, -pull), second.position, [0.0; 3]);
            if let Some(limits) = limits {
                rows.span(0, &mut slots[0], limits, 0.0);
            }
        }
        Kind::TorsionSpring {
            stiffness,
            damping,
            max_torque,
            cone,
            restitution,
        } => {
            let axes = [first.up_vector(), second.up_vector()];
            if let Some(axis) = direction(cross(axes[0], axes[1])) {
                let speed = dot(rows.turning(), axis);
                rows.still(speed.abs() * SPRUNG_REST);
                let yields = rows.sides[0].yields_about(axis, world)
                    + rows.sides[1].yields_about(axis, world);
                let twist = sprung(
                    angle_between(axes[0], axes[1]),
                    speed,
                    yields,
                    [stiffness, damping],
                    dt,
                )
                .clamp(-max_torque, max_torque);
                let [one, two] = [rows.sides[0].centre, rows.sides[1].centre];
                rows.push(0, [0.0; 3], one, scale(axis, twist));
                rows.push(1, [0.0; 3], two, scale(axis, -twist));
            }
            if let Some(most) = cone {
                rows.cone(0, &mut slots[0], axes, most, restitution);
            }
        }
        Kind::LineForce {
            magnitude,
            max_force,
            inverse_square,
            at_centre,
            reaction,
        } => {
            let from = if at_centre {
                rows.sides[0].centre
            } else {
                first.position
            };
            let lead = FORCE_LEAD * dt;
            let ahead =
                |point, side: usize| add(point, scale(rows.sides[side].speed_at(point), lead));
            let apart = sub(ahead(second.position, 1), ahead(from, 0));
            if let Some(along) = direction(apart) {
                let force = if inverse_square {
                    (magnitude / dot(apart, apart)).clamp(-max_force, max_force)
                } else {
                    magnitude
                };
                rows.push(0, scale(along, force), from, [0.0; 3]);
                if reaction {
                    rows.push(1, scale(along, -force), second.position, [0.0; 3]);
                }
            }
        }
        Kind::VectorForce {
            force,
            relative,
            at_centre,
        } => {
            let point = if at_centre {
                rows.sides[0].centre
            } else {
                first.position
            };
            let force = rows.axes(relative).vector_to_world(force);
            rows.push(0, force, point, [0.0; 3]);
        }
        Kind::Torque { torque, relative } => {
            let torque = rows.axes(relative).vector_to_world(torque);
            let centre = rows.sides[0].centre;
            rows.push(0, [0.0; 3], centre, torque);
        }
        Kind::AlignPosition {
            goal,
            rigid,
            limit,
            max_velocity,
            responsiveness,
            at_centre,
            reaction,
        } => {
            let reacts = reaction && goal.is_none();
            let goal_speed = match goal {
                None if !reacts => rows.sides[1].speed_at(second.position),
                _ => [0.0; 3],
            };
            let left = sub(goal.unwrap_or(second.position), first.position);
            rows.still(length(left).max(length(goal_speed)));
            let point = if at_centre {
                rows.sides[0].centre
            } else {
                first.position
            };
            let mut now = rows.sides[0].speed_at(point);
            if reacts {
                now = sub(now, rows.sides[1].speed_at(point));
            }
            let (wanted, limit) = if rigid {
                (scale(left, RIGID_SHARE / dt), Limit::None)
            } else {
                let drawn = rows.drawn(left, sub(now, goal_speed), responsiveness);
                (capped(drawn, max_velocity), limit)
            };
            let wanted = add(goal_speed, wanted);
            if !reacts {
                // What gravity will add before the push is worked out.
                now[1] -= world.gravity() * dt;
            }
            rows.drive(0, point, [wanted, now], limit, reacts, false);
        }
        Kind::AlignOrientation {
            goal,
            align,
            rigid,
            max_torque,
            max_velocity,
            responsiveness,
            reaction,
        } => {
            let reacts = reaction && goal.is_none();
            let frame = goal.unwrap_or(second);
            let axis = first.right_vector();
            // The turn left, about the way it goes.
            let left = match align {
                Align::All => turn_between(&first, &frame),
                Align::Parallel => arc(axis, frame.right_vector()),
                Align::LookAt(place) => {
                    let to = sub(place.unwrap_or(second.position), first.position);
                    arc(axis, direction(to).unwrap_or(axis))
                }
                Align::Perpendicular => {
                    let to = frame.right_vector();
                    let about = direction(cross(axis, to)).unwrap_or(first.up_vector());
                    scale(about, angle_between(axis, to) - FRAC_PI_2)
                }
            };
            let goal_speed = match (goal, align) {
                (None, Align::All) if !reacts => rows.sides[1].angular,
                _ => [0.0; 3],
            };
            rows.still(length(left).max(length(goal_speed)));
            let mut now = rows.sides[0].angular;
            if reacts {
                now = sub(now, rows.sides[1].angular);
            }
            let (wanted, limit) = if rigid {
                (scale(left, RIGID_SHARE / dt), f32::MAX)
            } else {
                let drawn = rows.drawn(left, sub(now, goal_speed), responsiveness);
                (capped(drawn, max_velocity), max_torque)
            };
            let mut wanted = add(goal_speed, wanted);
            if align != Align::All {
                // It may turn as it likes about its own axis.
                wanted = add(wanted, scale(axis, dot(now, axis) - dot(wanted, axis)));
            }
            let limit = Limit::Magnitude(limit);
            rows.drive(0, first.position, [wanted, now], limit, reacts, true);
        }
        Kind::LinearVelocity {
            drive,
            relative,
            limit,
            reaction,
        } => push_along(&mut rows, drive, relative, limit, reaction),
        Kind::AngularVelocity {
            velocity,
            relative,
            max_torque,
            reaction,
        } => {
            let mut wanted = rows.axes(relative).vector_to_world(velocity);
            let mut now = rows.sides[0].angular;
            let reacts = reaction && relative == Relative::Second;
            if reacts {
                now = sub(now, rows.sides[1].angular);
            } else if relative == Relative::Second {
                wanted = add(wanted, rows.sides[1].angular);
            }
            rows.still(length(wanted));
            let limit = Limit::Magnitude(max_torque);
            rows.drive(0, first.position, [wanted, now], limit, reacts, true);
        }
        Kind::Animation {
            transform,
            linear,
            angular,
        } => {
            let pull = |[frequency, ratio, max_force]: [f32; 3]| {
                if frequency > 0.0 && max_force > 0.0 {
                    [JointAxis::Sprung {
                        frequency,
                        ratio,
                        max_force,
                    }; 3]
                } else {
                    FREE
                }
            };
            let goal = first.times(&transform);
            let off = length(sub(goal.position, second.position))
                .max(length(turn_between(&goal, &second)));
            rows.still(off);
            let [one, two] = spec.ends.map(|end| end.local);
            rows.hold_from(0, one.times(&transform), two, pull(linear), pull(angular));
        }
    }
    rows.out
}

fn about_x(angle: f32) -> CFrame {
    CFrame::from_euler_xyz_radians([f64::from(angle), 0.0, 0.0])
}

/// The turn that takes one direction to another by the shortest way: its axis times its
/// angle.
pub(crate) fn arc(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    match direction(cross(from, to)) {
        Some(axis) => scale(axis, angle_between(from, to)),
        // The same way, or right round about any axis across it.
        None if dot(from, to) < 0.0 => {
            let frame = frame_along([0.0; 3], from);
            scale(frame.up_vector(), std::f32::consts::PI)
        }
        None => [0.0; 3],
    }
}

/// The turn that takes one frame's axes to another's: its axis in the world times its
/// angle, from 0 to π.
pub(crate) fn turn_between(from: &CFrame, to: &CFrame) -> [f32; 3] {
    let still = from.with_position([0.0; 3]);
    let turn = to.with_position([0.0; 3]).times(&still.inverse());
    let [x, y, z, w] = turn.to_quaternion();
    let sine = (x * x + y * y + z * z).sqrt();
    if sine < 1e-9 {
        return [0.0; 3];
    }
    let way = if w < 0.0 { -1.0 } else { 1.0 };
    let angle = 2.0 * sine.atan2(w.abs());
    [x, y, z].map(|n| (n * way / sine * angle) as f32)
}

/// A spring's pull: `stiffness` times how far it is `off` its rest and `damping` times
/// how fast it goes, for something that `yields` so readily.
fn sprung(off: f32, speed: f32, yields: f32, [stiffness, damping]: [f32; 2], dt: f32) -> f32 {
    if yields <= 0.0 {
        return 0.0;
    }
    let mass = 1.0 / yields;
    let stiffness = stiffness.min(STIFFEST * mass / (dt * dt));
    // What damping takes away over the step, which is never more than there is.
    let slowed = mass / dt * (1.0 - (-damping * dt / mass).exp());
    stiffness * (off + speed * FORCE_LEAD * dt) + slowed * speed
}

/// Keeps how far the second attachment is twisted about the first's axis, whatever way
/// it leans, within bounds.
fn hold_twist<W: PhysicsWorld>(
    rows: &mut Rows<W>,
    index: usize,
    slot: &mut Slot,
    limits: [f32; 2],
    restitution: f32,
) {
    let [first, second] = rows.frames;
    let (one, two) = (first.right_vector(), second.right_vector());
    let share = 1.0 + dot(one, two);
    // Bent right back, there is no telling twist from lean.
    if share < 0.05 {
        return;
    }
    let sum = add(one, two);
    let up = second.up_vector();
    let straight = sub(up, scale(sum, dot(one, up) / share));
    let now = angle_about(one, first.up_vector(), straight);
    let Some(axis) = direction(sum) else {
        return;
    };
    // The twist changes this much for each radian turned about the axis.
    let scale = length(sum) / share;
    let axle = super::spec::Axle {
        actuator: super::spec::Actuator::None,
        limits: Some(limits.map(|limit| (limit - now) / scale)),
        restitution,
    };
    let speed = dot(rows.turning(), axis);
    let row = rows.axle(&axle, slot, 0.0, speed, true);
    let frame = frame_along(second.position, axis);
    rows.joint(index, frame, frame, FREE, [row, Free, Free]);
}

/// Holds a rod to its length, and within a cone about each attachment's axis.
fn hold_rod<W: PhysicsWorld>(rows: &mut Rows<W>, length: f32, cones: Option<[f32; 2]>) {
    let Some(along) = direction(rows.apart()) else {
        return;
    };
    rows.line(0, along, length, Locked);
    let Some(cones) = cones else {
        return;
    };
    let points = rows.frames.map(|frame| frame.position);
    for (end, most) in cones.into_iter().enumerate() {
        let axis = rows.frames[end].right_vector();
        let angle = angle_between(axis, along);
        let Some(about) = direction(cross(axis, along)) else {
            continue;
        };
        if angle < most - 0.1 {
            continue;
        }
        // The rod leans further as its far end goes this way, seen from the end whose
        // axis it is; the row is the same seen from either.
        let mut way = cross(about, along);
        if end == 1 {
            way = scale(way, -1.0);
        }
        let far = points[1 - end];
        let frame = frame_along(far, way);
        let left = JointAxis::Limited {
            min: -1e6,
            max: (most - angle) * length,
        };
        let row = if end == 0 {
            left
        } else {
            JointAxis::Limited {
                min: -(most - angle) * length,
                max: 1e6,
            }
        };
        rows.joint(1 + end, frame, frame, [row, Free, Free], FREE);
    }
}

/// Reels a rope in or out towards the winch's target. A winch only ever pulls.
fn reel<W: PhysicsWorld>(rows: &mut Rows<W>, slot: &mut Slot, winch: &Winch, length: f32) {
    let apart = rows.apart();
    let Some(along) = direction(apart) else {
        return;
    };
    let (now, speed) = (dot(apart, along), dot(rows.speed_apart(), along));
    let target = winch.target.min(length);
    let mut out = slot.length.unwrap_or(now);
    // Slack is taken in at once.
    if target < out {
        out = out.min(now.max(target));
    }
    let most = winch.speed;
    let rate = ((target - out) * rows.gain(winch.responsiveness)).clamp(-most, most);
    rows.still((target - out).abs());
    let wanted = rate + (out - now) * RIGID_SHARE / rows.dt;
    out += rate * rows.dt;
    slot.length = Some(out);
    // Slack rope does nothing, and one already coming in faster is slack.
    let free = speed - rows.world.gravity() * rows.dt * along[1].abs();
    if now < out - 0.05 || free < wanted - rows.world.gravity() * rows.dt * 2.0 {
        return;
    }
    rows.line(
        1,
        along,
        0.0,
        JointAxis::Driven {
            velocity: wanted,
            max_force: winch.force,
            limits: None,
        },
    );
}

/// What a `LinearVelocity` does.
fn push_along<W: PhysicsWorld>(
    rows: &mut Rows<W>,
    drive: Drive,
    relative: Relative,
    limit: Limit,
    reaction: bool,
) {
    let point = rows.sides[0].centre;
    let axes = rows.axes(relative);
    let reacts = reaction && relative == Relative::Second;
    // The speed it is all measured against.
    let base = if relative == Relative::Second {
        rows.sides[1].speed_at(point)
    } else {
        [0.0; 3]
    };
    let mut now = sub(rows.sides[0].speed_at(point), base);
    if !reacts {
        now[1] -= rows.world.gravity() * rows.dt;
    }
    let shown = |wanted: [f32; 3]| {
        if reacts {
            wanted
        } else {
            add(wanted, base)
        }
    };
    let along = |way: [f32; 3], speed: f32, most: f32| {
        (
            way,
            JointAxis::Driven {
                velocity: speed + if reacts { 0.0 } else { dot(base, way) },
                max_force: most,
                limits: None,
            },
        )
    };
    match drive {
        Drive::Vector(velocity) => {
            let wanted = axes.vector_to_world(velocity);
            rows.still(length(velocity));
            rows.drive(0, point, [shown(wanted), shown(now)], limit, reacts, false);
        }
        Drive::Line(way, speed) => {
            rows.still(speed.abs());
            let most = match limit {
                Limit::None => f32::MAX,
                Limit::Magnitude(most) => most,
                Limit::PerAxis(most, _) => most[0],
            };
            let (way, row) = along(axes.vector_to_world(way), speed, most.max(0.0));
            let frame = frame_along(point, way);
            rows.pull_first(0, frame, frame, reacts, [row, Free, Free], FREE);
        }
        Drive::Plane(ways, velocity) => {
            rows.still(velocity[0].abs().max(velocity[1].abs()));
            let ways = ways.map(|way| axes.vector_to_world(way));
            let velocity = add(scale(ways[0], velocity[0]), scale(ways[1], velocity[1]));
            let needed = sub(velocity, now);
            let flat = add(
                scale(ways[0], dot(needed, ways[0])),
                scale(ways[1], dot(needed, ways[1])),
            );
            let (first, most) = match limit {
                Limit::PerAxis(most, _) => (ways[0], [most[0], most[1]]),
                Limit::Magnitude(most) => (direction(flat).unwrap_or(ways[0]), [most; 2]),
                Limit::None => (ways[0], [f32::MAX; 2]),
            };
            let second = cross(cross(ways[0], ways[1]), first);
            let frame = placewright_core::constraint::with_axes(
                &CFrame::from_position(point),
                first,
                second,
            );
            let (_, one) = along(first, dot(velocity, first), most[0].max(0.0));
            let (_, two) = along(second, dot(velocity, second), most[1].max(0.0));
            rows.pull_first(0, frame, frame, reacts, [one, two, Free], FREE);
        }
    }
}
