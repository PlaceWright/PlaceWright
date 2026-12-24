//! The nodes of a graph that play a clip.

use std::rc::Rc;

use super::blend::control;
use super::play::{GraphPlay, Stepped, MARKER_BITS};
use super::Node;
use crate::clip::Clip;

/// The most times round a clip whose markers one step reports.
const MOST_ROUNDS: f64 = 64.0;

/// What a clip does at its end: the items of `AnimationNodePlayMode`.
pub(super) mod mode {
    pub const LOOP: u32 = 0;
    pub const PING_PONG: u32 = 1;
    pub const ONCE_AND_RESET: u32 = 3;
}

impl GraphPlay {
    /// Where a clip starts and how long it is, as it is trimmed.
    pub(super) fn span(&self, node: &Node, clip: &Clip) -> (f64, f64) {
        let of = &node.properties;
        let whole = clip.length.max(0.0);
        if !self.flag(of, "Trim", false) {
            return (0.0, whole);
        }
        let start = self.number(of, "TrimStart", 0.0).clamp(0.0, whole);
        let end = self.number(of, "TrimEnd", whole).clamp(0.0, whole);
        (
            start,
            if end > start {
                end - start
            } else {
                whole - start
            },
        )
    }

    pub(super) fn step_clip(&mut self, index: usize, node: &Node, dt: f64) -> Stepped {
        let Some(clip) = self.clips.get(&index).cloned() else {
            return Stepped::default();
        };
        let of = &node.properties;
        let (start, length) = self.span(node, &clip);
        let mode = self.item(of, "PlayMode").unwrap_or(mode::LOOP);
        let rate = self.number(of, "Speed", 1.0) * dt;
        let backwards = self.flag(of, "Reverse", false) != (rate < 0.0);
        let round = match mode {
            mode::PING_PONG => 2.0 * length,
            _ => length,
        };
        let goes_round = matches!(mode, mode::LOOP | mode::PING_PONG);

        let state = &mut self.states[index];
        if state.started && rate != 0.0 && state.backwards != backwards {
            // The other way from the same place.
            let turned = if state.time > length { 3.0 } else { 1.0 };
            state.time = turned * length - state.time;
        }
        if rate != 0.0 || !state.started {
            state.backwards = backwards;
        }
        let backwards = state.backwards;
        let fresh = !state.started;
        let from = state.time;
        let mut to = from + rate.abs();
        let mut done = to >= round && (dt != 0.0 || state.done);
        if !goes_round {
            to = to.min(length);
        }
        state.started |= rate != 0.0;
        state.time = if goes_round && round > 0.0 {
            to % round
        } else {
            to.min(round)
        };
        let time = state.time;
        if rate == 0.0 {
            done &= !goes_round;
        }

        let place = |time: f64| {
            let along = if time > length {
                2.0 * length - time
            } else {
                time
            };
            start + if backwards { length - along } else { along }
        };
        let shown = match mode {
            mode::ONCE_AND_RESET if done => place(0.0),
            _ => place(time),
        };
        let mut events = Vec::new();
        if rate != 0.0 && (to > from || fresh) {
            // Each time in a round at which each marker is reached.
            let mut reached = Vec::new();
            for (number, marker) in clip.markers.iter().enumerate() {
                let at = marker.time - start;
                if at < 0.0 || at > length || number >> MARKER_BITS != 0 {
                    continue;
                }
                let first = if backwards { length - at } else { at };
                let second = (mode == mode::PING_PONG && first > 0.0 && first < length)
                    .then_some(2.0 * length - first);
                for at in std::iter::once(first).chain(second) {
                    let rounds = if goes_round && round > 0.0 {
                        (to - at) / round
                    } else {
                        0.0
                    };
                    let first = (rounds - MOST_ROUNDS).ceil().max(0.0);
                    for more in 0..=MOST_ROUNDS as u32 {
                        let time = at + round * (first + f64::from(more));
                        if time > to || (more > 0 && !goes_round) {
                            break;
                        }
                        if time > from || (fresh && time == from) {
                            reached.push((time, number));
                        }
                        if round <= 0.0 {
                            break;
                        }
                    }
                }
            }
            reached.sort_by(|a, b| a.0.total_cmp(&b.0));
            let numbered = |(_, number)| (1.0, index << MARKER_BITS | number);
            events.extend(reached.into_iter().map(numbered));
        }
        let scale = clip.scale_for(self.hip_height);
        let pose = clip.pose_at(shown).map(|(part, mut pose)| {
            pose.translation = pose.translation.map(|n| n * scale);
            (part.clone(), (1.0, pose))
        });
        let numbers = clip.numbers_at(shown);
        let controls = numbers.map(|(name, number)| control(name, number));
        Stepped {
            pose: Rc::new(pose.chain(controls).collect()),
            events,
            done,
        }
    }
}
