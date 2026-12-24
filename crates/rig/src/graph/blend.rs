//! Poses as the nodes of a graph pass them on, and how two or more become one.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::pose::JointPose;

/// A pose: for each joint, by the part it moves, how much of it there is, 0 to 1, and
/// where it is. What is under a joint that is less than whole shows through. A face's
/// controls are among them, [each as a joint](control).
pub type GraphPose = BTreeMap<Rc<str>, (f64, JointPose)>;

/// What the name of a face's control begins with in a pose, which no part's name does. A
/// control is kept as a joint that moves along X by its number, so that every node
/// blends it as it does a joint.
const CONTROL: char = '\u{1}';

/// A control and its number, as a pose keeps them.
pub(super) fn control(name: &str, number: f64) -> (Rc<str>, (f64, JointPose)) {
    let pose = JointPose {
        translation: [number, 0.0, 0.0],
        ..JointPose::REST
    };
    (format!("{CONTROL}{name}").into(), (1.0, pose))
}

/// The control a pose has under this name, if it is not a joint's.
pub(super) fn control_named(name: &str) -> Option<&str> {
    name.strip_prefix(CONTROL)
}

/// Every joint either pose moves.
fn joints<'a>(a: &'a GraphPose, b: &'a GraphPose) -> impl Iterator<Item = &'a Rc<str>> {
    let second = b.keys().filter(|joint| !a.contains_key(*joint));
    a.keys().chain(second)
}

/// The pose `share` of the way from one pose to another.
pub(super) fn mix(a: &GraphPose, b: &GraphPose, share: f64) -> GraphPose {
    let mix_joint = |joint: &Rc<str>| match (a.get(joint), b.get(joint)) {
        (Some((of_a, from)), Some((of_b, to))) => {
            let whole = of_a * (1.0 - share) + of_b * share;
            let share = if whole > 0.0 {
                of_b * share / whole
            } else {
                share
            };
            (whole, from.lerp(to, share))
        }
        (Some((of_a, pose)), None) => (of_a * (1.0 - share), *pose),
        (None, Some((of_b, pose))) => (of_b * share, *pose),
        (None, None) => (0.0, JointPose::REST),
    };
    joints(a, b)
        .map(|joint| {
            let (whole, pose) = mix_joint(joint);
            (joint.clone(), (whole.clamp(0.0, 1.0), pose))
        })
        .collect()
}

/// The weighted mean of poses whose weights add up to one.
pub(super) fn mean<'a>(poses: impl Iterator<Item = (f64, &'a GraphPose)>) -> GraphPose {
    let (mut out, mut total) = (GraphPose::new(), 0.0);
    for (weight, pose) in poses.filter(|(weight, _)| *weight > 0.0) {
        total += weight;
        out = mix(&out, pose, weight / total);
    }
    out
}

/// One pose laid over another by a weight, joint by joint: a joint the one on top does
/// not move is as the other has it.
pub(super) fn over(base: &GraphPose, top: &GraphPose, weight: f64) -> GraphPose {
    let mut out = base.clone();
    for (joint, (whole, pose)) in top {
        let share = whole * weight;
        if share == 0.0 {
            continue;
        }
        let (under, from) = match base.get(joint) {
            Some((under, from)) => (*under, *from),
            None => (0.0, if share > 1.0 { JointPose::REST } else { *pose }),
        };
        let left = (1.0 - share).max(0.0);
        let sum = share + under * left;
        // Of what is there in the end, how much is the top's.
        let part = if !(0.0..=1.0).contains(&share) {
            share
        } else {
            share / sum
        };
        out.insert(joint.clone(), (sum.clamp(0.0, 1.0), from.lerp(pose, part)));
    }
    out
}

/// A pose with another added to it by a weight.
pub(super) fn add(base: &GraphPose, more: &GraphPose, weight: f64) -> GraphPose {
    let mut out = base.clone();
    for (joint, (whole, pose)) in more {
        let (under, from) = base.get(joint).copied().unwrap_or((0.0, JointPose::REST));
        let step = JointPose::REST.lerp(pose, whole * weight);
        out.insert(joint.clone(), (under.max(*whole), from.then(&step)));
    }
    out
}

/// What must be [added](add) to `weight` of the second pose to give the first.
pub(super) fn subtract(pose: &GraphPose, base: &GraphPose, weight: f64) -> GraphPose {
    joints(pose, base)
        .map(|joint| {
            let (whole, to) = pose.get(joint).copied().unwrap_or((0.0, JointPose::REST));
            let (under, from) = base.get(joint).copied().unwrap_or((0.0, JointPose::REST));
            let from = JointPose::REST.lerp(&from, under * weight);
            (joint.clone(), (whole.max(under), from.step_to(&to)))
        })
        .collect()
}

/// The two inputs nearest to a place on a line and how much each counts. Past the ends
/// the two nearest go on, one of them with less than nothing.
pub(super) fn along(places: &[f64], at: f64) -> Vec<(usize, f64)> {
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by(|a, b| places[*a].total_cmp(&places[*b]));
    // Of inputs at one place the first counts.
    order.dedup_by(|b, a| places[*a] == places[*b]);
    let (first, second) = match order.len() {
        0 => return Vec::new(),
        1 => return vec![(order[0], 1.0)],
        count => {
            let above = order.partition_point(|index| places[*index] <= at);
            let above = above.clamp(1, count - 1);
            (order[above - 1], order[above])
        }
    };
    let share = (at - places[first]) / (places[second] - places[first]);
    vec![(first, 1.0 - share), (second, share)]
}

/// How much more a turn counts than a change of distance, on a plane told by direction
/// and distance.
const TURN_COUNTS: f64 = 2.0;

/// How much each input on a plane counts at a place, by gradient bands: an input counts
/// fully where it is, and less towards every other input until it is nothing there.
/// The weights add up to one. `polar` places are a direction in radians and a distance.
pub(super) fn on_plane(places: &[[f64; 2]], at: [f64; 2], polar: bool) -> Vec<(usize, f64)> {
    let apart = |from: [f64; 2], to: [f64; 2], pair: f64| {
        if !polar {
            return [to[0] - from[0], to[1] - from[1]];
        }
        let distance = if pair > 0.0 {
            (to[1] - from[1]) / pair
        } else {
            0.0
        };
        // A place at no distance has no direction.
        let turn = if from[1] == 0.0 || to[1] == 0.0 {
            0.0
        } else {
            let turn = to[0] - from[0];
            turn.sin().atan2(turn.cos())
        };
        [distance, turn * TURN_COUNTS]
    };
    let mut weights: Vec<(usize, f64)> = Vec::new();
    for (index, place) in places.iter().enumerate() {
        // Of inputs at one place the first counts.
        if places[..index].contains(place) {
            continue;
        }
        let mut weight: f64 = 1.0;
        for other in places.iter().filter(|other| *other != place) {
            let pair = (place[1].abs() + other[1].abs()) / 2.0;
            let (way, here) = (apart(*place, *other, pair), apart(*place, at, pair));
            let length = way[0] * way[0] + way[1] * way[1];
            if length > 0.0 {
                let done = (way[0] * here[0] + way[1] * here[1]) / length;
                weight = weight.min((1.0 - done).clamp(0.0, 1.0));
            }
        }
        if weight > 0.0 {
            weights.push((index, weight));
        }
    }
    let total: f64 = weights.iter().map(|(_, weight)| weight).sum();
    for (_, weight) in &mut weights {
        *weight /= total;
    }
    weights
}
