//! Animation graphs: nodes that play clips and select, blend and layer what other
//! nodes give, driven by parameters a script sets.
//!
//! A [`Graph`] is what an `AnimationGraphDefinition` says, read by [`read_graph`], and
//! never changes. A [`GraphPlay`] is one track's playing of it. Expressions are not run
//! here: the caller gives the value of each before every step.
//!
//! What each kind of node does follows Roblox's public documentation of
//! `AnimationNodeType` and of the graph editor.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::Value;

use crate::clip::Priority;

mod blend;
mod choose;
mod leaf;
mod measure;
mod play;
mod read;

pub use blend::GraphPose;
pub use play::GraphPlay;
pub use read::{clips_named, read_graph, read_pins, write_pins, Attributes, PINS_PROPERTY};

/// The class of the instance a graph is read from.
pub const GRAPH_CLASS: &str = "AnimationGraphDefinition";
/// The class of a node of a graph.
pub const NODE_CLASS: &str = "AnimationNodeDefinition";

/// The most nodes a graph has.
pub const MOST_NODES: usize = 256;
/// The most nodes one inside another, from the output's input down.
pub const DEEPEST: usize = 16;
/// The most inputs of a blend in two directions.
pub const MOST_BLEND_2D: usize = 32;
/// The most characters in the name of a parameter, and in one that is a string.
pub const LONGEST_PARAMETER: usize = 50;
/// The most states of a state machine.
pub const MOST_STATES: usize = 64;
/// The most transitions that leave one state.
pub const MOST_LEAVING: usize = 8;

/// What a node does: the item of `AnimationNodeType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Not set: it moves nothing.
    Invalid,
    /// Adds a pose to another.
    Add,
    /// Lays a pose over another.
    Over,
    /// Blends by a place along a line.
    Blend1D,
    /// Blends by a place on a plane.
    Blend2D,
    /// Plays a clip.
    Clip,
    /// The end of the graph.
    Output,
    /// Lets only some joints through.
    Mask,
    /// Plays the first input whose condition holds.
    PrioritySelect,
    /// Plays its inputs in a random order.
    RandomSequence,
    /// Plays the input a string names.
    Select,
    /// Plays its inputs in turn.
    Sequence,
    /// Changes how fast its input plays.
    Speed,
    /// Takes a pose from another.
    Subtract,
    /// Plays an input once over another when it is told to.
    OneShot,
    /// Lays any number of poses over one.
    Composite,
    /// Plays states, and goes from one to the next by its transitions.
    StateMachine,
}

impl NodeKind {
    /// The kind of an item's number.
    pub fn from_number(number: u32) -> NodeKind {
        use NodeKind::*;
        let all = [
            Invalid,
            Add,
            Over,
            Blend1D,
            Blend2D,
            Clip,
            Output,
            Mask,
            PrioritySelect,
            RandomSequence,
            Select,
            Sequence,
            Speed,
            Subtract,
            OneShot,
            Composite,
            StateMachine,
        ];
        all.get(number as usize).copied().unwrap_or(Invalid)
    }

    /// The input pins a node of the kind has from the start.
    pub fn pins(self) -> &'static [&'static str] {
        match self {
            NodeKind::Add => &["Base", "Additive"],
            NodeKind::Over => &["Base", "Over"],
            NodeKind::Subtract => &["A", "B"],
            NodeKind::OneShot => &["Base", "OneShot"],
            NodeKind::Composite => &["Base"],
            NodeKind::Mask | NodeKind::Speed | NodeKind::Output => &["Pose"],
            _ => &[],
        }
    }

    /// The input that a node with fixed pins takes its length and its end from.
    fn main_pin(self) -> Option<&'static str> {
        self.pins().first().copied()
    }
}

/// Where the value of a property comes from.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// It is always this.
    Fixed(Value),
    /// It is a parameter of the graph, by its name.
    Parameter(String),
    /// It is what one of [`Graph::expressions`] gives.
    Expression(usize),
}

/// The properties of a node, an input or a transition, by name.
type Properties = BTreeMap<String, Source>;

/// One input of a node.
#[derive(Clone, Debug)]
struct Input {
    pin: String,
    /// The node it takes its pose from.
    node: usize,
    properties: Properties,
}

/// A way from one state of a state machine to another.
#[derive(Clone, Debug)]
struct Way {
    /// The input it leaves from, or `None` for any.
    from: Option<usize>,
    to: usize,
    properties: Properties,
}

/// One node.
#[derive(Clone, Debug)]
struct Node {
    kind: NodeKind,
    properties: Properties,
    inputs: Vec<Input>,
    /// For a mask: how much of each joint it lets through. One it does not name is let
    /// through not at all.
    mask: Option<BTreeMap<Rc<str>, f64>>,
    /// For a state machine: the state it starts in, and the ways between them.
    entry: Option<usize>,
    ways: Vec<Way>,
}

impl Node {
    fn input(&self, pin: &str) -> Option<&Input> {
        self.inputs.iter().find(|input| input.pin == pin)
    }
}

/// What an `AnimationGraphDefinition` says.
#[derive(Clone, Debug)]
pub struct Graph {
    /// Its `Name`.
    pub name: String,
    /// Its `Priority`.
    pub priority: Priority,
    /// The parameters it has, with the value each starts with.
    pub defaults: BTreeMap<String, Value>,
    /// The expressions its properties are driven by, as Luau. Each reads parameters by
    /// their names.
    pub expressions: Vec<String>,
    nodes: Vec<Node>,
    output: usize,
}

impl Graph {
    /// The clips it plays: for each node that plays one, its number and the clip's id.
    pub fn animations(&self) -> impl Iterator<Item = (usize, Rc<str>)> + '_ {
        self.nodes.iter().enumerate().filter_map(|(index, node)| {
            match node.properties.get("AnimationId") {
                Some(Source::Fixed(Value::String(id))) if node.kind == NodeKind::Clip => {
                    Some((index, id.clone()))
                }
                _ => None,
            }
        })
    }
}
