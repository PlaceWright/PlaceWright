//! The gestures fingers make on the screen: taps, long presses, pans, pinches, turns and
//! swipes. What is under them is not its business.

use placewright_core::value::vector::{length, sub};

use crate::InputPhase;

/// How far a finger may wander and still be holding still, in pixels.
pub const SLACK: f32 = 10.0;
/// How long a tap may take, and how long a finger is held for a long press, in seconds.
pub(crate) const HOLD: f32 = 0.5;
/// How fast fingers must leave the screen for a swipe, in pixels a second, and how far
/// they must have come.
const SWIPE_SPEED: f32 = 600.0;
const SWIPE_WAY: f32 = 40.0;
/// How much two fingers must spread or close, as a share, and turn, in degrees, before it
/// is a gesture.
const PINCH: f32 = 0.04;
const TURN: f32 = 5.0;
/// How long a speed is remembered, in seconds.
const MEMORY: f32 = 0.1;

/// Which way fingers went, numbered as the `SwipeDirection` items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swipe {
    Right,
    Left,
    Up,
    Down,
}

impl Swipe {
    fn of(way: [f32; 2]) -> Swipe {
        if way[0].abs() >= way[1].abs() {
            if way[0] >= 0.0 {
                Swipe::Right
            } else {
                Swipe::Left
            }
        } else if way[1] < 0.0 {
            Swipe::Up
        } else {
            Swipe::Down
        }
    }

    /// The name of the item.
    pub fn name(self) -> &'static str {
        match self {
            Swipe::Right => "Right",
            Swipe::Left => "Left",
            Swipe::Up => "Up",
            Swipe::Down => "Down",
        }
    }
}

/// What the fingers did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Tap,
    LongPress,
    /// How far in all, and how fast, in pixels.
    Pan {
        total: [f32; 2],
        velocity: [f32; 2],
    },
    /// How many times as far apart as at the start, and how fast that grows.
    Pinch {
        scale: f32,
        velocity: f32,
    },
    /// Degrees clockwise since the start, and a second.
    Rotate {
        rotation: f32,
        velocity: f32,
    },
    Swipe(Swipe),
    /// One finger set off.
    Drag(Swipe),
}

/// A gesture, or the next moment of one.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    pub motion: Motion,
    pub phase: InputPhase,
    /// Where each finger is, in the window's pixels.
    pub fingers: Vec<[f32; 2]>,
    /// Where the first of them came down.
    pub start: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u64,
    now: [f32; 2],
}

/// A gesture that lasts: whether it goes on, and what was last told of it.
#[derive(Clone, Copy, Debug, Default)]
struct Lasting {
    on: bool,
    total: [f32; 2],
    velocity: [f32; 2],
}

/// Watches the fingers.
#[derive(Debug, Default)]
pub struct Gestures {
    fingers: Vec<Finger>,
    /// The fingers of the tap this may still be, by where they are.
    tap: Vec<[f32; 2]>,
    start: [f32; 2],
    /// The time since the first finger came down, and since the last move.
    held: f32,
    since: f32,
    /// The time, for speeds.
    clock: f32,
    still: bool,
    pressing: bool,
    /// Where the fingers' middle was when the last of them came or went.
    from: [f32; 2],
    apart: f32,
    angle: f32,
    turned: f32,
    pan: Lasting,
    pinch: Lasting,
    turn: Lasting,
    /// Where the middle was lately, for the speed at the end.
    trail: Vec<(f32, [f32; 2])>,
}

impl Gestures {
    fn middle(&self) -> [f32; 2] {
        let count = self.fingers.len().max(1) as f32;
        let sum = |axis: usize| self.fingers.iter().map(|f| f.now[axis]).sum::<f32>() / count;
        [sum(0), sum(1)]
    }

    /// How far apart the first two are, and the angle of the line between them.
    fn spread(&self) -> Option<(f32, f32)> {
        let [a, b, ..] = self.fingers[..] else {
            return None;
        };
        let [x, y] = sub(b.now, a.now);
        Some((length([x, y]).max(1.0), y.atan2(x).to_degrees()))
    }

    fn told(&self, motion: Motion, phase: InputPhase) -> Gesture {
        Gesture {
            motion,
            phase,
            fingers: self.fingers.iter().map(|finger| finger.now).collect(),
            start: self.start,
        }
    }

    /// Measures from here: a finger came or went.
    fn measure(&mut self) {
        self.from = self.middle();
        self.trail = vec![(self.clock, self.from)];
        if let Some((apart, angle)) = self.spread() {
            self.apart = apart;
            self.angle = angle;
            self.turned = 0.0;
        }
    }

    /// Ends what lasts, before the fingers of it change.
    fn end(&mut self, found: &mut Vec<Gesture>) {
        let pan = std::mem::take(&mut self.pan);
        if pan.on {
            let motion = Motion::Pan {
                total: pan.total,
                velocity: self.speed(),
            };
            found.push(self.told(motion, InputPhase::End));
        }
        let pinch = std::mem::take(&mut self.pinch);
        if pinch.on {
            let motion = Motion::Pinch {
                scale: pinch.total[0],
                velocity: pinch.velocity[0],
            };
            found.push(self.told(motion, InputPhase::End));
        }
        let turn = std::mem::take(&mut self.turn);
        if turn.on {
            let motion = Motion::Rotate {
                rotation: turn.total[0],
                velocity: turn.velocity[0],
            };
            found.push(self.told(motion, InputPhase::End));
        }
        if std::mem::take(&mut self.pressing) {
            found.push(self.told(Motion::LongPress, InputPhase::End));
        }
    }

    /// How fast the fingers' middle moved lately.
    fn speed(&self) -> [f32; 2] {
        let since = self.clock - MEMORY;
        let lately = self.trail.iter().find(|(at, _)| *at >= since);
        match (lately, self.trail.last()) {
            (Some((from, a)), Some((to, b))) => {
                // Moves of one frame were made in the time of a frame.
                let seconds = (to - from).max(1.0 / 60.0);
                sub(*b, *a).map(|way| way / seconds)
            }
            _ => [0.0; 2],
        }
    }

    /// A finger came down.
    pub fn began(&mut self, id: u64, at: [f32; 2]) -> Vec<Gesture> {
        let mut found = Vec::new();
        self.fingers.retain(|finger| finger.id != id);
        if self.fingers.is_empty() {
            self.start = at;
            self.held = 0.0;
            self.still = true;
            self.tap.clear();
        }
        self.end(&mut found);
        self.fingers.push(Finger { id, now: at });
        self.tap.push(at);
        self.measure();
        found
    }

    /// A finger moved.
    pub fn moved(&mut self, id: u64, to: [f32; 2]) -> Vec<Gesture> {
        let mut found = Vec::new();
        let Some(finger) = self.fingers.iter_mut().find(|finger| finger.id == id) else {
            return found;
        };
        finger.now = to;
        let middle = self.middle();
        let total = sub(middle, self.from);
        self.trail.push((self.clock, middle));
        let keep = self.clock - MEMORY;
        self.trail.retain(|(at, _)| *at >= keep);
        if self.pressing {
            found.push(self.told(Motion::LongPress, InputPhase::Change));
        }
        let far = length(total) > SLACK;
        if far && self.still {
            self.still = false;
            if self.fingers.len() == 1 && !self.pressing {
                found.push(self.told(Motion::Drag(Swipe::of(total)), InputPhase::Begin));
            }
        }
        if (far || self.pan.on) && !self.pressing {
            let phase = if self.pan.on {
                InputPhase::Change
            } else {
                InputPhase::Begin
            };
            self.pan = Lasting {
                on: true,
                total,
                velocity: self.speed(),
            };
            let motion = Motion::Pan {
                total,
                velocity: self.pan.velocity,
            };
            found.push(self.told(motion, phase));
        }
        if let Some((apart, angle)) = self.spread() {
            self.two(apart / self.apart, angle, &mut found);
        }
        self.since = 0.0;
        found
    }

    /// Two fingers are now this much further apart, on a line at this angle.
    fn two(&mut self, scale: f32, angle: f32, found: &mut Vec<Gesture>) {
        let seconds = self.since.max(1.0 / 60.0);
        let next = |was: &Lasting, value: f32| Lasting {
            on: true,
            total: [value, 0.0],
            velocity: [
                if was.on {
                    (value - was.total[0]) / seconds
                } else {
                    0.0
                },
                0.0,
            ],
        };
        let phase = |was: &Lasting| match was.on {
            true => InputPhase::Change,
            false => InputPhase::Begin,
        };
        if self.pinch.on || (scale - 1.0).abs() > PINCH {
            self.still = false;
            let phase = phase(&self.pinch);
            self.pinch = next(&self.pinch, scale);
            let motion = Motion::Pinch {
                scale,
                velocity: self.pinch.velocity[0],
            };
            found.push(self.told(motion, phase));
        }
        // The angle jumps at half a turn; what was turned does not.
        let step = (angle - self.angle + 540.0).rem_euclid(360.0) - 180.0;
        self.angle = angle;
        self.turned += step;
        if self.turn.on || self.turned.abs() > TURN {
            self.still = false;
            let phase = phase(&self.turn);
            self.turn = next(&self.turn, self.turned);
            let motion = Motion::Rotate {
                rotation: self.turned,
                velocity: self.turn.velocity[0],
            };
            found.push(self.told(motion, phase));
        }
    }

    /// A finger left the screen, or with `lost` was taken from it.
    pub fn ended(&mut self, id: u64, lost: bool) -> Vec<Gesture> {
        let mut found = Vec::new();
        if !self.fingers.iter().any(|finger| finger.id == id) {
            return found;
        }
        let pan = self.pan;
        let was_pressing = self.pressing;
        let speed = self.speed();
        let apart = self.pinch.on || self.turn.on;
        if !lost && !apart && pan.on && length(speed) > SWIPE_SPEED && length(pan.total) > SWIPE_WAY
        {
            let motion = Motion::Swipe(Swipe::of(speed));
            found.push(self.told(motion, InputPhase::End));
        }
        self.end(&mut found);
        self.fingers.retain(|finger| finger.id != id);
        self.measure();
        if lost || was_pressing {
            self.still = false;
        }
        if self.fingers.is_empty() && self.still && self.held <= HOLD {
            found.push(Gesture {
                motion: Motion::Tap,
                phase: InputPhase::End,
                fingers: std::mem::take(&mut self.tap),
                start: self.start,
            });
        }
        found
    }

    /// Time went by.
    pub fn advance(&mut self, seconds: f32) -> Vec<Gesture> {
        self.clock += seconds;
        self.since += seconds;
        if self.fingers.is_empty() {
            // Nothing needs the time from before.
            self.clock = 0.0;
            return Vec::new();
        }
        self.held += seconds;
        if self.held > HOLD && self.still && !self.pressing {
            self.pressing = true;
            return vec![self.told(Motion::LongPress, InputPhase::Begin)];
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    fn names(found: &[Gesture]) -> Vec<String> {
        let name = |gesture: &Gesture| {
            let motion = format!("{:?}", gesture.motion);
            let end = motion.find([' ', '(']).unwrap_or(motion.len());
            format!("{} {:?}", &motion[..end], gesture.phase)
        };
        found.iter().map(name).collect()
    }

    #[test]
    fn a_short_touch_is_a_tap_and_a_long_one_a_long_press() {
        let mut hand = Gestures::default();
        hand.began(1, [10.0, 10.0]);
        hand.advance(0.1);
        assert_eq!(names(&hand.ended(1, false)), ["Tap End"]);
        hand.began(2, [10.0, 10.0]);
        assert_eq!(names(&hand.advance(0.6)), ["LongPress Begin"]);
        assert_eq!(names(&hand.moved(2, [90.0, 10.0])), ["LongPress Change"]);
        assert_eq!(names(&hand.ended(2, false)), ["LongPress End"]);
    }

    #[test]
    fn two_fingers_tap_as_one() {
        let mut hand = Gestures::default();
        hand.began(1, [10.0, 10.0]);
        hand.began(2, [60.0, 10.0]);
        assert!(hand.ended(1, false).is_empty());
        let found = hand.ended(2, false);
        assert_eq!(found[0].fingers, [[10.0, 10.0], [60.0, 10.0]]);
    }

    #[test]
    fn a_finger_that_moves_pans_and_a_fast_one_swipes() {
        let mut hand = Gestures::default();
        hand.began(1, [0.0, 0.0]);
        assert!(hand.moved(1, [5.0, 0.0]).is_empty());
        let mut told = Vec::new();
        for step in 1..=6 {
            hand.advance(FRAME);
            told.extend(hand.moved(1, [step as f32 * 20.0, 0.0]));
        }
        assert_eq!(names(&told)[..3], ["Drag Begin", "Pan Begin", "Pan Change"]);
        let Motion::Pan { total, velocity } = told.last().unwrap().motion else {
            panic!("{told:?}");
        };
        assert_eq!(total, [120.0, 0.0]);
        assert!((velocity[0] - 1200.0).abs() < 1.0, "{velocity:?}");
        let end = hand.ended(1, false);
        assert_eq!(names(&end), ["Swipe End", "Pan End"]);
        assert_eq!(end[0].motion, Motion::Swipe(Swipe::Right));
        // One that came to rest before it left does not swipe.
        hand.began(1, [0.0, 0.0]);
        hand.moved(1, [80.0, 0.0]);
        hand.advance(0.3);
        hand.moved(1, [80.0, 0.0]);
        assert_eq!(names(&hand.ended(1, false)), ["Pan End"]);
    }

    #[test]
    fn two_fingers_pinch_and_turn() {
        let mut hand = Gestures::default();
        hand.began(1, [100.0, 100.0]);
        hand.began(2, [200.0, 100.0]);
        hand.advance(FRAME);
        let found = hand.moved(2, [300.0, 100.0]);
        assert_eq!(names(&found), ["Pan Begin", "Pinch Begin"]);
        assert!(matches!(found[1].motion, Motion::Pinch { scale, .. } if scale == 2.0));
        hand.advance(FRAME);
        let found = hand.moved(2, [100.0, 300.0]);
        let turned = found.last().unwrap();
        assert!(
            matches!(turned.motion, Motion::Rotate { rotation, .. } if (rotation - 90.0).abs() < 0.01)
        );
        assert_eq!(
            names(&hand.ended(1, false)),
            ["Pan End", "Pinch End", "Rotate End"]
        );
    }
}
