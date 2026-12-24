//! The anchored parts the server moves, and what is joined to them: each word of where
//! one is puts it there at once, but a part that moves turn after turn goes one turn's
//! way in a step.
//!
//! The words come once a turn of the server, which is as often as the client steps, but
//! not evenly: now and then none comes between two steps and then two. Of two, the second
//! waits for the next step, so that the part does not stand still and then jump, nor does
//! who stands on it. A server that was late itself takes two steps in one turn and has one
//! word for both, which is parted into two. Nothing waits while the words come evenly.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};

use placewright_core::value::CFrame;
use placewright_core::{DataModel, Value};
use placewright_replication::{Mirror, NetId};
use placewright_simulation::pace::Pace;

/// The most places that wait: a client that fell further behind leaves out the oldest.
/// **Proposed**: as many turns as [`INTERPOLATION_DELAY`] is.
///
/// [`INTERPOLATION_DELAY`]: placewright_replication::interpolate::INTERPOLATION_DELAY
const MOST_WAITING: usize = 6;

/// How many steps in a row places must have waited for nothing before one is left out,
/// so that a part does not stay behind after one late word. **Proposed.**
const CATCH_UP_AFTER: u32 = 120;

/// The most steps of the server that one word is taken to tell of. A part that a script
/// moves more seldom than that goes in the jumps it was given. **Proposed.**
const MOST_STEPS: u32 = 3;

/// How many steps after its last word a part is forgotten.
const FORGOTTEN_AFTER: u64 = 60;

/// A part's places to come.
struct Line {
    /// The last word, and the server's time of it.
    last: CFrame,
    time: f64,
    /// The step that finds the part at the last place it was given.
    step: u64,
    waiting: VecDeque<CFrame>,
    /// The fewest left waiting in this many steps.
    fewest: usize,
    steps: u32,
}

impl Line {
    /// The line of a part that goes to its first place before the step numbered `step`.
    fn new(last: CFrame, time: f64, step: u64) -> Line {
        Line {
            last,
            time,
            step,
            waiting: VecDeque::new(),
            fewest: usize::MAX,
            steps: 0,
        }
    }

    /// Takes a word that came before the step numbered `step`, of where the part was at
    /// `time` by the server's clock. Returns where the part goes now; the rest waits.
    fn take(&mut self, cframe: CFrame, time: f64, step: u64) -> Option<CFrame> {
        let steps = ((time - self.time) / Pace::step_length()).round();
        let steps = if (2.0..=f64::from(MOST_STEPS)).contains(&steps) {
            steps as u32
        } else {
            1
        };
        let from = std::mem::replace(&mut self.last, cframe);
        self.time = time;
        let mut now = None;
        for at in 1..=steps {
            let place = if at == steps {
                cframe
            } else {
                from.lerp(&cframe, f64::from(at) / f64::from(steps))
            };
            if self.waiting.is_empty() && self.step != step {
                self.step = step;
                now = Some(place);
                continue;
            }
            if self.waiting.len() == MOST_WAITING {
                self.waiting.pop_front();
            }
            self.waiting.push_back(place);
        }
        now
    }

    /// The place that waits for the step numbered `step`, if that has not been given one.
    fn next(&mut self, step: u64) -> Option<CFrame> {
        if self.step == step {
            return None;
        }
        let mut cframe = self.waiting.pop_front()?;
        self.step = step;
        self.fewest = self.fewest.min(self.waiting.len());
        self.steps += 1;
        if self.steps >= CATCH_UP_AFTER {
            if self.fewest > 0 {
                cframe = self.waiting.pop_front().unwrap_or(cframe);
            }
            (self.fewest, self.steps) = (usize::MAX, 0);
        }
        Some(cframe)
    }
}

#[derive(Default)]
pub(crate) struct Turns {
    lines: HashMap<NetId, Line>,
}

impl Turns {
    /// Takes a word that came before the step numbered `step`, of where a part was at
    /// `time` by the server's clock. Returns where the part goes now; the rest waits.
    pub(crate) fn take(
        &mut self,
        part: NetId,
        cframe: CFrame,
        time: f64,
        step: u64,
    ) -> Option<CFrame> {
        match self.lines.entry(part) {
            Entry::Occupied(line) => line.into_mut().take(cframe, time, step),
            Entry::Vacant(none) => {
                none.insert(Line::new(cframe, time, step));
                Some(cframe)
            }
        }
    }

    /// Whether any part has a place waiting for the step numbered `step`.
    pub(crate) fn any_due(&self, step: u64) -> bool {
        let mut lines = self.lines.values();
        lines.any(|line| line.step != step && !line.waiting.is_empty())
    }

    /// Gives each part the place that waits for the step numbered `step`.
    pub(crate) fn advance(&mut self, model: &mut DataModel, mirror: &Mirror, step: u64) {
        self.lines.retain(|name, line| match line.next(step) {
            Some(cframe) => put(model, mirror, *name, cframe),
            None => step.saturating_sub(line.step) < FORGOTTEN_AFTER,
        });
    }

    /// Where the last word that waits puts a part.
    pub(crate) fn last(&self, part: NetId) -> Option<CFrame> {
        self.lines.get(&part)?.waiting.back().copied()
    }

    /// Puts a part where the last word of it says, if that waits, and is done with it.
    pub(crate) fn arrive(&mut self, model: &mut DataModel, mirror: &Mirror, part: NetId) {
        let line = self.lines.remove(&part);
        if let Some(cframe) = line.and_then(|line| line.waiting.back().copied()) {
            put(model, mirror, part, cframe);
        }
    }
}

/// Puts a part somewhere as the server's word does. Returns whether it is still there.
fn put(model: &mut DataModel, mirror: &Mirror, part: NetId, cframe: CFrame) -> bool {
    let part = mirror.instance(part);
    part.is_some_and(|part| {
        let set = model.set_unchecked(part, "CFrame", Value::CFrame(cframe));
        set.is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> CFrame {
        CFrame::from_position([x, 0.0, 0.0])
    }

    /// Where a part is in each step, when so many words of it come before each, every
    /// one of `each` steps of the server.
    fn played_by(each: u32, words: &[usize]) -> Vec<f32> {
        // It was somewhere long before.
        let mut line = Line::new(at(0.0), -10.0, 0);
        let (mut now, mut told) = (0.0, 0.0);
        let steps = words.iter().zip(100..);
        steps
            .map(|(count, step)| {
                now = line.next(step).map_or(now, |at| at.position[0]);
                for _ in 0..*count {
                    told += each as f32;
                    let time = f64::from(told) * Pace::step_length();
                    if let Some(at) = line.take(at(told), time, step) {
                        now = at.position[0];
                    }
                }
                now
            })
            .collect()
    }

    fn played(words: &[usize]) -> Vec<f32> {
        played_by(1, words)
    }

    #[test]
    fn a_word_of_two_steps_is_gone_in_two() {
        let places = played_by(2, &[1, 0, 1, 0, 1, 0]);
        assert_eq!(places, [2.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        // One of many steps is no way that the part went.
        let places = played_by(10, &[1, 0, 1, 0]);
        assert_eq!(places, [10.0, 10.0, 20.0, 20.0]);
    }

    #[test]
    fn a_late_word_costs_one_stop_and_no_jump() {
        assert_eq!(played(&[1, 1, 1]), [1.0, 2.0, 3.0]);
        let uneven = played(&[1, 0, 2, 1, 0, 2, 0, 2, 1]);
        assert_eq!(uneven, [1.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        // It ends where the last word put it.
        assert_eq!(played(&[1, 0, 3, 0, 0]), [1.0, 1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_part_does_not_stay_far_behind() {
        // Twenty at once leave out all but the last six that wait.
        let burst = played(&[1, 20, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(burst[1..], [2.0, 16.0, 17.0, 18.0, 19.0, 20.0, 21.0, 21.0]);
        // Three behind after a stall, it catches up a turn at a time, but for the last:
        // each word comes when the one before it has gone.
        let mut words = vec![1; 600];
        words[5] = 4;
        let places = played(&words);
        let behind = |step: usize| step as f32 + 4.0 - places[step];
        assert_eq!([behind(10), behind(599)], [3.0, 1.0]);
        let steps = places.windows(2).map(|two| two[1] - two[0]);
        assert_eq!(steps.fold(0.0, f32::max), 2.0);
    }
}
