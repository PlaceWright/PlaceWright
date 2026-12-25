//! Where a drag wants a thing to be, from where the cursor points. Only geometry: it
//! knows no tree.

use placewright_core::value::vector::{
    add, angle_about, cross, direction, dot, length, scale, sub,
};
use placewright_core::value::CFrame;

type Vector = [f32; 3];
pub type Ray = (Vector, Vector);

/// How a drag moves a thing, with its axis in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Line(Vector),
    Plane(Vector),
    /// Across the camera's view.
    View,
    Turn(Vector),
    /// How much of a roll and of a pull outside the ball counts.
    Ball {
        roll: f32,
        pull: f32,
    },
}

/// How edge-on a plane may be seen before the cursor no longer tells where on it.
const EDGE_ON: f32 = 0.02;
/// The same for the plane something turns in, which is then turned as by its rim.
const TURN_EDGE_ON: f32 = 0.15;
/// How far away the cursor may point on a plane.
const FARTHEST: f32 = 10_000.0;

/// What is being moved: where its pivot is to be, and the point of it held.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    /// The pivot and the point as it was taken hold of, or last taken hold of anew.
    base: CFrame,
    grip: Vector,
    /// How far it has turned since, in radians, and at what angle the cursor was.
    pub turned: f32,
    angle: f32,
    /// Where the cursor was on the plane of the ball.
    ball: Option<Vector>,
    /// Where the pivot is to be.
    pub wanted: CFrame,
}

/// Where a ray meets the plane through a point, if it does in front.
fn on_plane((from, along): Ray, at: Vector, normal: Vector) -> Option<Vector> {
    let along = direction(along)?;
    let facing = dot(along, normal);
    if facing.abs() < EDGE_ON {
        return None;
    }
    let far = dot(sub(at, from), normal) / facing;
    (far > 0.0 && far < FARTHEST).then(|| add(from, scale(along, far)))
}

/// How far along a line through a point the place nearest to a ray is.
fn on_line((from, along): Ray, at: Vector, axis: Vector) -> Option<f32> {
    let along = direction(along)?;
    let between = sub(at, from);
    let share = dot(axis, along);
    let square = 1.0 - share * share;
    if square < EDGE_ON * EDGE_ON {
        return None;
    }
    let far = (share * dot(along, between) - dot(axis, between)) / square;
    (far.abs() < FARTHEST).then_some(far)
}

/// A frame turned about a point.
pub fn turned_about(frame: &CFrame, middle: Vector, turn: &CFrame) -> CFrame {
    let arm = turn.vector_to_world(sub(frame.position, middle));
    turn.times(&frame.with_position([0.0; 3]))
        .with_position(add(middle, arm))
}

impl Motion {
    pub fn new(pivot: CFrame, grip: Vector) -> Motion {
        Motion {
            base: pivot,
            grip,
            turned: 0.0,
            angle: 0.0,
            ball: None,
            wanted: pivot,
        }
    }

    /// The point held, where the pivot now is.
    pub fn held(&self, pivot: &CFrame) -> Vector {
        pivot.point_to_world(self.base.point_to_object(self.grip))
    }

    pub fn base(&self) -> CFrame {
        self.base
    }

    /// Takes hold of it anew where it is, at the point held.
    pub fn grip_anew(&mut self, pivot: CFrame) {
        let grip = self.held(&pivot);
        *self = Motion::new(pivot, grip);
    }

    /// Follows the cursor. What it cannot tell from it stays as it was.
    pub fn follow(&mut self, way: Way, ray: Ray, view: &CFrame) {
        match way {
            Way::Line(axis) => {
                if let Some(far) = on_line(ray, self.grip, axis) {
                    self.shift(scale(axis, far));
                }
            }
            Way::Plane(normal) => {
                if let Some(at) = on_plane(ray, self.grip, normal) {
                    self.shift(sub(at, self.grip));
                }
            }
            Way::View => {
                // The plane is the one it is in now, as the camera faces it now.
                let now = self.held(&self.wanted);
                if let Some(at) = on_plane(ray, now, view.look_vector()) {
                    self.shift(sub(at, self.grip));
                }
            }
            Way::Turn(axis) => self.turn(axis, ray),
            Way::Ball { roll, pull } => self.roll(ray, view, roll, pull),
        }
    }

    fn shift(&mut self, by: Vector) {
        self.wanted = self.base.with_position(add(self.base.position, by));
    }

    fn turn(&mut self, axis: Vector, ray: Ray) {
        let middle = self.base.position;
        let flat = |v: Vector| sub(v, scale(axis, dot(v, axis)));
        let arm = flat(sub(self.grip, middle));
        let facing = direction(ray.1).map_or(0.0, |along| dot(along, axis).abs());
        let rim = cross(axis, arm);
        let angle = if facing < TURN_EDGE_ON && length(arm) > 1e-3 {
            // Seen from its edge, the rim runs along a line.
            let Some(tangent) = direction(rim) else {
                return;
            };
            match on_line(ray, self.grip, tangent) {
                Some(far) => far / length(arm),
                None => return,
            }
        } else {
            let Some(at) = on_plane(ray, self.grip, axis) else {
                return;
            };
            let to = flat(sub(at, middle));
            if length(to) < 1e-3 {
                return;
            }
            if length(arm) < 1e-3 {
                // Held at its middle: the first way it is pulled is where it was held.
                self.grip = add(self.grip, to);
                return;
            }
            angle_about(axis, arm, to)
        };
        let whole = std::f32::consts::TAU;
        let step = (angle - self.angle + whole / 2.0).rem_euclid(whole) - whole / 2.0;
        self.angle = angle;
        self.turned += step;
        let turn = CFrame::from_axis_angle(axis, f64::from(self.turned));
        self.wanted = turned_about(&self.base, middle, &turn);
    }

    fn roll(&mut self, ray: Ray, view: &CFrame, roll: f32, pull: f32) {
        let middle = self.base.position;
        let radius = length(sub(self.grip, middle)).max(0.1);
        let front = view.back_vector();
        let Some(at) = on_plane(ray, middle, front) else {
            return;
        };
        let now = sub(at, middle);
        let Some(before) = self.ball.replace(now) else {
            return;
        };
        // Where on the ball a point of the plane is; outside, its edge.
        let onto = |v: Vector| {
            let far = length(v);
            if far >= radius {
                scale(v, 1.0 / far)
            } else {
                let rise = (radius * radius - far * far).sqrt();
                scale(add(v, scale(front, rise)), 1.0 / radius)
            }
        };
        let (a, b) = (onto(before), onto(now));
        let outside = |v: Vector| (length(v) - radius).max(0.0);
        let mut turn = CFrame::between_directions(a, b);
        if outside(before) > 0.0 && outside(now) > 0.0 {
            let angle = angle_about(front, a, b) * roll;
            turn = CFrame::from_axis_angle(front, f64::from(angle));
        }
        let pulled = (outside(now) - outside(before)) / radius * pull;
        if let Some(axis) = direction(cross(front, now)).filter(|_| pulled != 0.0) {
            turn = CFrame::from_axis_angle(axis, f64::from(pulled)).times(&turn);
        }
        let turned = turn.times(&self.wanted.with_position([0.0; 3]));
        self.wanted = turned.with_position(self.wanted.position).orthonormalized();
    }
}

/// How far a frame is turned about an axis from none, in radians.
pub fn twist(frame: &CFrame, axis: Vector) -> f32 {
    let [x, y, z, w] = frame.to_quaternion();
    let along = x * f64::from(axis[0]) + y * f64::from(axis[1]) + z * f64::from(axis[2]);
    let angle = 2.0 * along.atan2(w);
    let whole = std::f64::consts::TAU;
    ((angle + whole / 2.0).rem_euclid(whole) - whole / 2.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const Y: Vector = [0.0, 1.0, 0.0];

    /// The camera, ten studs back and ten up, and a ray from it through a point.
    fn view() -> CFrame {
        CFrame::look_at([0.0, 10.0, 10.0], [0.0; 3], Y)
    }

    fn through(point: Vector) -> Ray {
        let from = view().position;
        (from, sub(point, from))
    }

    fn near(a: Vector, b: Vector) {
        assert!(length(sub(a, b)) < 1e-2, "{a:?} is not {b:?}");
    }

    #[test]
    fn what_moves_along_a_line_or_a_plane_keeps_to_it() {
        let grip = [0.0, 1.0, 1.0];
        let mut motion = Motion::new(CFrame::IDENTITY, grip);
        motion.follow(Way::Line(Y), through([0.0, 4.0, 1.0]), &view());
        near(motion.wanted.position, [0.0, 3.0, 0.0]);
        let mut motion = Motion::new(CFrame::IDENTITY, grip);
        motion.follow(Way::Plane(Y), through([5.0, 1.0, -2.0]), &view());
        near(motion.wanted.position, [5.0, 0.0, -3.0]);
        // A cursor above the horizon points at no place of the plane.
        motion.follow(
            Way::Plane(Y),
            ([0.0, 10.0, 10.0], [0.0, 0.5, -1.0]),
            &view(),
        );
        near(motion.wanted.position, [5.0, 0.0, -3.0]);
    }

    #[test]
    fn what_moves_across_the_view_stays_as_far_from_it() {
        let mut motion = Motion::new(CFrame::IDENTITY, [0.0; 3]);
        let to = view().point_to_world([3.0, 2.0, -200.0_f32.sqrt()]);
        motion.follow(Way::View, through(to), &view());
        near(motion.wanted.position, to);
    }

    #[test]
    fn what_turns_goes_round_with_the_cursor_more_than_once() {
        let mut motion = Motion::new(CFrame::from_position([1.0, 0.0, 0.0]), [3.0, 0.0, 0.0]);
        for step in 1..=30 {
            let angle = step as f32 * 0.25;
            let at = [1.0 + 2.0 * angle.cos(), 0.0, -2.0 * angle.sin()];
            motion.follow(Way::Turn(Y), through(at), &view());
        }
        assert!((motion.turned - 7.5).abs() < 0.01, "{}", motion.turned);
        near(motion.wanted.position, [1.0, 0.0, 0.0]);
        let turn = CFrame::from_axis_angle(Y, 0.5);
        assert!((twist(&turn, Y) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn what_turns_is_turned_by_its_rim_when_seen_from_its_edge() {
        let level = CFrame::look_at([0.0, 0.0, 10.0], [0.0; 3], Y);
        let mut motion = Motion::new(CFrame::IDENTITY, [0.0, 0.0, 2.0]);
        let ray = ([0.0, 0.0, 10.0], [1.0, 0.0, -8.0]);
        motion.follow(Way::Turn(Y), ray, &level);
        assert!((motion.turned - 0.5).abs() < 0.05, "{}", motion.turned);
    }

    #[test]
    fn a_ball_rolls_after_the_cursor_and_outside_it_only_as_its_factors_say() {
        let level = CFrame::look_at([0.0, 0.0, 10.0], [0.0; 3], Y);
        let ray = |x: f32, y: f32| ([0.0, 0.0, 10.0], [x, y, -10.0]);
        let mut motion = Motion::new(CFrame::IDENTITY, [0.0, 0.0, 2.0]);
        let ball = |roll, pull| Way::Ball { roll, pull };
        motion.follow(ball(1.0, 1.0), ray(0.0, 0.0), &level);
        motion.follow(ball(1.0, 1.0), ray(1.0, 0.0), &level);
        // Its front goes right.
        assert!(motion.wanted.back_vector()[0] > 0.4);
        let mut motion = Motion::new(CFrame::IDENTITY, [0.0, 0.0, 2.0]);
        motion.follow(ball(0.0, 0.0), ray(3.0, 0.0), &level);
        motion.follow(ball(0.0, 0.0), ray(0.0, 4.0), &level);
        near(motion.wanted.right_vector(), [1.0, 0.0, 0.0]);
        motion.follow(ball(1.0, 0.0), ray(-4.0, 0.0), &level);
        near(motion.wanted.right_vector(), [0.0, 1.0, 0.0]);
        near(motion.wanted.position, [0.0; 3]);
    }
}
