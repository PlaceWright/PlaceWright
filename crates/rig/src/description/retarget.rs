//! Playing an animation made for an R15 rig on a rig of another make.
//!
//! What is carried over is how each limb turns from a T-pose, seen from the root part.
//! With both rigs in a T-pose their limbs point the same ways, so the same turn gives
//! the same look whatever the axes of either rig's joints are.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use super::skeleton::{mapped, rotation, Label};
use super::STANDARD;
use crate::pose::JointPose;

type Pose = BTreeMap<Rc<str>, JointPose>;

/// The joint a pose has under any of the names an animation knows it by.
fn posed(pose: &Pose, label: Label) -> Option<CFrame> {
    let names = label.animated_as();
    let found = names.iter().find_map(|name| pose.get(name.as_str()));
    found.map(JointPose::to_cframe)
}

/// The turn that stands a hanging arm of an R15 rig in a T-pose.
fn raised(label: Option<Label>) -> CFrame {
    let quarters = label.map_or(0.0, Label::raised);
    CFrame::from_axis_angle([0.0, 0.0, 1.0], quarters * FRAC_PI_2)
}

/// Whether a name is that of a part of an R15 rig.
fn of_r15(name: &str) -> bool {
    STANDARD
        .iter()
        .any(|joint| joint.near.is_none() && joint.moves == name)
}

/// A pose made for an R15 rig as the pose of the rig that the descriptions under `rig`
/// describe. It is as it was for a rig with no description, and for one whose
/// joints have the usual names and stand in a T-pose as an R15 rig's do.
///
/// A joint that the pose names by its own name, when that is no R15 part's, was posed
/// for this rig and stays as it is.
pub fn retarget(model: &DataModel, rig: InstanceId, pose: Pose) -> Pose {
    if pose.is_empty() {
        return pose;
    }
    let joints = mapped(model, rig);
    let usual = joints.iter().all(|(label, joint)| {
        let names = label.animated_as();
        joint.adjustment == CFrame::IDENTITY && names.iter().any(|name| **name == *joint.name)
    });
    if usual {
        return pose;
    }
    let own = |name: &Rc<str>, label: Label| {
        let usual = label.animated_as().iter().any(|usual| **usual == **name);
        !usual && !of_r15(name) && pose.contains_key(name)
    };
    let mut out = pose.clone();
    for (label, joint) in &joints {
        if !own(&joint.name, *label) {
            out.remove(&joint.name);
        }
    }
    for (label, joint) in &joints {
        if own(&joint.name, *label) {
            continue;
        }
        let there = posed(&pose, *label);
        // A joint that R15 rigs do not have stands as in the T-pose while the one
        // nearest to it is posed, for that one's turn is from there.
        let near = match label {
            Label::Body(at) => STANDARD[*at].near.map(Label::Body),
            Label::Finger(..) => None,
        };
        if there.is_none() && near.and_then(|near| posed(&pose, near)).is_none() {
            continue;
        }

        // The turns since the last joint that this rig has too.
        let mut turn = CFrame::IDENTITY;
        let mut at = *label;
        let above = loop {
            let own = posed(&pose, at).unwrap_or(CFrame::IDENTITY);
            turn = rotation(&own) * turn;
            match at.parent() {
                Some(parent) if !joints.contains_key(&parent) => at = parent,
                above => break above,
            }
        };
        let turn = raised(above) * turn * raised(Some(*label)).inverse();
        let mut transform = joint.turned(&turn);
        if let Some(there) = there {
            let moved = raised(label.parent()).vector_to_world(there.position);
            let moved = joint.base.vector_to_object(moved);
            for (to, by) in transform.position.iter_mut().zip(moved) {
                *to += by;
            }
        }
        out.insert(joint.name.clone(), JointPose::from_cframe(&transform));
    }
    out
}
