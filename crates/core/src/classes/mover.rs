//! What a body mover remembers, shared by the scripts that ask and the simulation that
//! moves: found with [`DataModel::attached`](crate::DataModel::attached).

use std::cell::Cell;

/// The older classes that push the assembly of the part they are in.
pub const CLASSES: [&str; 7] = [
    "BodyVelocity",
    "BodyPosition",
    "BodyGyro",
    "BodyForce",
    "BodyThrust",
    "BodyAngularVelocity",
    "RocketPropulsion",
];

/// One mover's state.
#[derive(Debug, Default)]
pub struct Moving {
    /// Whether a `RocketPropulsion` was fired and not aborted since.
    pub fired: Cell<bool>,
    /// What it pushed with in the last step.
    pub force: Cell<[f32; 3]>,
}
