//! When a `Humanoid`'s speed is told.

use placewright_core::value::vector::length;

/// The change of speed `Swimming` reports, as a share of the speed last told, and the
/// speed under which it tells zero, in studs per second.
pub(super) const SWIM_SPEED_STEP: f32 = 0.05;
pub(super) const SWIM_STILL_SPEED: f32 = 0.5;

/// A change of speed `Running` reports, in studs per second.
pub(super) const SPEED_STEP: f32 = 0.1;

/// A speed that counts as standing still, in studs per second.
pub(super) const STILL_SPEED: f32 = 0.01;

/// The speed `Running` is due to tell, if it is due: on entering `Running`, and
/// while in it whenever the speed over the ground differs from the one last told by
/// more than a tenth of a stud a second, or stops being zero, or becomes zero.
pub(crate) fn running_due(velocity: [f32; 3], told: f32, entered: bool) -> Option<f32> {
    let measured = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
    speed_due(measured, told, entered)
}

/// The speed `Swimming` is due to tell, if it is due: on entering `Swimming`, and while
/// in it whenever the speed in every direction differs from the one last told by more
/// than a twentieth of it, or stops being zero, or becomes zero. Under half a stud a
/// second counts as zero.
pub(crate) fn swimming_due(velocity: [f32; 3], told: f32, entered: bool) -> Option<f32> {
    let measured = length(velocity);
    let now = if measured < SWIM_STILL_SPEED {
        0.0
    } else {
        measured
    };
    let stopped = (now == 0.0) != (told == 0.0);
    (entered || stopped || (now - told).abs() > told * SWIM_SPEED_STEP).then_some(now)
}

/// The speed `Climbing` is due to tell, if it is due: how fast it goes up, below zero on
/// the way down, on entering `Climbing` and as `Running` tells its own.
pub(crate) fn climbing_due(velocity: [f32; 3], told: f32, entered: bool) -> Option<f32> {
    let now = if velocity[1].abs() < STILL_SPEED {
        0.0
    } else {
        velocity[1]
    };
    let stopped = (now == 0.0) != (told == 0.0);
    (entered || stopped || (now - told).abs() > SPEED_STEP).then_some(now)
}

fn speed_due(measured: f32, told: f32, entered: bool) -> Option<f32> {
    let now = if measured < STILL_SPEED {
        0.0
    } else {
        measured
    };
    let stopped = (now == 0.0) != (told == 0.0);
    (entered || stopped || (now - told).abs() > SPEED_STEP).then_some(now)
}
