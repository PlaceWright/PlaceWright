//! What a character climbs: a truss, or a ladder of parts, found by rays one over
//! another. A `Humanoid` and a `ControllerPartSensor` find them alike.

/// The space between two rungs of a ladder of parts, in studs: less is a wall, more is
/// a window.
pub const RUNG_GAP: [f32; 2] = [0.25, 2.5];

/// How far a rung may stand ahead of another, in studs. Steps stand further.
const RUNG_DEPTH: f32 = 0.5;

/// How far apart the rays that look for rungs are, in studs.
const RAY_STEP: f32 = 0.25;

/// What a ray met.
#[derive(Clone, Copy, Debug)]
pub struct Rung<T> {
    /// How far ahead it is.
    pub distance: f32,
    /// Whether it is climbed by itself, as a truss is.
    pub alone: bool,
    /// What the caller knows it by.
    pub what: T,
}

/// Looks for something to climb between two heights, from the lowest up. `ray` says what
/// is ahead at a height.
pub fn climbable<T: Copy>(
    [low, high]: [f32; 2],
    ray: impl Fn(f32) -> Option<Rung<T>>,
) -> Option<Rung<T>> {
    let mut last: Option<(f32, f32)> = None;
    let mut ladder: Option<Rung<T>> = None;
    let mut height = low + RAY_STEP / 2.0;
    while height < high {
        if let Some(found) = ray(height) {
            if found.alone {
                return Some(found);
            }
            if let Some((under, distance)) = last {
                let gap = height - under - RAY_STEP;
                let rung = (distance - found.distance).abs() <= RUNG_DEPTH;
                if rung && ladder.is_none() && (RUNG_GAP[0]..=RUNG_GAP[1]).contains(&gap) {
                    ladder = Some(found);
                }
            }
            last = Some((height, found.distance));
        }
        height += RAY_STEP;
    }
    ladder
}
