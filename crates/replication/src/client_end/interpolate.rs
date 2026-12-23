//! The client's end of another player's character: where to draw its root part, from
//! the movements the server streams.
//!
//! Movements arrive as datagrams, so some are lost, some come twice and some come
//! late. Each carries the server's clock. The client keeps the last second of them
//! and draws the root part [`INTERPOLATION_DELAY`] in the past, by the server's clock,
//! between the two movements either side of that moment; so a lost movement or two
//! costs nothing but a straighter line. When the movements run out the root part goes
//! on at its last velocity for at most [`MOST_EXTRAPOLATION`], then holds; a movement
//! marked at rest is held exactly.

use placewright_core::value::CFrame;

use crate::messages::message::RemoteMovement;

/// How far in the past, by the server's clock, another player's character is drawn,
/// in seconds. **Proposed**: six of the server's turns at 60 a second, so that up to
/// five movements in a row may be lost or late before there is nothing to draw
/// between. Roblox does not publish how far behind it draws other players'
/// characters; the number is our choice.
pub const INTERPOLATION_DELAY: f64 = 0.1;

/// How long, in seconds of the server's clock, movements are kept. **Proposed.**
pub const BUFFER_SECONDS: f64 = 1.0;

/// How long, in seconds, a character goes on at its last velocity once the
/// movements run out before it holds still. **Proposed.**
pub const MOST_EXTRAPOLATION: f64 = 0.1;

/// The time between movements, in seconds, until the movements show a shorter one:
/// one turn of a server at 60 turns a second.
pub const DEFAULT_SPACING: f64 = 1.0 / 60.0;

/// One movement, as kept.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    sequence: u32,
    time: f64,
    cframe: CFrame,
    velocity: [f32; 3],
    rest: bool,
    /// Made here, not told: where a character at rest still was the turn before it
    /// moved again.
    hold: bool,
}

/// The movements of one character the client does not own, and where to draw it.
#[derive(Clone, Debug, Default)]
pub struct Interpolator {
    /// Oldest first, by the server's clock.
    samples: Vec<Sample>,
    /// The server's clock less the client's, as the movement that took least time
    /// to arrive shows it.
    offset: Option<f64>,
    /// The shortest time seen between two movements.
    spacing: Option<f64>,
}

fn finite(movement: &RemoteMovement) -> bool {
    let cframe = &movement.cframe;
    movement.time.is_finite()
        && cframe.position.iter().all(|n| n.is_finite())
        && cframe.rotation.iter().flatten().all(|n| n.is_finite())
        && movement.velocity.iter().all(|n| n.is_finite())
}

impl Interpolator {
    /// An interpolator with no movement yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many movements are kept.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether no movement is kept.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    fn spacing(&self) -> f64 {
        self.spacing.unwrap_or(DEFAULT_SPACING)
    }

    /// Takes a movement that arrived when the client's clock read `arrived`, in
    /// seconds. A repeat changes nothing but may mark the movement at rest; one older
    /// than what is kept is dropped.
    pub fn push(&mut self, movement: &RemoteMovement, arrived: f64) {
        if !finite(movement) || !arrived.is_finite() {
            return;
        }
        let ahead = movement.time - arrived;
        self.offset = Some(self.offset.map_or(ahead, |offset| offset.max(ahead)));

        if let Some(kept) = self
            .samples
            .iter_mut()
            .find(|s| !s.hold && s.sequence == movement.sequence && s.time == movement.time)
        {
            kept.rest |= movement.rest;
            return;
        }
        let newest = self.samples.last().map_or(f64::MIN, |s| s.time);
        if movement.time < newest - BUFFER_SECONDS {
            return;
        }
        let sample = Sample {
            sequence: movement.sequence,
            time: movement.time,
            cframe: movement.cframe,
            velocity: movement.velocity,
            rest: movement.rest,
            hold: false,
        };
        // A movement made here at the same moment gives way to the real one.
        self.samples.retain(|s| !(s.hold && s.time == sample.time));
        let at = self.samples.partition_point(|s| s.time < sample.time);
        if let Some(before) = at.checked_sub(1).map(|i| self.samples[i]) {
            let gap = sample.time - before.time;
            // The time from a stop to the next start is no time between movements.
            if gap > 0.0 && !before.hold && !before.rest {
                self.spacing = Some(self.spacing.map_or(gap, |spacing| spacing.min(gap)));
            }
        }
        self.samples.insert(at, sample);
        // A character at rest was still there the turn before it moved again: it
        // starts from there then, rather than sliding off from where it stopped.
        if let Some(before) = at.checked_sub(1).map(|i| self.samples[i]) {
            let spacing = self.spacing();
            let start = sample.time - spacing;
            if before.rest && start > before.time + spacing / 2.0 {
                let hold = Sample {
                    time: start,
                    rest: false,
                    hold: true,
                    velocity: [0.0; 3],
                    ..before
                };
                self.samples.insert(at, hold);
            }
        }
        let newest = self.samples.last().map_or(sample.time, |s| s.time);
        let keep_from = self
            .samples
            .partition_point(|s| s.time < newest - BUFFER_SECONDS);
        // Two at least, so there is always a pair to draw between.
        let keep_from = keep_from.min(self.samples.len().saturating_sub(2));
        self.samples.drain(..keep_from);
    }

    /// Where to draw the root part when the client's clock reads `now`, and how
    /// fast it moves then: [`INTERPOLATION_DELAY`] in the past by the server's clock.
    /// Nothing before the first movement.
    pub fn at(&self, now: f64) -> Option<(CFrame, [f32; 3])> {
        let offset = self.offset?;
        let first = self.samples.first()?;
        let last = self.samples.last()?;
        let time = now + offset - INTERPOLATION_DELAY;
        if time <= first.time {
            return Some((first.cframe, first.velocity));
        }
        if time >= last.time {
            if last.rest {
                return Some((last.cframe, [0.0; 3]));
            }
            let ahead = (time - last.time).min(MOST_EXTRAPOLATION) as f32;
            let mut cframe = last.cframe;
            for (position, speed) in cframe.position.iter_mut().zip(last.velocity) {
                *position += speed * ahead;
            }
            let velocity = if time - last.time > MOST_EXTRAPOLATION {
                [0.0; 3]
            } else {
                last.velocity
            };
            return Some((cframe, velocity));
        }
        let after = self.samples.partition_point(|s| s.time <= time);
        let (a, b) = (&self.samples[after - 1], &self.samples[after]);
        let alpha = (time - a.time) / (b.time - a.time);
        let cframe = a.cframe.lerp(&b.cframe, alpha);
        let velocity: [f32; 3] = std::array::from_fn(|axis| {
            a.velocity[axis] + (b.velocity[axis] - a.velocity[axis]) * alpha as f32
        });
        Some((cframe, velocity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::wire::NetId;

    fn movement(sequence: u32, time: f64, x: f32, rest: bool) -> RemoteMovement {
        RemoteMovement {
            sequence,
            time,
            root: NetId(1),
            cframe: CFrame::from_position([x, 3.0, 0.0]),
            velocity: if rest { [0.0; 3] } else { [60.0, 0.0, 0.0] },
            rest,
        }
    }

    const STEP: f64 = 1.0 / 60.0;

    #[test]
    fn it_draws_between_the_two_movements_around_the_moment_in_the_past() {
        let mut interpolator = Interpolator::new();
        // The server's clock is 100 seconds ahead of the client's.
        for n in 0..20 {
            let time = 100.0 + f64::from(n) * STEP;
            interpolator.push(&movement(n + 1, time, n as f32, false), time - 100.0);
        }
        let now = 19.0 * STEP;
        let (cframe, _) = interpolator.at(now).unwrap();
        // Six turns behind the newest.
        assert!((cframe.position[0] - 13.0).abs() < 1e-3, "{cframe:?}");
        let (cframe, _) = interpolator.at(now - STEP / 2.0).unwrap();
        assert!((cframe.position[0] - 12.5).abs() < 1e-3, "{cframe:?}");
    }

    #[test]
    fn a_lost_repeated_or_late_movement_changes_nothing_on_a_straight_line() {
        let mut whole = Interpolator::new();
        let mut broken = Interpolator::new();
        let mut late = None;
        for n in 0..30u32 {
            let time = f64::from(n) * STEP;
            let m = movement(n + 1, time, n as f32, false);
            whole.push(&m, time);
            match n % 5 {
                1 => {}
                2 => {
                    broken.push(&m, time);
                    broken.push(&m, time);
                }
                3 => late = Some(m),
                _ => {
                    broken.push(&m, time);
                    if let Some(late) = late.take() {
                        broken.push(&late, time);
                    }
                }
            }
        }
        for frame in 10..30 {
            let now = f64::from(frame) * STEP;
            let (a, _) = whole.at(now).unwrap();
            let (b, _) = broken.at(now).unwrap();
            assert!((a.position[0] - b.position[0]).abs() < 1e-3, "{a:?} {b:?}");
        }
    }

    #[test]
    fn it_goes_on_briefly_then_holds_and_holds_exactly_at_rest() {
        let mut interpolator = Interpolator::new();
        for n in 0..10u32 {
            let time = f64::from(n) * STEP;
            interpolator.push(&movement(n + 1, time, n as f32, false), time);
        }
        let last = 9.0 * STEP;
        // Long after: on at 60 a second for a tenth of a second, then still.
        let (cframe, velocity) = interpolator.at(last + 5.0).unwrap();
        assert!((cframe.position[0] - 15.0).abs() < 1e-3, "{cframe:?}");
        assert_eq!(velocity, [0.0; 3]);
        // The same movement again, at rest: held exactly.
        interpolator.push(&movement(10, last, 9.0, true), last + 0.5);
        let (cframe, _) = interpolator.at(last + 5.0).unwrap();
        assert_eq!(cframe.position[0], 9.0);
    }

    #[test]
    fn a_character_at_rest_starts_from_where_it_stood() {
        let mut interpolator = Interpolator::new();
        interpolator.push(&movement(1, 0.0, 0.0, true), 0.0);
        interpolator.push(&movement(2, STEP, 1.0, false), STEP);
        // It stops there, and the server says so again, reliably; long after, it
        // moves on.
        interpolator.push(&movement(2, STEP, 1.0, true), 0.5);
        interpolator.push(&movement(3, 10.0 + STEP, 2.0, false), 10.0 + STEP);
        let (cframe, _) = interpolator
            .at(10.0 + STEP + INTERPOLATION_DELAY - STEP)
            .unwrap();
        assert_eq!(cframe.position[0], 1.0);
        let (cframe, _) = interpolator.at(10.0 + STEP + INTERPOLATION_DELAY).unwrap();
        assert_eq!(cframe.position[0], 2.0);
    }
}
