//! What the constraints share: how each end is moving, and the joints several of them
//! are made of.

use placewright_core::constraint::{cross, direction, dot, minus, with_axes};
use placewright_core::value::CFrame;

use crate::world::{BodyId, JointAxis, JointDesc, Motion, PhysicsWorld};

use super::spec::{Actuator, Axle, Limit, Relative, Spec};
use super::MOST_JOINTS;

pub(crate) const FREE: [JointAxis; 3] = [JointAxis::Free; 3];
pub(crate) const LOCKED: [JointAxis; 3] = [JointAxis::Locked; 3];

/// Below this speed, in studs or radians a second, meeting a limit is no blow.
const REBOUND_SPEED: f32 = 0.1;

/// How many steps a throw back from a limit may take. The rest of a joint takes some of
/// the speed of the first.
const MOST_THROWS: u8 = 4;

/// How near its limit, in radians, a cone gets its row.
const CONE_MARGIN: f32 = 0.05;

/// A mover this near its goal, in studs or radians, may come to rest.
const ARRIVED: f32 = 0.01;

pub(crate) fn plus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn times(a: [f32; 3], by: f32) -> [f32; 3] {
    a.map(|n| n * by)
}

/// The vector, no longer than `most`.
pub(crate) fn capped(v: [f32; 3], most: f32) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length > most && length > 0.0 {
        times(v, most.max(0.0) / length)
    } else {
        v
    }
}

/// A frame at a point whose X axis runs along a direction.
pub(crate) fn frame_along(point: [f32; 3], x: [f32; 3]) -> CFrame {
    // Whichever of the world's axes it leans on least fixes the other two.
    let across = if x[1].abs() < 0.8 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    with_axes(&CFrame::from_position(point), x, across)
}

/// One end's body now. An end on the world, or on a body that does not move, has no
/// speed and cannot be pushed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Side {
    pub(crate) body: Option<BodyId>,
    /// Where the body is.
    at: CFrame,
    pub(crate) centre: [f32; 3],
    linear: [f32; 3],
    pub(crate) angular: [f32; 3],
    /// One over its mass; zero for one that does not move.
    lightness: f32,
}

impl Side {
    fn of(body: Option<BodyId>, world: &impl PhysicsWorld) -> Side {
        let mut side = Side {
            body,
            at: CFrame::IDENTITY,
            centre: [0.0; 3],
            linear: [0.0; 3],
            angular: [0.0; 3],
            lightness: 0.0,
        };
        let Some(body) = body else {
            return side;
        };
        side.at = world.transform(body).unwrap_or(CFrame::IDENTITY);
        side.centre = side.at.position;
        if world.motion(body) == Some(Motion::Dynamic) {
            side.centre = world.center_of_mass(body).unwrap_or(side.centre);
            side.linear = world.linear_velocity(body).unwrap_or_default();
            side.angular = world.angular_velocity(body).unwrap_or_default();
            side.lightness = world.mass(body).map_or(0.0, |mass| 1.0 / mass.max(1e-6));
        }
        side
    }

    /// The speed of the body's point that is now at `point`.
    pub(crate) fn speed_at(&self, point: [f32; 3]) -> [f32; 3] {
        plus(self.linear, cross(self.angular, minus(point, self.centre)))
    }

    pub(crate) fn moves(&self) -> bool {
        self.lightness > 0.0
    }

    /// How readily the point gives way along a direction: one over the mass felt there.
    pub(crate) fn yields_at(
        &self,
        point: [f32; 3],
        along: [f32; 3],
        world: &impl PhysicsWorld,
    ) -> f32 {
        let Some(body) = self.body.filter(|_| self.moves()) else {
            return 0.0;
        };
        let lever = cross(minus(point, self.centre), along);
        self.lightness + dot(lever, world.turned_by(body, lever))
    }

    /// The same about an axis: one over the moment of inertia.
    pub(crate) fn yields_about(&self, axis: [f32; 3], world: &impl PhysicsWorld) -> f32 {
        match self.body.filter(|_| self.moves()) {
            Some(body) => dot(axis, world.turned_by(body, axis)),
            None => 0.0,
        }
    }
}

/// A push for the next step.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Push {
    pub(crate) body: BodyId,
    pub(crate) force: [f32; 3],
    pub(crate) point: [f32; 3],
    pub(crate) torque: [f32; 3],
}

/// What one axis of a constraint remembers between steps.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Slot {
    /// How fast it was going, towards more, when last looked at.
    speed: f32,
    /// How many more steps a throw back from a limit may take to reach its speed.
    throws: u8,
    /// What drives each axis, and by how much it falls short.
    trims: [Trim; 3],
    /// A winch's length of rope now.
    pub(crate) length: Option<f32>,
}

/// Makes up for what a driven axis falls short by. The world settles a joint's axes one
/// after another, so the ones that hold it together take back a little of what one that
/// is driven was given; the same little at each step, for the same load.
#[derive(Clone, Copy, Debug, Default)]
struct Trim {
    /// The speed last asked for, without what was added.
    asked: f32,
    /// What is added.
    more: f32,
}

impl Slot {
    /// The speed to ask the world for, for axis `axis` to go at `wanted`, having `speed`
    /// now. `most` is what one step's weight could take back.
    pub(crate) fn trimmed(&mut self, axis: usize, wanted: f32, speed: f32, most: f32) -> f32 {
        let trim = &mut self.trims[axis];
        let short = trim.asked - speed;
        // Further off than that, it is not strong enough, or something is in its way.
        trim.more = if short.abs() < most {
            (trim.more + short).clamp(-most, most)
        } else {
            0.0
        };
        trim.asked = wanted;
        wanted + trim.more
    }
}

/// What a constraint does in the next step.
pub(crate) struct Out {
    pub(crate) joints: [Option<JointDesc>; MOST_JOINTS],
    pub(crate) pushes: [Option<Push>; 2],
    /// Whether it is still moving its bodies, which are then not to fall asleep.
    pub(crate) busy: bool,
}

/// One constraint as it is now, and what it is to do.
pub(crate) struct Rows<'a, W: PhysicsWorld> {
    pub(crate) spec: &'a Spec,
    pub(crate) world: &'a W,
    /// Its attachments' frames in the world.
    pub(crate) frames: [CFrame; 2],
    pub(crate) sides: [Side; 2],
    pub(crate) dt: f32,
    pub(crate) out: Out,
}

impl<'a, W: PhysicsWorld> Rows<'a, W> {
    pub(crate) fn new(spec: &'a Spec, frames: [CFrame; 2], world: &'a W, dt: f32) -> Self {
        Rows {
            spec,
            world,
            frames,
            sides: spec.ends.map(|end| Side::of(end.body, world)),
            dt,
            out: Out {
                joints: [None; MOST_JOINTS],
                pushes: [None; 2],
                busy: false,
            },
        }
    }

    /// From the first attachment to the second.
    pub(crate) fn apart(&self) -> [f32; 3] {
        minus(self.frames[1].position, self.frames[0].position)
    }

    /// How fast the second attachment moves, as seen from the first's body.
    pub(crate) fn speed_apart(&self) -> [f32; 3] {
        let point = self.frames[1].position;
        minus(self.sides[1].speed_at(point), self.sides[0].speed_at(point))
    }

    /// How fast the second body turns, as seen from the first.
    pub(crate) fn turning(&self) -> [f32; 3] {
        minus(self.sides[1].angular, self.sides[0].angular)
    }

    /// The axes a vector is along, as a frame.
    pub(crate) fn axes(&self, relative: Relative) -> CFrame {
        match relative {
            Relative::First => self.frames[0],
            Relative::Second => self.frames[1],
            Relative::World => CFrame::IDENTITY,
        }
    }

    /// A joint between the attachments' own frames.
    pub(crate) fn hold(&mut self, index: usize, linear: [JointAxis; 3], angular: [JointAxis; 3]) {
        let [first, second] = self.spec.ends.map(|end| end.local);
        self.hold_from(index, first, second, linear, angular);
    }

    /// The same, from frames as the two bodies see them.
    pub(crate) fn hold_from(
        &mut self,
        index: usize,
        first_frame: CFrame,
        second_frame: CFrame,
        linear: [JointAxis; 3],
        angular: [JointAxis; 3],
    ) {
        let [first, second] = self.spec.ends.map(|end| end.body);
        let desc = |first, second, first_frame, second_frame, linear, angular| JointDesc {
            first,
            second,
            first_frame,
            second_frame,
            linear,
            angular,
        };
        self.out.joints[index] = match (first, second) {
            (first, Some(second)) => Some(desc(
                first,
                second,
                first_frame,
                second_frame,
                linear,
                angular,
            )),
            // The world is always a joint's first. Only what holds the frames together
            // is the same seen from the other side, so an attachment in the terrain is
            // turned round.
            (Some(first), None) => Some(desc(
                None,
                first,
                second_frame,
                first_frame,
                linear.map(seen_from_behind),
                angular.map(seen_from_behind),
            )),
            (None, None) => None,
        };
    }

    /// A joint between two frames in the world, on the constraint's own bodies.
    pub(crate) fn joint(
        &mut self,
        index: usize,
        first_frame: CFrame,
        second_frame: CFrame,
        linear: [JointAxis; 3],
        angular: [JointAxis; 3],
    ) {
        let first = self.sides[0].at.inverse().times(&first_frame);
        let second = self.sides[1].at.inverse().times(&second_frame);
        self.hold_from(index, first, second, linear, angular);
    }

    /// A joint that pushes the first body alone, from the world, or against the second
    /// if it `reacts`. Speeds are the first body's as the other sees it.
    pub(crate) fn pull_first(
        &mut self,
        index: usize,
        goal: CFrame,
        at: CFrame,
        reacts: bool,
        linear: [JointAxis; 3],
        angular: [JointAxis; 3],
    ) {
        let Some(body) = self.sides[0].body else {
            return;
        };
        let other = self.sides[1].body.filter(|_| reacts);
        self.out.joints[index] = Some(JointDesc {
            first: other,
            second: body,
            first_frame: match other {
                Some(_) => self.sides[1].at.inverse().times(&goal),
                None => goal,
            },
            second_frame: self.sides[0].at.inverse().times(&at),
            linear,
            angular,
        });
    }

    /// Pushes one end's body, if it moves.
    pub(crate) fn push(&mut self, end: usize, force: [f32; 3], point: [f32; 3], torque: [f32; 3]) {
        if let Some(body) = self.sides[end].body.filter(|_| self.sides[end].moves()) {
            self.out.pushes[end] = Some(Push {
                body,
                force,
                point,
                torque,
            });
        }
    }

    /// What an axle does in this step: it is at `now` and moves at `speed`. `turns`
    /// says it is an angle.
    pub(crate) fn axle(
        &mut self,
        axle: &Axle,
        slot: &mut Slot,
        now: f32,
        speed: f32,
        turns: bool,
    ) -> JointAxis {
        if let Some(limits) = axle.limits {
            if let Some(back) = rebound(slot, now, speed, limits, axle.restitution, self.dt) {
                return thrown_back(back);
            }
        }
        let most = self.world.gravity().abs() * self.dt;
        let mut driven = |velocity, max_force: f32| JointAxis::Driven {
            velocity: slot.trimmed(0, velocity, speed, most),
            max_force: max_force.max(0.0),
            limits: axle.limits,
        };
        match axle.actuator {
            Actuator::None => match axle.limits {
                Some([min, max]) => JointAxis::Limited { min, max },
                None => JointAxis::Free,
            },
            Actuator::Motor {
                velocity,
                max_force,
                acceleration,
            } => {
                let most = acceleration.max(0.0) * self.dt;
                let next = speed + (velocity - speed).clamp(-most, most);
                self.out.busy |= velocity != 0.0 && max_force > 0.0;
                driven(next, max_force)
            }
            Actuator::Servo {
                target,
                speed: most,
                max_force,
                responsiveness,
            } => {
                let mut left = target - now;
                // With nothing in the way it goes the short way round.
                if turns && axle.limits.is_none() {
                    let turn = std::f32::consts::TAU;
                    left -= (left / turn).round() * turn;
                }
                self.out.busy |= left.abs() > ARRIVED && max_force > 0.0;
                driven(
                    (left * self.gain(responsiveness)).clamp(-most, most),
                    max_force,
                )
            }
        }
    }

    /// How much of the way left a servo goes each second: half its responsiveness, as
    /// measured in Studio, and never past its goal in one step.
    pub(crate) fn gain(&self, responsiveness: f32) -> f32 {
        (responsiveness * 0.5).clamp(0.0, 1.0 / self.dt)
    }

    /// The speed a body drawn to a goal is to have after the step, having `now` with
    /// `left` to go: that of a spring that comes to rest soonest without passing the
    /// goal, swinging at half the responsiveness in radians a second. As measured in
    /// Studio.
    pub(crate) fn drawn(&self, left: [f32; 3], now: [f32; 3], responsiveness: f32) -> [f32; 3] {
        let turn = responsiveness.max(0.0) * 0.5 * self.dt;
        let pulled = plus(now, times(left, turn * turn / self.dt));
        times(pulled, 1.0 / (1.0 + 2.0 * turn + turn * turn))
    }

    /// Keeps the angle between two directions, one on each body, within `most`.
    pub(crate) fn cone(
        &mut self,
        index: usize,
        slot: &mut Slot,
        [first, second]: [[f32; 3]; 2],
        most: f32,
        restitution: f32,
    ) {
        let angle = placewright_core::constraint::angle_between(first, second);
        let Some(axis) = direction(cross(first, second)) else {
            return;
        };
        let speed = dot(self.turning(), axis);
        let back = rebound(slot, angle, speed, [-1.0, most], restitution, self.dt);
        if back.is_none() && angle + speed.abs() * self.dt * 2.0 < most - CONE_MARGIN {
            return;
        }
        let frame = frame_along(self.frames[1].position, axis);
        let row = match back {
            Some(back) => thrown_back(back),
            None => JointAxis::Limited {
                min: -3.0,
                max: most - angle,
            },
        };
        self.joint(
            index,
            frame,
            frame,
            FREE,
            [row, JointAxis::Free, JointAxis::Free],
        );
    }

    /// Keeps the distance between the attachments within bounds.
    pub(crate) fn span(
        &mut self,
        index: usize,
        slot: &mut Slot,
        limits: [f32; 2],
        restitution: f32,
    ) {
        let apart = self.apart();
        let Some(along) = direction(apart) else {
            return;
        };
        let (now, speed) = (dot(apart, along), dot(self.speed_apart(), along));
        let row = match rebound(slot, now, speed, limits, restitution, self.dt) {
            Some(back) => thrown_back(back),
            None => JointAxis::Limited {
                min: limits[0],
                max: limits[1],
            },
        };
        self.line(index, along, 0.0, row);
    }

    /// One row along the line between the attachments, measured from `from` studs out
    /// of the first.
    pub(crate) fn line(&mut self, index: usize, along: [f32; 3], from: f32, row: JointAxis) {
        let [first, second] = self.frames.map(|frame| frame.position);
        self.joint(
            index,
            frame_along(plus(first, times(along, from)), along),
            frame_along(second, along),
            [row, JointAxis::Free, JointAxis::Free],
            FREE,
        );
    }

    /// Drives a point of the first body, or its turning, to go at `wanted` as the
    /// world, or the second body, sees it, having `now`.
    pub(crate) fn drive(
        &mut self,
        index: usize,
        point: [f32; 3],
        [wanted, now]: [[f32; 3]; 2],
        limit: Limit,
        reacts: bool,
        turns: bool,
    ) {
        let (frame, most) = match limit {
            Limit::PerAxis(most, relative) => (
                self.axes(relative).with_position(point),
                most.map(|most| most.max(0.0)),
            ),
            // One axis along the push that is needed, so that its length alone is held
            // to the limit.
            Limit::None | Limit::Magnitude(_) => {
                let most = match limit {
                    Limit::Magnitude(most) => most.max(0.0),
                    _ => f32::MAX,
                };
                let needed = direction(minus(wanted, now)).unwrap_or([0.0, 1.0, 0.0]);
                (frame_along(point, needed), [most; 3])
            }
        };
        let wanted = frame.vector_to_object(wanted);
        let rows = [0, 1, 2].map(|axis| JointAxis::Driven {
            velocity: wanted[axis],
            max_force: most[axis],
            limits: None,
        });
        let (linear, angular) = if turns { (FREE, rows) } else { (rows, FREE) };
        self.pull_first(index, frame, frame, reacts, linear, angular);
    }

    /// Notes whether a mover still has some way to go.
    pub(crate) fn still(&mut self, left: f32) {
        self.out.busy |= left > ARRIVED;
    }
}

/// An axis whose two frames have changed places.
fn seen_from_behind(axis: JointAxis) -> JointAxis {
    match axis {
        JointAxis::Limited { min, max } => JointAxis::Limited {
            min: -max,
            max: -min,
        },
        JointAxis::Driven {
            velocity,
            max_force,
            limits,
        } => JointAxis::Driven {
            velocity: -velocity,
            max_force,
            limits: limits.map(|[min, max]| [-max, -min]),
        },
        same => same,
    }
}

/// A row that throws an axis back from its limit at a speed, whatever it takes.
fn thrown_back(speed: f32) -> JointAxis {
    JointAxis::Driven {
        velocity: speed,
        max_force: f32::MAX,
        limits: None,
    }
}

/// The speed an axis is to go back at from a limit it was just stopped by, if it is to
/// bounce: its restitution times the speed it met the limit at.
fn rebound(
    slot: &mut Slot,
    now: f32,
    speed: f32,
    [min, max]: [f32; 2],
    restitution: f32,
    dt: f32,
) -> Option<f32> {
    let before = std::mem::replace(&mut slot.speed, speed);
    if slot.throws > 0 {
        // `before` is the speed asked for.
        slot.throws -= 1;
        if (speed - before).abs() > before.abs() * 0.01 {
            slot.speed = before;
            return Some(before);
        }
        slot.throws = 0;
    }
    if restitution <= 0.0 || before.abs() < REBOUND_SPEED {
        return None;
    }
    let near = before.abs() * dt * 1.5 + 0.01;
    let stopped = speed * before.signum() < before.abs() * 0.5;
    let there = if before > 0.0 {
        now >= max - near
    } else {
        now <= min + near
    };
    (stopped && there).then(|| {
        slot.throws = MOST_THROWS - 1;
        slot.speed = -restitution * before;
        slot.speed
    })
}
