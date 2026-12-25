//! The older names of properties and signals that scripts still use. Each stands for the
//! member that has the newer one.

use crate::{DataModel, InstanceId};

/// The older name, the class that has it, and the newer name.
const NAMES: [(&str, &str, &str); 32] = [
    ("AssetId", "AudioPlayer", "Asset"),
    ("Color", "Sparkles", "SparkleColor"),
    ("CoordinateFrame", "Camera", "CFrame"),
    ("EmitterSize", "Sound", "RollOffMinDistance"),
    ("LimitEnabled", "TorsionSpringConstraint", "LimitsEnabled"),
    ("MaxDistance", "Sound", "RollOffMaxDistance"),
    ("MinDistance", "Sound", "RollOffMinDistance"),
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
    ("isPlaying", "Sound", "IsPlaying"),
    ("keyDown", "Mouse", "KeyDown"),
    ("location", "BodyThrust", "Location"),
    ("maxForce", "BodyMover", "MaxForce"),
    ("maxTorque", "BodyMover", "MaxTorque"),
    ("part1", "JointInstance", "Part1"),
    ("pause", "Sound", "Pause"),
    ("play", "Sound", "Play"),
    ("position", "BodyPosition", "Position"),
    ("size", "Fire", "Size"),
    ("stop", "Sound", "Stop"),
    ("target", "Mouse", "Target"),
    ("velocity", "BodyVelocity", "Velocity"),
];

/// The newer name of a member of an instance, if `key` is an older one.
pub fn newer_name(model: &DataModel, id: InstanceId, key: &str) -> Option<&'static str> {
    let lower = |name: &str| name.starts_with(|first: char| first.is_ascii_lowercase());
    let mut capital = NAMES
        .iter()
        .map_while(|(older, ..)| (!lower(older)).then_some(*older));
    if !lower(key) && !capital.any(|older| older == key) {
        return None;
    }
    NAMES
        .iter()
        .find(|(older, class, _)| *older == key && model.is_a(id, class) == Ok(true))
        .map(|(_, _, newer)| *newer)
}
