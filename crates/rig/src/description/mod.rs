//! What a `HumanoidRigDescription` and its `DigitsRigDescription`s say of a rig: which
//! of its joints is which joint of a person, and how far each is from a T-pose.
//!
//! - [`skeleton`]: the joints a description names, standing in a T-pose.
//! - [`retarget`]: playing an animation made for another rig.
//! - [`fingers`]: curling and pointing the fingers of a hand.

mod fingers;
mod retarget;
mod skeleton;

use placewright_core::{DataModel, InstanceId};

pub use fingers::{finger_control, set_finger_control, set_finger_tip, FINGERS};
pub use retarget::retarget;

/// The class that names the joints of a body.
pub const BODY: &str = "HumanoidRigDescription";

/// The class that names the joints of a hand.
pub const HAND: &str = "DigitsRigDescription";

/// One joint of the standard body.
struct Standard {
    /// What a `HumanoidRigDescription` calls it.
    name: &'static str,
    /// The part an animation names it by.
    moves: &'static str,
    /// The joint it hangs from, by its place in [`STANDARD`].
    parent: Option<usize>,
    /// For a joint an R15 rig has not, the nearest one it has.
    near: Option<usize>,
}

const fn joint(
    name: &'static str,
    moves: &'static str,
    parent: Option<usize>,
    near: Option<usize>,
) -> Standard {
    Standard {
        name,
        moves,
        parent,
        near,
    }
}

/// The 22 joints of the standard body, each after the one it hangs from.
const STANDARD: [Standard; 22] = [
    joint("Root", "LowerTorso", None, None),
    joint("Waist", "UpperTorso", Some(0), None),
    joint("Spine", "Spine", Some(1), Some(1)),
    joint("Chest", "Chest", Some(2), Some(1)),
    joint("Neck", "Head", Some(3), None),
    joint("HeadBase", "HeadBase", Some(4), Some(4)),
    joint("LeftClavicle", "LeftClavicle", Some(3), Some(7)),
    joint("LeftShoulder", "LeftUpperArm", Some(6), None),
    joint("LeftElbow", "LeftLowerArm", Some(7), None),
    joint("LeftWrist", "LeftHand", Some(8), None),
    joint("RightClavicle", "RightClavicle", Some(3), Some(11)),
    joint("RightShoulder", "RightUpperArm", Some(10), None),
    joint("RightElbow", "RightLowerArm", Some(11), None),
    joint("RightWrist", "RightHand", Some(12), None),
    joint("LeftHip", "LeftUpperLeg", Some(0), None),
    joint("LeftKnee", "LeftLowerLeg", Some(14), None),
    joint("LeftAnkle", "LeftFoot", Some(15), None),
    joint("LeftToeBase", "LeftToeBase", Some(16), Some(16)),
    joint("RightHip", "RightUpperLeg", Some(0), None),
    joint("RightKnee", "RightLowerLeg", Some(18), None),
    joint("RightAnkle", "RightFoot", Some(19), None),
    joint("RightToeBase", "RightToeBase", Some(20), Some(20)),
];

/// The names of the joints of the standard body, each after the one it hangs from.
pub fn joint_names() -> impl Iterator<Item = &'static str> {
    STANDARD.iter().map(|joint| joint.name)
}

/// The names of the joints an R15 rig has.
pub fn r15_joint_names() -> impl Iterator<Item = &'static str> {
    let own = STANDARD.iter().filter(|joint| joint.near.is_none());
    own.map(|joint| joint.name)
}

/// The names of the joints an R6 rig has.
pub const R6_JOINT_NAMES: [&str; 6] = [
    "Root",
    "Neck",
    "LeftShoulder",
    "RightShoulder",
    "LeftHip",
    "RightHip",
];

/// The joint a `HumanoidRigDescription` has under a name: the joint's own, or that of
/// the R15 part it moves, in any case.
pub fn joint_named(model: &DataModel, body: InstanceId, name: &str) -> Option<InstanceId> {
    let is = |known: &str| known.eq_ignore_ascii_case(name);
    let mut all = STANDARD.iter();
    let found = all.find(|joint| is(joint.name) || is(joint.moves))?;
    model.read(body).instance(found.name)
}
