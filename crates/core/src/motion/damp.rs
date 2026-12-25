//! `TweenService:SmoothDamp`: a value drawn to a target as by a critically damped spring,
//! one step at a time. The formula is the one published in "Game Programming Gems 4",
//! which gives the numbers Studio does.

use crate::value::CFrame;

/// A spring that would be there sooner than this is there at once.
const SHORTEST: f64 = 1e-4;

/// How a value is drawn: over about how long, no faster than what, and for how long now.
#[derive(Clone, Copy, Debug)]
pub struct Damping {
    /// About how many seconds the whole way takes.
    pub smooth_time: f64,
    /// The greatest speed. Infinite for no limit.
    pub max_speed: f64,
    /// The seconds this step takes.
    pub dt: f64,
}

/// One step from `current` to `target`: the new value and the new velocity.
pub fn smooth_damp<const N: usize>(
    current: [f32; N],
    target: [f32; N],
    velocity: [f32; N],
    how: Damping,
) -> ([f32; N], [f32; N]) {
    if how.smooth_time < SHORTEST {
        return (target, [0.0; N]);
    }
    let from = current.map(f64::from);
    let change = std::array::from_fn(|i| from[i] - f64::from(target[i]));
    let (step, velocity) = step(change, velocity.map(f64::from), how);
    match step {
        Some(step) => (
            std::array::from_fn(|i| (from[i] + step[i]) as f32),
            velocity.map(|n| n as f32),
        ),
        None => (target, [0.0; N]),
    }
}

/// How far a value goes that is `change` past its target, and its new velocity. None if it
/// would go past the target, where it stops.
fn step<const N: usize>(
    change: [f64; N],
    velocity: [f64; N],
    how: Damping,
) -> (Option<[f64; N]>, [f64; N]) {
    if how.dt <= 0.0 {
        return (Some([0.0; N]), velocity);
    }
    let dot = |a: [f64; N], b: [f64; N]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let rate = 2.0 / how.smooth_time;
    let x = rate * how.dt;
    let decay = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
    let most = how.max_speed.abs() * how.smooth_time;
    let size = dot(change, change).sqrt();
    let share = if size > most { most / size } else { 1.0 };
    let held = change.map(|n| n * share);
    let pull: [f64; N] = std::array::from_fn(|i| (velocity[i] + rate * held[i]) * how.dt);
    let speed = std::array::from_fn(|i| (velocity[i] - rate * pull[i]) * decay);
    let step: [f64; N] = std::array::from_fn(|i| (held[i] + pull[i]) * decay - held[i]);
    let left = std::array::from_fn(|i| change[i] + step[i]);
    let is_past = dot(change, left) < 0.0;
    ((!is_past).then_some(step), speed)
}

/// As [`smooth_damp`], for a position and a rotation. The velocity is a frame too: its
/// position is that of the position, and the first row of its rotation the turn in radians
/// a second about each axis of the world, as Studio keeps them.
pub fn smooth_damp_frame(
    current: &CFrame,
    target: &CFrame,
    velocity: &CFrame,
    how: Damping,
) -> (CFrame, CFrame) {
    if how.smooth_time < SHORTEST {
        let still = CFrame {
            position: [0.0; 3],
            rotation: [[0.0; 3]; 3],
        };
        return (*target, still);
    }
    if how.dt <= 0.0 {
        return (*current, *velocity);
    }
    let turns = |frame: &CFrame| CFrame {
        position: [0.0; 3],
        ..*frame
    };
    let (position, speed) = smooth_damp(current.position, target.position, velocity.position, how);
    // The turn that is left to undo, about each axis of the world.
    let (axis, angle) = turns(current)
        .times(&turns(target).inverse())
        .to_axis_angle();
    let change = axis.map(|n| f64::from(n) * angle);
    let (step, turning) = step(change, velocity.rotation[0].map(f64::from), how);
    let (rotation, turning) = match step {
        Some(step) => {
            let left: [f64; 3] = std::array::from_fn(|i| change[i] + step[i]);
            let angle = left.iter().map(|n| n * n).sum::<f64>().sqrt();
            let turned = if angle > 0.0 {
                CFrame::from_axis_angle(left.map(|n| (n / angle) as f32), angle)
                    .times(&turns(target))
            } else {
                *target
            };
            (turned.rotation, turning.map(|n| n as f32))
        }
        None => (target.rotation, [0.0; 3]),
    };
    let mut velocity = *velocity;
    velocity.position = speed;
    velocity.rotation[0] = turning;
    (CFrame { position, rotation }, velocity)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn how(smooth_time: f64, max_speed: f64, dt: f64) -> Damping {
        Damping {
            smooth_time,
            max_speed,
            dt,
        }
    }

    #[track_caller]
    fn near(found: &[f32], seen: &[f32]) {
        for (a, b) in found.iter().zip(seen) {
            assert!(
                (a - b).abs() < 2e-5 * b.abs().max(1.0),
                "{found:?} {seen:?}"
            );
        }
    }

    // The numbers are what Studio's `SmoothDamp` gave.

    #[test]
    fn a_number_goes_as_in_studio() {
        const FREE: f64 = f64::INFINITY;
        for (from, velocity, how, seen) in [
            (0.0, 0.0, how(1.0, FREE, 0.1), [0.172_634_12, 3.275_788_8]),
            (0.0, 0.0, how(1.0, 2.0, 0.1), [0.034_526_706, 0.655_157_74]),
            (0.0, 3.0, how(1.0, 0.0, 0.1), [0.245_684_16, 1.965_473_3]),
            (0.0, 3.0, how(1.0, -5.0, 0.1), [0.332_001_2, 3.603_367_8]),
            (
                0.0,
                3.0,
                how(0.01, FREE, 0.0001),
                [0.002_194_404_6, 42.090_034],
            ),
            (0.0, 3.0, how(0.00001, FREE, 0.0001), [10.0, 0.0]),
            (0.0, 3.0, how(-1.0, FREE, 0.1), [10.0, 0.0]),
            (0.0, 3.0, how(1.0, FREE, 0.0), [0.0, 3.0]),
            (0.0, 3.0, how(1.0, FREE, -0.1), [0.0, 3.0]),
            (10.0, 3.0, how(1.0, FREE, 0.1), [10.245_685, 1.965_473_3]),
            (9.9, 50.0, how(1.0, FREE, 0.05), [10.0, 0.0]),
            (10.1, -50.0, how(1.0, FREE, 0.05), [10.0, 0.0]),
            (9.0, -50.0, how(1.0, FREE, 0.05), [6.742_184_6, -40.541_706]),
        ] {
            let ([value], [speed]) = smooth_damp([from], [10.0], [velocity], how);
            near(&[value, speed], &seen);
        }
    }

    #[test]
    fn a_vector_is_held_back_and_stopped_as_a_whole() {
        let (at, speed) = smooth_damp([0.0; 2], [3.0, 4.0], [0.0; 2], how(1.0, 1.0, 0.1));
        near(&at, &[0.010_358_036, 0.013_810_694]);
        near(&speed, &[0.196_547_33, 0.262_063_12]);
        let free = how(1.0, f64::INFINITY, 0.05);
        let past = smooth_damp([0.0; 2], [0.1; 2], [50.0, 1.0], free);
        assert_eq!(past, ([0.1; 2], [0.0; 2]));
        let (at, _) = smooth_damp([0.0; 2], [0.1, 5.0], [50.0, 1.0], free);
        near(&at, &[2.262_827_6, 0.068_029_404]);
    }

    #[test]
    fn a_frame_turns_as_in_studio() {
        let frame = |position, r: [f32; 9]| CFrame {
            position,
            rotation: [[r[0], r[1], r[2]], [r[3], r[4], r[5]], [r[6], r[7], r[8]]],
        };
        let from = frame(
            [1.0, 2.0, 3.0],
            [
                0.572_540_7,
                -0.721_491_9,
                -0.389_418_33,
                0.676_805_3,
                0.683_992_74,
                -0.272_192_15,
                0.462_743_76,
                -0.107_719_32,
                0.879_923_17,
            ],
        );
        let to = frame(
            [-4.0, 3.0, 8.0],
            [
                0.444_554_36,
                -0.090_115_63,
                0.891_207_4,
                -0.410_736_47,
                0.863_658_6,
                0.292_214_6,
                -0.796_032_13,
                -0.495_956_63,
                0.346_929_43,
            ],
        );
        let going = frame(
            [1.0, 2.0, 3.0],
            [0.5, 0.25, -0.75, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        );
        for (most, position, turned, speed, turning) in [
            (
                f64::INFINITY,
                [0.759_223_94, 2.195_624, 3.508_901_6],
                [
                    0.672_834_75,
                    -0.680_602,
                    -0.289_955_85,
                    0.646_569_55,
                    0.731_462_9,
                    -0.216_586_89,
                    0.359_501_42,
                    -0.041_749_418,
                    0.932_210_15,
                ],
                [-4.960_318, 1.876_876_8, 6.569_069_4],
                [-0.898_880_36, 1.533_146_1, -1.427_520_4],
            ),
            (
                1.0,
                [1.045_480_5, 2.138_373, 3.222_644_8],
                [
                    0.617_731_93,
                    -0.710_877_2,
                    -0.336_245_36,
                    0.657_720_33,
                    0.701_426_2,
                    -0.274_600_2,
                    0.431_058_35,
                    -0.051_526_092,
                    0.900_851_7,
                ],
                [0.026_737_43, 0.879_465_94, 1.582_014_2],
                [-0.076_050_736, 0.461_498_35, -0.585_312_55],
            ),
        ] {
            let (at, velocity) = smooth_damp_frame(&from, &to, &going, how(0.5, most, 0.1));
            near(&at.position, &position);
            near(at.rotation.as_flattened(), &turned);
            near(&velocity.position, &speed);
            near(&velocity.rotation[0], &turning);
            assert_eq!(velocity.rotation[1..], going.rotation[1..]);
        }
        let (at, still) = smooth_damp_frame(&from, &to, &going, how(0.0, 1.0, 0.1));
        assert_eq!((at, still.rotation), (to, [[0.0; 3]; 3]));
        let same = smooth_damp_frame(&from, &to, &going, how(1.0, 1.0, 0.0));
        assert_eq!(same, (from, going));
    }
}
