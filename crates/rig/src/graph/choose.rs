//! The nodes that play one input at a time: which it is, and the blend to the next.

use std::rc::Rc;

use super::blend::mix;
use super::play::{scaled, Fade, From, GraphPlay, Stepped};
use super::{Node, NodeKind, Properties};

/// The items of `AnimationNodeWaitFor` and `AnimationNodeInterruptible` that wait for a
/// condition of the graph's own.
const WAIT_TRIGGER: u32 = 1;
const INTERRUPT_FINISHED: u32 = 1;
const INTERRUPT_TRIGGER: u32 = 2;
/// The item of `AnimationNodeTransitionWhen` for a blend that ends as its source does.
const BEFORE: u32 = 1;

impl GraphPlay {
    /// Settles which input a node plays in this step.
    pub(super) fn choose(&mut self, index: usize, node: &Node) {
        if node.inputs.is_empty() {
            return;
        }
        match node.kind {
            NodeKind::Select => {
                let name = self.text(&node.properties, "Selection");
                let named = |name: Rc<str>| node.inputs.iter().position(|i| *i.pin == *name);
                if let Some(to) = name.and_then(named) {
                    self.go_to(index, node, to);
                }
            }
            NodeKind::PrioritySelect => self.choose_first(index, node),
            NodeKind::Sequence => self.choose_next(index, node),
            NodeKind::RandomSequence => self.choose_random(index, node),
            NodeKind::StateMachine => self.choose_state(index, node),
            _ => {}
        }
    }

    /// Goes to an input, if it is not the one that plays, by its own blend.
    fn go_to(&mut self, index: usize, node: &Node, to: usize) {
        if self.states[index].at != Some(to) {
            let fade = self.fade_of(node, &node.inputs[to].properties);
            self.change(index, node, to, fade);
        }
    }

    /// An input's own blend, where it has one, or its node's.
    fn fade_of(&self, node: &Node, input: &Properties) -> Fade {
        let own = "TransitionOverrideDuration";
        let default = "DefaultTransitionDuration";
        let curve = "TransitionOverrideCurve";
        let all = &node.properties;
        let mut fade = self.fade(all, default, "DefaultTransitionCurve");
        if self.value(input, own).is_some() {
            fade.seconds = self.fade(input, own, curve).seconds;
        }
        if self.value(input, curve).is_some() {
            fade.smooth = self.fade(input, own, curve).smooth;
        }
        fade
    }

    /// Starts an input and blends to it from the one there was.
    fn change(&mut self, index: usize, node: &Node, to: usize, fade: Fade) {
        let state = &self.states[index];
        let from = state.at.filter(|_| fade.seconds > 0.0).map(|old| {
            let same = node.inputs[old].node == node.inputs[to].node;
            if same || state.from.is_some() {
                From::Pose(state.pose.clone())
            } else {
                From::Input(old)
            }
        });
        self.reset(node.inputs[to].node);
        let state = &mut self.states[index];
        state.at = Some(to);
        state.from = from;
        state.elapsed = 0.0;
        state.fade = fade;
    }

    /// Moves on the input that plays, and the one it comes from.
    pub(super) fn step_chosen(&mut self, index: usize, node: &Node, dt: f64) -> Stepped {
        let Some(at) = self.states[index].at else {
            return Stepped::default();
        };
        let mut out = self.step(node.inputs[at].node, dt);
        if matches!(node.kind, NodeKind::Sequence | NodeKind::RandomSequence) {
            out.done = self.states[index].over || std::mem::take(&mut self.states[index].done);
        }
        let from = match &self.states[index].from {
            None => return out,
            Some(From::Input(old)) => {
                let old = node.inputs[*old].node;
                self.step(old, dt).pose
            }
            Some(From::Pose(pose)) => pose.clone(),
        };
        let state = &mut self.states[index];
        state.elapsed += dt.abs();
        let share = state.fade.share(state.elapsed);
        if share >= 1.0 && state.elapsed >= state.fade.seconds {
            state.from = None;
            return out;
        }
        Stepped {
            pose: Rc::new(mix(&from, &out.pose, share)),
            events: scaled(out.events, share),
            done: out.done,
        }
    }

    /// Whether an input has come to its end, or is one blend short of it.
    fn has_ended(&mut self, node: &Node, at: usize, before: Option<Fade>) -> bool {
        let input = node.inputs[at].node;
        self.states[input].done
            || before.is_some_and(|fade| self.measure(input).left <= fade.seconds)
    }

    /// The item an input overrides its node's with.
    fn setting(&self, node: &Node, at: usize, own: &str, default: &str) -> u32 {
        let own = self.item(&node.inputs[at].properties, own);
        own.or_else(|| self.item(&node.properties, default))
            .unwrap_or(0)
    }

    fn choose_first(&mut self, index: usize, node: &Node) {
        let mut inputs = node.inputs.iter();
        let first = inputs.position(|input| self.flag(&input.properties, "Trigger", false));
        let Some(to) = first else {
            return;
        };
        if let Some(at) = self.states[index].at.filter(|at| to < *at) {
            let (own, default) = ("TransitionOverrideInterruptible", "DefaultInterruptible");
            let of = &node.inputs[at].properties;
            let may = match self.setting(node, at, own, default) {
                INTERRUPT_FINISHED => self.has_ended(node, at, None),
                INTERRUPT_TRIGGER => self.flag(of, "InterruptibleTrigger", false),
                _ => true,
            };
            if !may {
                return;
            }
        }
        self.go_to(index, node, to);
    }

    /// For a node that waits for its input to end: the blend that starts before that, if
    /// it is to.
    fn early(&self, node: &Node, at: usize) -> Option<Fade> {
        let when = self.setting(node, at, "TransitionOverrideWhen", "DefaultTransitionWhen");
        (when == BEFORE).then(|| self.fade_of(node, &node.inputs[at].properties))
    }

    fn choose_next(&mut self, index: usize, node: &Node) {
        let Some(at) = self.states[index].at else {
            return self.go_to(index, node, 0);
        };
        self.states[index].done = false;
        if self.states[index].over {
            return;
        }
        let rounds = self.rounds(node, "LoopCount");
        let ends = at + 1 == node.inputs.len();
        let last = ends && rounds > 0 && self.states[index].count + 1 >= rounds;
        let mut early = self.early(node, at).filter(|_| !last);
        let wait = self.setting(node, at, "TransitionOverrideWaitFor", "DefaultWaitFor");
        let goes = if wait == WAIT_TRIGGER {
            early = None;
            self.flag(&node.inputs[at].properties, "WaitForTrigger", false)
        } else {
            self.has_ended(node, at, early)
        };
        if !goes {
            return;
        }
        if ends {
            self.states[index].count += 1;
        }
        if last {
            self.states[index].over = true;
            return;
        }
        let to = (at + 1) % node.inputs.len();
        let fade = early.unwrap_or_else(|| self.fade_of(node, &node.inputs[to].properties));
        self.change(index, node, to, fade);
        self.states[index].done = ends && rounds == 0;
    }

    fn choose_random(&mut self, index: usize, node: &Node) {
        let plays = self.rounds(node, "PlayCount");
        let Some(at) = self.states[index].at else {
            let to = self.pick(index, node);
            return self.go_to(index, node, to);
        };
        self.states[index].done = false;
        if self.states[index].over {
            return;
        }
        let last = plays > 0 && self.states[index].count + 1 >= plays;
        let early = self.early(node, at).filter(|_| !last);
        if !self.has_ended(node, at, early) {
            return;
        }
        self.states[index].count = self.states[index].count.saturating_add(1);
        if last {
            self.states[index].over = true;
            return;
        }
        let to = self.pick(index, node);
        let fade = early.unwrap_or_else(|| self.fade_of(node, &node.inputs[to].properties));
        self.change(index, node, to, fade);
        self.states[index].done = plays == 0;
    }

    /// An input at random, by the weight of each.
    fn pick(&mut self, index: usize, node: &Node) -> usize {
        let seed = self.number(&node.properties, "Seed", -1.0);
        let inputs = node.inputs.iter();
        let weights = inputs.map(|input| self.number(&input.properties, "Weight", 1.0).max(0.0));
        let weights: Vec<f64> = weights.collect();
        let mut state = match self.states[index].random {
            Some(state) => state,
            None if seed >= 0.0 => seed as u64,
            None => next(&mut self.random),
        };
        let mut left = part(&mut state) * weights.iter().sum::<f64>();
        self.states[index].random = Some(state);
        let picked = weights.iter().position(|weight| {
            left -= weight;
            left < 0.0
        });
        picked.unwrap_or(0)
    }

    fn choose_state(&mut self, index: usize, node: &Node) {
        let Some(at) = self.states[index].at else {
            if let Some(entry) = node.entry {
                self.change(index, node, entry, Fade::default());
            }
            return;
        };
        let mut open: Vec<(f64, usize, Fade)> = Vec::new();
        for way in &node.ways {
            if way.from.map_or(way.to == at, |from| from != at) {
                continue;
            }
            let of = &way.properties;
            let fade = self.fade(of, "Duration", "Curve");
            let told = of.contains_key("Expression");
            let wait = self.item(of, "WaitFor").unwrap_or(u32::from(told));
            let holds = if wait == WAIT_TRIGGER {
                self.flag(of, "Expression", false)
            } else {
                let early = (self.item(of, "When") == Some(BEFORE)).then_some(fade);
                self.has_ended(node, at, early)
            };
            if holds {
                open.push((self.number(of, "Priority", 0.0), way.to, fade));
            }
        }
        let highest = open.iter().map(|way| way.0).fold(f64::MIN, f64::max);
        open.retain(|way| way.0 == highest);
        let chosen = match open.len() {
            0 => return,
            1 => 0,
            count => (part(&mut self.random) * count as f64) as usize % count,
        };
        let (_, to, fade) = open[chosen];
        self.change(index, node, to, fade);
    }
}

/// The next of a run of numbers that look random, by the public SplitMix64 method.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The next of them as a number from 0 up to 1.
fn part(state: &mut u64) -> f64 {
    (next(state) >> 11) as f64 / (1u64 << 53) as f64
}
