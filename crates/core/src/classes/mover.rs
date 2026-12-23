//! What a body mover remembers, shared by the scripts that ask and the simulation that
//! moves: found with [`DataModel::attached`](crate::DataModel::attached).

use std::cell::Cell;

use crate::tree::datamodel::DataModel;
use crate::{InstanceId, Value};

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

/// The property of a `RocketPropulsion` that holds whether it was fired and not aborted
/// since. No script sees it; it crosses to whichever side moves what it drives.
pub const FIRED: &str = "RocketFired";

/// Whether a `RocketPropulsion` was fired and not aborted since.
pub fn is_fired(model: &DataModel, rocket: InstanceId) -> bool {
    model.read(rocket).flag(FIRED, false)
}

/// Fires a `RocketPropulsion`, or aborts it.
pub fn set_fired(model: &mut DataModel, rocket: InstanceId, fired: bool) {
    // Fails only for one already gone, which needs nothing more.
    let _ = model.set_quietly(rocket, FIRED, Value::Bool(fired));
}

/// One mover's state.
#[derive(Debug, Default)]
pub struct Moving {
    /// What it pushed with in the last step.
    pub force: Cell<[f32; 3]>,
}
