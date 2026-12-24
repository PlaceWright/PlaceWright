//! The fingers of a hand that a `DigitsRigDescription` describes: how far each is
//! stretched and which way it points, and reaching for a point.

use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, PI};

use placewright_core::value::vector::{add, cross, direction, length, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use super::skeleton::{frames, hand, Label, Mapped};

/// The fingers of a hand, in the order the methods count them.
pub const FINGERS: [&str; 5] = ["Thumb", "Index", "Middle", "Ring", "Pinky"];

/// How far a finger points to the side or twists at 1, in radians.
const SWING: f64 = 50.0 / 180.0 * PI;

/// How a finger is held until something moves it: stretched out.
const STRETCHED: [f32; 3] = [1.0, 0.0, 0.0];

/// What the fingers of a hand were last told.
#[derive(Default)]
struct Controls(RefCell<[Option<[f32; 3]>; 5]>);

/// How a finger, 0 to 4, is held: how far it is stretched, 0 to 1, how far it points to
/// the side and how far it is twisted, each -1 to 1.
pub fn finger_control(model: &DataModel, description: InstanceId, finger: usize) -> [f32; 3] {
    let kept = model.attached::<Controls>(description);
    let kept = kept.ok().and_then(|kept| *kept.0.borrow().get(finger)?);
    kept.unwrap_or(STRETCHED)
}

/// A finger as it is in the T-pose, seen from the root part.
struct Finger {
    joints: [Mapped; 3],
    /// The bones, each from its joint to the next. The last is as long as the one
    /// before it, for nothing says where the finger ends.
    bones: [[f32; 3]; 3],
    /// The axis the finger curls about, which turns it down, to the palm.
    curl: [f32; 3],
}

impl Finger {
    fn of(model: &DataModel, rig: InstanceId, of: InstanceId, finger: usize) -> Option<Finger> {
        let all = hand(model, rig, of);
        let joint = |out| {
            let is = |label: &Label| matches!(label, Label::Finger(_, f, o) if (*f, *o) == (finger, out));
            all.iter()
                .find(|(label, _)| is(label))
                .map(|(_, j)| j.clone())
        };
        let joints = [joint(0)?, joint(1)?, joint(2)?];
        let [first, second, third] = [0, 1, 2].map(|out: usize| joints[out].base.position);
        let (one, two) = (sub(second, first), sub(third, second));
        // Two joints in one place are no finger.
        let along = direction(one)?;
        direction(two)?;
        let curl = direction(cross(along, [0.0, -1.0, 0.0])).unwrap_or([1.0, 0.0, 0.0]);
        Some(Finger {
            joints,
            bones: [one, two, two],
            curl,
        })
    }

    /// The turn of each joint from the T-pose for a control.
    ///
    /// The three bones and the line from the knuckle to the tip are the sides of a
    /// four-sided figure with its corners on a circle. The length of that line is what
    /// stretching gives, and Ptolemy's theorem then gives the figure's diagonals, and
    /// they its angles.
    fn turns(&self, [stretched, side, twist]: [f32; 3]) -> [CFrame; 3] {
        let [a, b, c] = self.bones.map(|bone| f64::from(length(bone)));
        let whole = a + b + c;
        // As near as the tip comes, which is a little off for the angles to be there.
        let least = (2.0 * a.max(b).max(c) - whole).max(whole * 1e-3);
        let d = least + (whole - least) * f64::from(stretched);
        let (one, two, three) = (a * b + c * d, a * d + b * c, a * c + b * d);
        let (to_third, from_second) = (three * two / one, three * one / two);
        let bend = |x: f64, y: f64, across: f64| {
            let cos = (x * x + y * y - across) / (2.0 * x * y);
            cos.clamp(-1.0, 1.0).acos()
        };
        let knuckle = bend(a, d, from_second).min(FRAC_PI_2);
        let (second, third) = (PI - bend(a, b, to_third), PI - bend(b, c, from_second));
        let about = CFrame::from_axis_angle;
        let up = [0.0, 1.0, 0.0];
        let pointed = about(up, f64::from(side) * SWING);
        let twisted = about(self.bones[0], f64::from(twist) * SWING);
        [
            pointed * twisted * about(self.curl, knuckle),
            about(self.curl, second),
            about(self.curl, third),
        ]
    }

    /// Where the tip is for a control, from the knuckle, seen from the root part of a
    /// rig in the T-pose.
    fn tip(&self, control: [f32; 3]) -> [f32; 3] {
        let bones = self.bones.iter().zip(self.turns(control)).rev();
        bones.fold([0.0; 3], |tip, (bone, turn)| {
            turn.vector_to_world(add(*bone, tip))
        })
    }

    /// The control that brings the tip nearest to a point given as [`tip`](Self::tip)
    /// gives it. It looks all over, then ever closer around the best it found.
    fn reach(&self, point: [f32; 3]) -> [f32; 3] {
        let off = |control| length(sub(self.tip(control), point));
        let mut best = (f32::INFINITY, STRETCHED);
        let consider = |best: &mut (f32, [f32; 3]), control: [f32; 3]| {
            let control = clamped(control);
            let off = off(control);
            // A twist that gains nothing is not made.
            if off < best.0 - 1e-6 {
                *best = (off, control);
                return true;
            }
            false
        };
        let around = [0.0, -0.25, 0.25, -0.5, 0.5, -0.75, 0.75, -1.0, 1.0];
        for stretched in 0..=10 {
            for side in around {
                for twist in around {
                    consider(&mut best, [stretched as f32 / 10.0, side, twist]);
                }
            }
        }
        let mut step = 0.125;
        while step > 1e-4 {
            let mut nearer = false;
            for axis in 0..3 {
                for by in [-step, step] {
                    let mut control = best.1;
                    control[axis] += by;
                    nearer |= consider(&mut best, control);
                }
            }
            if !nearer {
                step /= 2.0;
            }
        }
        best.1
    }
}

fn clamped([stretched, side, twist]: [f32; 3]) -> [f32; 3] {
    let within = |n: f32, least: f32| if n.is_nan() { 0.0 } else { n.clamp(least, 1.0) };
    [
        within(stretched, 0.0),
        within(side, -1.0),
        within(twist, -1.0),
    ]
}

/// Holds a finger, 0 to 4, as a control says, which is brought within its limits, by
/// the `Transform` of its three joints. A finger with a joint missing keeps what it was
/// told and moves nothing.
pub fn set_finger_control(
    model: &mut DataModel,
    rig: InstanceId,
    description: InstanceId,
    finger: usize,
    control: [f32; 3],
) {
    let control = clamped(control);
    if let Ok(kept) = model.attached::<Controls>(description) {
        if let Some(kept) = kept.0.borrow_mut().get_mut(finger) {
            *kept = Some(control);
        }
    }
    let Some(finger) = Finger::of(model, rig, description, finger) else {
        return;
    };
    for (joint, turn) in finger.joints.iter().zip(finger.turns(control)) {
        let transform = Value::CFrame(joint.turned(&turn));
        // Fails only for a joint already gone, which needs nothing more.
        let _ = model.set_quietly(joint.joint, "Transform", transform);
    }
}

/// Holds a finger, 0 to 4, so that its tip is as near as it can be to a point of the
/// world.
pub fn set_finger_tip(
    model: &mut DataModel,
    rig: InstanceId,
    description: InstanceId,
    finger: usize,
    point: [f32; 3],
) {
    if point.iter().any(|n| !n.is_finite()) {
        return;
    }
    let Some(found) = Finger::of(model, rig, description, finger) else {
        return;
    };
    let knuckle = &found.joints[0];
    let now = frames(model, rig, std::iter::empty()).base(knuckle.joint, true);
    // Seen from the knuckle as it is, and then as if the hand were in the T-pose.
    let point = knuckle.base.vector_to_world(now.point_to_object(point));
    let control = found.reach(point);
    set_finger_control(model, rig, description, finger, control);
}
