//! The older names of properties and signals that scripts still use. Each stands for the
//! member that has the newer one.

use crate::{DataModel, InstanceId};

/// The older name, the class that has it, and the newer name.
const NAMES: [(&str, &str, &str); 22] = [
    ("CoordinateFrame", "Camera", "CFrame"),
    ("LimitEnabled", "TorsionSpringConstraint", "LimitsEnabled"),
    ("Pitch", "Sound", "PlaybackSpeed"),
    ("angularvelocity", "BodyAngularVelocity", "AngularVelocity"),
    ("archivable", "Instance", "Archivable"),
    ("brickColor", "BasePart", "BrickColor"),
    ("cframe", "BodyGyro", "CFrame"),
    ("changed", "Instance", "Changed"),
    ("childAdded", "Instance", "ChildAdded"),
    ("className", "Instance", "ClassName"),
    ("focus", "Camera", "Focus"),
    ("force", "BodyMover", "Force"),
    ("formFactor", "FormFactorPart", "FormFactor"),
    ("hit", "Mouse", "Hit"),
    ("keyDown", "Mouse", "KeyDown"),
    ("location", "BodyThrust", "Location"),
    ("maxForce", "BodyMover", "MaxForce"),
    ("maxTorque", "BodyMover", "MaxTorque"),
    ("part1", "JointInstance", "Part1"),
    ("position", "BodyPosition", "Position"),
    ("target", "Mouse", "Target"),
    ("velocity", "BodyVelocity", "Velocity"),
];

/// The newer name of a member of an instance, if `key` is an older one.
pub fn newer_name(model: &DataModel, id: InstanceId, key: &str) -> Option<&'static str> {
    let capital = [NAMES[0].0, NAMES[1].0, NAMES[2].0];
    if !key.starts_with(|first: char| first.is_ascii_lowercase()) && !capital.contains(&key) {
        return None;
    }
    NAMES
        .iter()
        .find(|(older, class, _)| *older == key && model.is_a(id, class) == Ok(true))
        .map(|(_, _, newer)| *newer)
}
