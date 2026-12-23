//! What a clip holds for one joint, or for one number of a face: keyframes, or curves.

use placewright_core::value::CFrame;

use crate::clip::{Easing, Key};
use crate::curve::{float_at, rotation_at, FloatKey, RotationKey, RotationOrder, Timed};
use crate::pose::JointPose;

/// How a curve animation turns a joint.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Turn {
    /// It does not.
    #[default]
    None,
    /// By angles in radians about X, Y and Z, made in an order. An angle with no keys
    /// is zero.
    Angles([Vec<FloatKey>; 3], RotationOrder),
    /// By whole turns.
    Turns(Vec<RotationKey>),
}

/// The curves of one joint: where it moves along X, Y and Z, in studs, and how it
/// turns. An axis with no keys stays at zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JointCurves {
    /// The `Position` curve of each axis.
    pub position: [Vec<FloatKey>; 3],
    /// The `Rotation` curve.
    pub rotation: Turn,
}

/// Three values that move together, each zero where it has no keys.
fn three(curves: &[Vec<FloatKey>; 3], time: f64) -> [f64; 3] {
    [0, 1, 2].map(|axis| float_at(&curves[axis], time).unwrap_or(0.0))
}

/// The turn that three angles in radians make in an order.
pub fn turn_of(angles: [f64; 3], order: RotationOrder) -> CFrame {
    order.axes().iter().fold(CFrame::IDENTITY, |turn, &axis| {
        let mut one = [0.0; 3];
        one[axis] = angles[axis];
        turn.times(&CFrame::from_euler_xyz_radians(one))
    })
}

impl JointCurves {
    fn at(&self, time: f64) -> JointPose {
        let rotation = match &self.rotation {
            Turn::None => JointPose::REST.rotation,
            Turn::Angles(angles, order) => turn_of(three(angles, time), *order).to_quaternion(),
            Turn::Turns(keys) => rotation_at(keys, time).unwrap_or(JointPose::REST.rotation),
        };
        JointPose::new(rotation, three(&self.position, time))
    }

    fn end(&self) -> f64 {
        let angles: &[Vec<FloatKey>] = match &self.rotation {
            Turn::Angles(angles, _) => angles,
            _ => &[],
        };
        let turns = match &self.rotation {
            Turn::Turns(keys) => last(keys),
            _ => 0.0,
        };
        let floats = self.position.iter().chain(angles).map(|keys| last(keys));
        floats.fold(turns, f64::max)
    }
}

/// The time of the last key, or zero for no keys.
pub(crate) fn last<K: Timed>(keys: &[K]) -> f64 {
    keys.last().map_or(0.0, Timed::time)
}

/// What a clip holds for one joint.
#[derive(Clone, Debug, PartialEq)]
pub enum Channel {
    /// Poses at times.
    Keys(Vec<Key>),
    /// Curves.
    Curves(Box<JointCurves>),
}

impl Channel {
    /// The joint's pose at a time.
    pub fn at(&self, time: f64) -> JointPose {
        match self {
            Channel::Keys(keys) => match between(keys, time) {
                Some((before, after, share)) => before.pose.lerp(&after.pose, share),
                None => JointPose::REST,
            },
            Channel::Curves(curves) => curves.at(time),
        }
    }

    /// The time of its last key.
    pub fn end(&self) -> f64 {
        match self {
            Channel::Keys(keys) => last(keys),
            Channel::Curves(curves) => curves.end(),
        }
    }
}

/// One number at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberKey {
    /// Seconds from the start of the clip.
    pub time: f64,
    /// The number there.
    pub value: f64,
    /// The way from this key to the next.
    pub easing: Easing,
}

/// What a clip holds for one number of a face's controls.
#[derive(Clone, Debug, PartialEq)]
pub enum NumberChannel {
    /// Numbers at times.
    Keys(Vec<NumberKey>),
    /// A curve.
    Curve(Vec<FloatKey>),
}

impl NumberChannel {
    /// The number at a time.
    pub fn at(&self, time: f64) -> f64 {
        match self {
            NumberChannel::Keys(keys) => between(keys, time)
                .map_or(0.0, |(a, b, share)| a.value + (b.value - a.value) * share),
            NumberChannel::Curve(keys) => float_at(keys, time).unwrap_or(0.0),
        }
    }

    /// The time of its last key.
    pub fn end(&self) -> f64 {
        match self {
            NumberChannel::Keys(keys) => last(keys),
            NumberChannel::Curve(keys) => last(keys),
        }
    }
}

/// A key whose easing shapes the way to the next.
trait Eased: Timed {
    fn easing(&self) -> Easing;
}

impl Timed for Key {
    fn time(&self) -> f64 {
        self.time
    }
}

impl Eased for Key {
    fn easing(&self) -> Easing {
        self.easing
    }
}

impl Timed for NumberKey {
    fn time(&self) -> f64 {
        self.time
    }
}

impl Eased for NumberKey {
    fn easing(&self) -> Easing {
        self.easing
    }
}

/// The keys a time is between, and how far along the way it is. Before the first key
/// and after the last both are that key. `None` where there are no keys.
fn between<K: Eased>(keys: &[K], time: f64) -> Option<(&K, &K, f64)> {
    let next = keys.partition_point(|key| key.time() <= time);
    let before = next.checked_sub(1).and_then(|index| keys.get(index));
    match (before, keys.get(next)) {
        (Some(a), Some(b)) => {
            let share = (time - a.time()) / (b.time() - a.time());
            Some((a, b, a.easing().apply(share)))
        }
        (Some(key), None) | (None, Some(key)) => Some((key, key, 0.0)),
        (None, None) => None,
    }
}
