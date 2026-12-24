//! One track's playing of a graph: what each node is doing, moved on step by step.
//!
//! A step goes through the graph from its output down, once for each node however many
//! others take their pose from it. What a node chooses it chooses at the start of a
//! step, from how its inputs stood at the end of the step before.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::Value;

use super::blend::{add, along, control_named, mean, mix, on_plane, over, subtract, GraphPose};
use super::measure::Measure;
use super::{Graph, Node, NodeKind, Properties, Source};
use crate::clip::{Clip, Easing, Marker};
use crate::pose::JointPose;

/// The seconds a blend from one input to the next takes where none are given.
pub(super) const TRANSITION: f64 = 0.15;
/// The item of `PoseEasingStyle` for the one curve that is not straight.
const CUBIC: u32 = 5;
/// The bits of a marker's number that tell it from the others of its clip.
pub(super) const MARKER_BITS: u32 = 16;

/// What a node gave in a step.
#[derive(Clone, Debug, Default)]
pub(super) struct Stepped {
    pub pose: Rc<GraphPose>,
    /// The markers passed, each with how much of it is left on its way up.
    pub events: Vec<(f64, usize)>,
    /// Whether it came to its end, or went round once.
    pub done: bool,
}

/// What a switch of inputs blends from.
#[derive(Clone, Debug)]
pub(super) enum From {
    /// An input that plays on.
    Input(usize),
    /// The pose there was, when the switch came in the middle of another.
    Pose(Rc<GraphPose>),
}

/// How a node blends from one input to the next.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Fade {
    pub seconds: f64,
    pub smooth: bool,
}

impl Fade {
    /// How far the blend is after some seconds.
    pub fn share(self, elapsed: f64) -> f64 {
        if elapsed >= self.seconds {
            return 1.0;
        }
        let share = (elapsed / self.seconds).max(0.0);
        if self.smooth {
            Easing::CubicInOut.apply(share)
        } else {
            share
        }
    }
}

/// A shot of a `OneShotNode` that is playing.
#[derive(Clone, Copy, Debug, Default)]
struct Shot {
    /// How much of it there was when it began, and seconds since.
    from: f64,
    into: f64,
    /// Once it goes out: how much there was then, and seconds since.
    out: Option<(f64, f64)>,
    weight: f64,
}

/// What a node is doing.
#[derive(Clone, Debug, Default)]
pub(super) struct State {
    /// For a clip: how far it has played, in seconds of the clip, and whether it runs
    /// backwards.
    pub time: f64,
    pub started: bool,
    pub backwards: bool,
    /// For a node that plays one input at a time: which, and what it comes from.
    pub at: Option<usize>,
    pub from: Option<From>,
    pub elapsed: f64,
    pub fade: Fade,
    /// How many inputs, or rounds of them, have been played, and whether that was all.
    pub count: u32,
    pub over: bool,
    /// Whether its last step came to its end.
    pub done: bool,
    /// The last pose it gave.
    pub pose: Rc<GraphPose>,
    /// Where its own random numbers stand.
    pub random: Option<u64>,
    trigger: bool,
    shot: Option<Shot>,
}

/// One track's playing of a graph.
#[derive(Clone, Debug)]
pub struct GraphPlay {
    pub(super) graph: Rc<Graph>,
    pub(super) clips: BTreeMap<usize, Rc<Clip>>,
    parameters: BTreeMap<String, Value>,
    /// What each expression last gave.
    values: Vec<Value>,
    pub(super) states: Vec<State>,
    pub(super) measures: Vec<Option<Measure>>,
    steps: Vec<Option<Stepped>>,
    pose: Rc<GraphPose>,
    length: f64,
    pub(super) random: u64,
    /// How high the rig stands, as [`Animator::hip_height`](crate::Animator).
    pub(crate) hip_height: Option<f64>,
}

impl GraphPlay {
    /// A play that has not begun. `seed` settles what is picked at random.
    pub fn new(graph: Rc<Graph>, seed: u64) -> GraphPlay {
        let count = graph.nodes.len();
        let mut play = GraphPlay {
            parameters: graph.defaults.clone(),
            values: vec![Value::Nil; graph.expressions.len()],
            states: vec![State::default(); count],
            measures: vec![None; count],
            steps: vec![None; count],
            clips: BTreeMap::new(),
            pose: Rc::default(),
            length: 0.0,
            random: seed,
            hip_height: None,
            graph,
        };
        play.settle();
        play
    }

    /// The graph it plays.
    pub fn graph(&self) -> &Rc<Graph> {
        &self.graph
    }

    /// Gives a node its clip. Until it has one it moves nothing and its time stands.
    pub fn set_clip(&mut self, node: usize, clip: Rc<Clip>) {
        self.clips.insert(node, clip);
        self.settle();
    }

    /// How long the graph takes as it stands at its start, in seconds.
    pub fn length(&self) -> f64 {
        self.length
    }

    fn settle(&mut self) {
        let mut start = GraphPlay {
            states: vec![State::default(); self.states.len()],
            measures: vec![None; self.states.len()],
            steps: Vec::new(),
            clips: self.clips.clone(),
            graph: self.graph.clone(),
            parameters: self.parameters.clone(),
            values: self.values.clone(),
            pose: Rc::default(),
            ..*self
        };
        self.length = start.measure(self.graph.output).length;
    }

    /// The parameters and what each is now.
    pub fn parameters(&self) -> &BTreeMap<String, Value> {
        &self.parameters
    }

    /// Sets a parameter. Returns `false` for one the graph does not have.
    pub fn set_parameter(&mut self, name: &str, value: Value) -> bool {
        match self.parameters.get_mut(name) {
            Some(parameter) => {
                *parameter = value;
                true
            }
            None => false,
        }
    }

    /// Gives what an expression of the graph comes to, by its number.
    pub fn set_expression(&mut self, index: usize, value: Value) {
        if let Some(kept) = self.values.get_mut(index) {
            *kept = value;
        }
    }

    /// Goes back to the start. The parameters stay.
    pub fn restart(&mut self) {
        self.states.fill(State::default());
        self.settle();
        self.advance(0.0);
    }

    /// The pose as the last step left it.
    pub fn pose(&self) -> &GraphPose {
        &self.pose
    }

    /// Every joint of the [pose](Self::pose) that is there at all, with how much of it.
    pub fn joints(&self) -> impl Iterator<Item = (&Rc<str>, f64, JointPose)> {
        let joints = self.shown();
        joints.filter(|(name, ..)| control_named(name).is_none())
    }

    /// Every control of a face the pose moves, with how much of it there is and its
    /// number.
    pub fn numbers(&self) -> impl Iterator<Item = (&str, f64, f64)> {
        let shown = self.shown();
        shown.filter_map(|(name, whole, pose)| {
            Some((control_named(name)?, whole, pose.translation[0]))
        })
    }

    fn shown(&self) -> impl Iterator<Item = (&Rc<str>, f64, JointPose)> {
        let all = self.pose.iter();
        all.filter(|(_, (whole, _))| *whole > 0.0)
            .map(|(name, (whole, pose))| (name, *whole, *pose))
    }

    /// Moves on by `dt` seconds, and returns the numbers of the markers passed. Time
    /// below zero runs the clips backwards.
    pub fn advance(&mut self, dt: f64) -> Vec<usize> {
        self.measures.fill(None);
        self.steps.fill(None);
        self.measure_all();
        let out = self.step(self.graph.output, dt);
        self.pose = out.pose;
        let heard = out.events.into_iter().filter(|(weight, _)| *weight > 0.0);
        heard.map(|(_, marker)| marker).collect()
    }

    /// A marker by the number [`advance`](Self::advance) gave.
    pub fn marker(&self, number: usize) -> Option<&Marker> {
        let clip = self.clips.get(&(number >> MARKER_BITS))?;
        clip.markers.get(number & ((1 << MARKER_BITS) - 1))
    }

    /// The value of a property now, or `None` for one that is not set.
    pub(super) fn value<'a>(&'a self, of: &'a Properties, name: &str) -> Option<&'a Value> {
        let value = match of.get(name)? {
            Source::Fixed(value) => Some(value),
            Source::Parameter(name) => self.parameters.get(name),
            Source::Expression(index) => self.values.get(*index),
        };
        value.filter(|value| !matches!(value, Value::Nil))
    }

    pub(super) fn number(&self, of: &Properties, name: &str, otherwise: f64) -> f64 {
        let number = match self.value(of, name) {
            Some(Value::Number(number)) => *number,
            Some(Value::Int(number)) => *number as f64,
            _ => otherwise,
        };
        if number.is_finite() {
            number
        } else {
            otherwise
        }
    }

    pub(super) fn flag(&self, of: &Properties, name: &str, otherwise: bool) -> bool {
        match self.value(of, name) {
            Some(Value::Bool(flag)) => *flag,
            Some(_) => true,
            None => otherwise,
        }
    }

    pub(super) fn item(&self, of: &Properties, name: &str) -> Option<u32> {
        match self.value(of, name)? {
            Value::Enum(item) => Some(item.value),
            Value::Number(number) => Some(*number as u32),
            Value::Int(number) => u32::try_from(*number).ok(),
            _ => None,
        }
    }

    pub(super) fn text(&self, of: &Properties, name: &str) -> Option<Rc<str>> {
        match self.value(of, name)? {
            Value::String(text) => Some(text.clone()),
            _ => None,
        }
    }

    /// A blend's seconds and curve, by the names of their properties.
    pub(super) fn fade(&self, of: &Properties, seconds: &str, curve: &str) -> Fade {
        Fade {
            seconds: self.number(of, seconds, TRANSITION).max(0.0),
            smooth: self.item(of, curve) == Some(CUBIC),
        }
    }

    /// Moves a node on, unless this step has already.
    pub(super) fn step(&mut self, index: usize, dt: f64) -> Stepped {
        if let Some(stepped) = &self.steps[index] {
            return stepped.clone();
        }
        let graph = self.graph.clone();
        let node = &graph.nodes[index];
        let stepped = match node.kind {
            NodeKind::Invalid => Stepped::default(),
            NodeKind::Clip => self.step_clip(index, node, dt),
            NodeKind::Blend1D | NodeKind::Blend2D => self.step_blend(node, dt),
            NodeKind::Output => self.step_pin(node, "Pose", dt),
            NodeKind::Speed => {
                let speed = self.number(&node.properties, "Speed", 1.0);
                self.step_pin(node, "Pose", dt * speed)
            }
            NodeKind::Mask => self.step_mask(node, dt),
            NodeKind::Over | NodeKind::Add | NodeKind::Subtract => self.step_pair(node, dt),
            NodeKind::OneShot => self.step_shot(index, node, dt),
            NodeKind::Composite => self.step_layers(node, dt),
            _ => {
                self.choose(index, node);
                self.step_chosen(index, node, dt)
            }
        };
        self.states[index].done = stepped.done;
        self.states[index].pose = stepped.pose.clone();
        self.steps[index] = Some(stepped.clone());
        stepped
    }

    /// Puts a node, and all that is under it, back to the start.
    pub(super) fn reset(&mut self, index: usize) {
        let graph = self.graph.clone();
        let (mut left, mut seen) = (vec![index], vec![false; graph.nodes.len()]);
        while let Some(index) = left.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            self.states[index] = State::default();
            self.steps[index] = None;
            self.measures[index] = None;
            left.extend(graph.nodes[index].inputs.iter().map(|input| input.node));
        }
    }

    fn step_pin(&mut self, node: &Node, pin: &str, dt: f64) -> Stepped {
        match node.input(pin) {
            Some(input) => self.step(input.node, dt),
            None => Stepped::default(),
        }
    }

    /// How much each input of a blend counts.
    pub(super) fn weights(&self, node: &Node) -> Vec<(usize, f64)> {
        let of = &node.properties;
        let inputs = node.inputs.iter();
        if node.kind == NodeKind::Blend1D {
            let places = inputs.map(|input| self.number(&input.properties, "Position", 0.0));
            let places: Vec<f64> = places.collect();
            return along(&places, self.number(of, "Position", 0.0));
        }
        let place = |of: &Properties| [self.number(of, "X", 0.0), self.number(of, "Y", 0.0)];
        let places: Vec<[f64; 2]> = inputs.map(|input| place(&input.properties)).collect();
        let polar = self.item(of, "InputMode") == Some(1);
        on_plane(&places, place(of), polar)
    }

    pub(super) fn is_synced(&self, node: &Node) -> bool {
        self.item(&node.properties, "PhaseSync").unwrap_or(0) == 0
    }

    fn step_blend(&mut self, node: &Node, dt: f64) -> Stepped {
        let weights = self.weights(node);
        let together = if self.is_synced(node) {
            self.mean_length(node, &weights)
        } else {
            0.0
        };
        // Those that count for nothing keep time with the rest.
        let mut given: Vec<Stepped> = Vec::new();
        for input in &node.inputs {
            let own = self.measure(input.node).length;
            let share = if together > 0.0 && own > 0.0 {
                own / together
            } else {
                1.0
            };
            given.push(self.step(input.node, dt * share));
        }
        let Some((main, weight)) = heaviest(&weights) else {
            return Stepped::default();
        };
        let pose = match weights[..] {
            [(a, _), (b, share)] if node.kind == NodeKind::Blend1D => {
                mix(&given[a].pose, &given[b].pose, share)
            }
            _ => {
                let poses = weights
                    .iter()
                    .map(|(input, weight)| (*weight, &*given[*input].pose));
                mean(poses)
            }
        };
        let main = &mut given[main];
        Stepped {
            pose: Rc::new(pose),
            events: scaled(std::mem::take(&mut main.events), weight),
            done: main.done,
        }
    }

    fn step_mask(&mut self, node: &Node, dt: f64) -> Stepped {
        let mut out = self.step_pin(node, "Pose", dt);
        let Some(mask) = &node.mask else {
            return out;
        };
        let of = &node.properties;
        let invert = self.flag(of, "Invert", false);
        let weight = self.number(of, "Weight", 1.0).clamp(0.0, 1.0);
        let masked = out.pose.iter().map(|(joint, (whole, pose))| {
            let own = match control_named(joint) {
                // A face goes with its head unless the mask names the control.
                Some(control) => mask.get(control).or_else(|| mask.get("Head")),
                None => mask.get(joint),
            };
            let own = own.copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let own = if invert { 1.0 - own } else { own };
            (joint.clone(), (whole * own * weight, *pose))
        });
        out.pose = Rc::new(masked.collect());
        out
    }

    fn step_pair(&mut self, node: &Node, dt: f64) -> Stepped {
        let [first, second] = node.kind.pins() else {
            return Stepped::default();
        };
        let base = self.step_pin(node, first, dt);
        let more = self.step_pin(node, second, dt);
        let weight = self.number(&node.properties, "Weight", 1.0);
        let (blend, heard) = match node.kind {
            NodeKind::Add => (1, 1.0),
            NodeKind::Subtract => (2, 1.0),
            _ => (0, weight),
        };
        lay(base, more, blend, weight, heard)
    }

    fn step_layers(&mut self, node: &Node, dt: f64) -> Stepped {
        let mut out = self.step_pin(node, "Base", dt);
        for input in node.inputs.iter().filter(|input| input.pin != "Base") {
            let layer = self.step(input.node, dt);
            let of = &input.properties;
            let mut weight = self.number(of, "Weight", 1.0);
            if !self.flag(of, "Extrapolate", false) {
                weight = weight.clamp(0.0, 1.0);
            }
            let blend = self.item(of, "BlendMode").unwrap_or(0);
            out = lay(out, layer, blend, weight, weight);
        }
        out
    }

    fn step_shot(&mut self, index: usize, node: &Node, dt: f64) -> Stepped {
        let base = self.step_pin(node, "Base", dt);
        let Some(input) = node.input("OneShot") else {
            return base;
        };
        let of = &node.properties;
        let trigger = self.flag(of, "Trigger", false);
        let fired = trigger && !self.states[index].trigger;
        self.states[index].trigger = trigger;
        let mut shot = self.states[index].shot;
        let out = self.fade(of, "TransitionOutDuration", "TransitionOutCurve");
        if fired && (shot.is_none() || self.flag(of, "Interruptible", true)) {
            self.reset(input.node);
            shot = Some(Shot {
                from: shot.map_or(0.0, |shot| shot.weight),
                ..Shot::default()
            });
        } else if let Some(shot) = shot.as_mut().filter(|shot| shot.out.is_none()) {
            let early = self.item(of, "TransitionOutWhen") == Some(1);
            let done = self.states[input.node].done
                || early && self.measure(input.node).left <= out.seconds;
            if done || self.flag(of, "Cancel", false) {
                shot.out = Some((shot.weight, 0.0));
            }
        }
        let Some(mut playing) = shot else {
            return base;
        };
        let given = self.step(input.node, dt);
        if let Some((from, elapsed)) = &mut playing.out {
            *elapsed += dt.abs();
            playing.weight = *from * (1.0 - out.share(*elapsed));
        } else {
            let fade = self.fade(of, "TransitionInDuration", "TransitionInCurve");
            playing.into += dt.abs();
            playing.weight = playing.from + (1.0 - playing.from) * fade.share(playing.into);
        }
        let over = playing.out.is_some() && playing.weight <= 0.0;
        self.states[index].shot = (!over).then_some(playing);
        let blend = self.item(of, "BlendMode").unwrap_or(0);
        lay(base, given, blend, playing.weight, playing.weight)
    }
}

/// The input that counts most, and for how much.
pub(super) fn heaviest(weights: &[(usize, f64)]) -> Option<(usize, f64)> {
    let first = weights
        .iter()
        .copied()
        .reduce(|best, next| if next.1 > best.1 { next } else { best });
    first.filter(|(_, weight)| *weight > 0.0)
}

pub(super) fn scaled(mut events: Vec<(f64, usize)>, weight: f64) -> Vec<(f64, usize)> {
    for (own, _) in &mut events {
        *own *= weight;
    }
    events
}

/// Lays what one node gave on what another did, by an item of
/// `AnimationNodeBlendMode`. The end of the first is the end of both.
fn lay(base: Stepped, more: Stepped, blend: u32, weight: f64, heard: f64) -> Stepped {
    let pose = match blend {
        1 => add(&base.pose, &more.pose, weight),
        2 => subtract(&base.pose, &more.pose, weight),
        _ => over(&base.pose, &more.pose, weight),
    };
    let mut events = base.events;
    events.extend(scaled(more.events, heard));
    Stepped {
        pose: Rc::new(pose),
        events,
        done: base.done,
    }
}
