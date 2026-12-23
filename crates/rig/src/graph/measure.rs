//! How long each node of a graph takes, and how long it is from its end.

use super::leaf::mode;
use super::play::{heaviest, GraphPlay};
use super::{Node, NodeKind};

/// How long a node takes from its start to its end, or once round, and how much of that
/// is left, in seconds as time passes for the node. One that stands still takes none,
/// and never ends.
#[derive(Clone, Copy, Debug)]
pub(super) struct Measure {
    pub length: f64,
    pub left: f64,
}

impl Measure {
    const ENDLESS: Measure = Measure {
        length: 0.0,
        left: f64::INFINITY,
    };

    /// As it is to one who sees its time pass `speed` times as fast.
    fn at_speed(self, speed: f64) -> Measure {
        if speed == 0.0 {
            return Measure::ENDLESS;
        }
        Measure {
            length: self.length / speed.abs(),
            left: self.left / speed.abs(),
        }
    }
}

impl GraphPlay {
    pub(super) fn measure_all(&mut self) {
        for index in 0..self.states.len() {
            self.measure(index);
        }
    }

    /// How long a node takes, as this step found it.
    pub(super) fn measure(&mut self, index: usize) -> Measure {
        if let Some(measure) = self.measures[index] {
            return measure;
        }
        let graph = self.graph.clone();
        let node = &graph.nodes[index];
        let measure = match node.kind {
            NodeKind::Clip => self.measure_clip(index, node),
            NodeKind::Blend1D | NodeKind::Blend2D => self.measure_blend(node),
            NodeKind::Sequence | NodeKind::RandomSequence => self.measure_turns(index, node),
            NodeKind::Select | NodeKind::PrioritySelect | NodeKind::StateMachine => {
                let at = self.states[index].at.or(node.entry).or(match node.kind {
                    NodeKind::StateMachine => None,
                    _ => Some(0),
                });
                self.measure_input(node, at)
            }
            _ => {
                let main = node.kind.main_pin();
                let at = node
                    .inputs
                    .iter()
                    .position(|input| Some(&*input.pin) == main);
                let measure = self.measure_input(node, at);
                match node.kind {
                    NodeKind::Speed => {
                        measure.at_speed(self.number(&node.properties, "Speed", 1.0))
                    }
                    _ => measure,
                }
            }
        };
        self.measures[index] = Some(measure);
        measure
    }

    fn measure_input(&mut self, node: &Node, at: Option<usize>) -> Measure {
        match at.and_then(|at| node.inputs.get(at)) {
            Some(input) => self.measure(input.node),
            None => Measure::ENDLESS,
        }
    }

    fn measure_clip(&self, index: usize, node: &Node) -> Measure {
        let Some(clip) = self.clips.get(&index) else {
            return Measure::ENDLESS;
        };
        let (_, length) = self.span(node, clip);
        let round = match self.item(&node.properties, "PlayMode") {
            Some(mode::PING_PONG) => 2.0 * length,
            _ => length,
        };
        let measure = Measure {
            length: round,
            left: (round - self.states[index].time).max(0.0),
        };
        measure.at_speed(self.number(&node.properties, "Speed", 1.0))
    }

    /// The length all the inputs of a blend share: the mean of their own, by how much
    /// each counts.
    pub(super) fn mean_length(&mut self, node: &Node, weights: &[(usize, f64)]) -> f64 {
        let (mut sum, mut total) = (0.0, 0.0);
        for (input, weight) in weights.iter().filter(|(_, weight)| *weight > 0.0) {
            let length = self.measure(node.inputs[*input].node).length;
            if length > 0.0 {
                sum += weight * length;
                total += weight;
            }
        }
        if total > 0.0 {
            sum / total
        } else {
            0.0
        }
    }

    fn measure_blend(&mut self, node: &Node) -> Measure {
        let weights = self.weights(node);
        let Some((main, _)) = heaviest(&weights) else {
            return Measure::ENDLESS;
        };
        let own = self.measure(node.inputs[main].node);
        let together = self.mean_length(node, &weights);
        if !self.is_synced(node) || together <= 0.0 || own.length <= 0.0 {
            return own;
        }
        own.at_speed(own.length / together)
    }

    /// For a node that plays its inputs one after another.
    fn measure_turns(&mut self, index: usize, node: &Node) -> Measure {
        let (at, count, over) = {
            let state = &self.states[index];
            (state.at, state.count, state.over)
        };
        let own = self.measure_input(node, at.or(Some(0)));
        let last;
        let length;
        if node.kind == NodeKind::Sequence {
            let mut round = 0.0;
            for input in &node.inputs {
                round += self.measure(input.node).length;
            }
            let rounds = self.rounds(node, "LoopCount");
            length = round * f64::from(rounds.max(1));
            last = at.is_some_and(|at| at + 1 == node.inputs.len())
                && (rounds == 0 || count + 1 >= rounds);
        } else {
            let plays = self.rounds(node, "PlayCount");
            length = own.length * f64::from(plays.max(1));
            last = plays == 0 || count + 1 >= plays;
        }
        let left = match (over, last) {
            (true, _) => 0.0,
            (_, true) => own.left,
            _ => f64::INFINITY,
        };
        Measure { length, left }
    }

    /// How many rounds a node plays, or 0 for no end.
    pub(super) fn rounds(&self, node: &Node, name: &str) -> u32 {
        self.number(&node.properties, name, 0.0).max(0.0) as u32
    }
}
