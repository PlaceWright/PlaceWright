//! What the physics tests share.

use placewright_core::DataModel;
use placewright_physics::Physics;

/// One scheduler step.
pub const DT: f64 = placewright_testkit::STEP;

/// Steps the physics of a tree so many times.
pub fn steps(physics: &mut Physics, model: &mut DataModel, count: usize) {
    for _ in 0..count {
        physics.step(model, DT);
    }
}
