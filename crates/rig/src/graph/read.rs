//! Reads a graph from the instances of an `AnimationGraphDefinition`.
//!
//! - A node is an `AnimationNodeDefinition`; its properties are its attributes.
//! - An `ObjectValue` in a node that points at another node is the input of that name,
//!   and its attributes are that input's properties.
//! - One that points at the `AnimationValueOutputDefinition` of an expression drives the
//!   property of its name.
//! - The parameters are the attributes of the graph itself.
//!
//! How the editor ties a property straight to a parameter is not documented. One that
//! points at any other instance is taken for the parameter of that instance's name.
//! What holds a transition is not documented either: whatever is in the state machine
//! and has a `To` is taken for one.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};

use super::{
    Graph, Input, Node, NodeKind, Properties, Source, Way, DEEPEST, GRAPH_CLASS, LONGEST_PARAMETER,
    MOST_BLEND_2D, MOST_LEAVING, MOST_NODES, MOST_STATES, NODE_CLASS,
};
use crate::clip::Priority;

const EXPRESSION_CLASS: &str = "AnimationValueNodeDefinition";
const OUTPUT_CLASS: &str = "AnimationValueOutputDefinition";
/// The item of `AnimationValueNodeType` for an expression.
const EXPRESSION: u32 = 1;
/// The bytes a node keeps the names of its input pins in, in order.
pub const PINS_PROPERTY: &str = "InputPinData";

/// Gives the attributes of an instance. The tree keeps them in a form this crate does
/// not read.
pub type Attributes<'a> = &'a dyn Fn(&DataModel, InstanceId) -> Vec<(String, Value)>;

/// The names of a node's input pins: those it was given, or those its kind starts with.
pub fn read_pins(model: &DataModel, node: InstanceId) -> Vec<String> {
    let of = model.read(node);
    let listed = of.stored(PINS_PROPERTY).is_some();
    let bytes = of.bytes(PINS_PROPERTY).filter(|_| listed);
    bytes
        .and_then(|bytes| pins_from(&bytes))
        .unwrap_or_else(|| {
            let kind = NodeKind::from_number(of.item("NodeType", 0));
            kind.pins().iter().map(|pin| (*pin).to_owned()).collect()
        })
}

/// The bytes of a list of pins: a version, a count, and each name after its length, all
/// numbers little-endian.
pub fn write_pins(pins: &[String]) -> Vec<u8> {
    let mut out = 1u32.to_le_bytes().to_vec();
    out.extend((pins.len() as u32).to_le_bytes());
    for pin in pins {
        out.extend((pin.len() as u32).to_le_bytes());
        out.extend(pin.as_bytes());
    }
    out
}

fn pins_from(bytes: &[u8]) -> Option<Vec<String>> {
    fn number(rest: &mut &[u8]) -> Option<usize> {
        let (four, left) = rest.split_first_chunk()?;
        *rest = left;
        Some(u32::from_le_bytes(*four) as usize)
    }
    let mut rest = bytes;
    let _version = number(&mut rest)?;
    let count = number(&mut rest)?;
    let mut pins = Vec::new();
    for _ in 0..count {
        let length = number(&mut rest)?;
        let (name, left) = rest.split_at_checked(length)?;
        rest = left;
        pins.push(String::from_utf8(name.to_vec()).ok()?);
    }
    Some(pins)
}

/// What is known while a graph is read.
struct Reader<'a> {
    model: &'a DataModel,
    attributes: Attributes<'a>,
    nodes: HashMap<InstanceId, usize>,
    /// The source each value node, and each of its outputs, stands for.
    values: HashMap<InstanceId, Source>,
    parameters: BTreeMap<String, Value>,
}

impl Reader<'_> {
    /// The `ObjectValue`s in an instance: each with its name and what it points at.
    fn wires(&self, id: InstanceId) -> Vec<(InstanceId, Rc<str>, Option<InstanceId>)> {
        let children = self.model.children(id).unwrap_or_default();
        let wires = children.into_iter().filter(|child| {
            let of = self.model.read(*child);
            of.is("ObjectValue")
        });
        wires
            .map(|wire| {
                let name = self.model.name(wire).unwrap_or_default();
                (wire, name, self.model.read(wire).instance("Value"))
            })
            .collect()
    }

    /// The properties of an instance: its attributes, and what drives them.
    fn properties(&self, id: InstanceId) -> Properties {
        let attributes = (self.attributes)(self.model, id).into_iter();
        let mut out: Properties = attributes
            .map(|(name, value)| (name, Source::Fixed(value)))
            .collect();
        for (_, name, target) in self.wires(id) {
            let Some(target) = target.filter(|target| !self.nodes.contains_key(target)) else {
                continue;
            };
            let source = self.values.get(&target).cloned().or_else(|| {
                let parameter = self.model.name(target).ok()?;
                let known = self.parameters.contains_key(&*parameter);
                known.then(|| Source::Parameter(parameter.to_string()))
            });
            if let Some(source) = source {
                out.insert(name.to_string(), source);
            }
        }
        out
    }

    /// The node an `ObjectValue` of a name in an instance points at.
    fn pointed(&self, id: InstanceId, name: &str) -> Option<usize> {
        let mut wires = self.wires(id).into_iter();
        let (_, _, target) = wires.find(|(_, own, _)| &**own == name)?;
        self.nodes.get(&target?).copied()
    }

    fn node(&self, id: InstanceId) -> Node {
        let kind = NodeKind::from_number(self.model.read(id).item("NodeType", 0));
        let pins = read_pins(self.model, id);
        let mut inputs: Vec<(usize, Input)> = Vec::new();
        for (wire, name, target) in self.wires(id) {
            let Some(node) = target.and_then(|target| self.nodes.get(&target)) else {
                continue;
            };
            if kind == NodeKind::StateMachine && &*name == "EntryState" {
                continue;
            }
            let place = pins.iter().position(|pin| *pin == *name);
            // Those the list leaves out come last; a node with fixed pins has no others.
            if place.is_none() && !kind.pins().is_empty() && kind != NodeKind::Composite {
                continue;
            }
            let input = Input {
                pin: name.to_string(),
                node: *node,
                properties: self.properties(wire),
            };
            inputs.push((place.unwrap_or(pins.len()), input));
        }
        inputs.sort_by_key(|(place, _)| *place);
        let inputs: Vec<Input> = inputs.into_iter().map(|(_, input)| input).collect();

        let state = |node: Option<usize>| inputs.iter().position(|i| Some(i.node) == node);
        let (mut entry, mut ways) = (None, Vec::new());
        if kind == NodeKind::StateMachine {
            entry = state(self.pointed(id, "EntryState"));
            for way in self.model.descendants(id).unwrap_or_default() {
                let Some(to) = state(self.pointed(way, "To")) else {
                    continue;
                };
                let from = self.pointed(way, "From");
                let left = state(from);
                // A way from something that is not a state is never taken.
                if from.is_none() || left.is_some() {
                    let properties = self.properties(way);
                    ways.push(Way {
                        from: left,
                        to,
                        properties,
                    });
                }
            }
        }
        Node {
            kind,
            properties: self.properties(id),
            mask: (kind == NodeKind::Mask).then(|| self.mask(id)).flatten(),
            inputs,
            entry,
            ways,
        }
    }

    /// How much of each joint a mask lets through: the numbers among the attributes of
    /// its `Mask`, and of what that points at.
    fn mask(&self, id: InstanceId) -> Option<BTreeMap<Rc<str>, f64>> {
        let mut wires = self.wires(id).into_iter();
        let (mask, _, target) = wires.find(|(_, name, _)| &**name == "Mask")?;
        let holders = target.into_iter().chain([mask]);
        let all = holders.flat_map(|id| (self.attributes)(self.model, id));
        let weights = all.filter_map(|(name, value)| match value {
            Value::Number(weight) if weight.is_finite() => Some((name.into(), weight)),
            Value::Int(weight) => Some((name.into(), weight as f64)),
            _ => None,
        });
        Some(weights.collect())
    }
}

/// The animations the graphs under an instance play: each node that names one, and the
/// id it names, in tree order.
pub fn clips_named(
    model: &DataModel,
    within: InstanceId,
    attributes: Attributes<'_>,
) -> Vec<(InstanceId, Rc<str>)> {
    let all = model.descendants(within).unwrap_or_default();
    let nodes = all.into_iter().filter(|id| model.read(*id).is(NODE_CLASS));
    let named = nodes.filter_map(|id| {
        let mut all = attributes(model, id).into_iter();
        match all.find(|(name, _)| name == "AnimationId")? {
            (_, Value::String(text)) if !text.trim().is_empty() => Some((id, text)),
            _ => None,
        }
    });
    named.collect()
}

/// Whether an expression is no more than a parameter's name.
fn is_parameter(text: &str, parameters: &BTreeMap<String, Value>) -> bool {
    parameters.contains_key(text)
}

/// Reads the graph an `AnimationGraphDefinition` says, or why it cannot be played.
pub fn read_graph(
    model: &DataModel,
    id: InstanceId,
    attributes: Attributes<'_>,
) -> Result<Graph, String> {
    if !model.read(id).is(GRAPH_CLASS) {
        return Err(format!("it is not an {GRAPH_CLASS}"));
    }
    let mut reader = Reader {
        model,
        attributes,
        nodes: HashMap::new(),
        values: HashMap::new(),
        parameters: attributes(model, id).into_iter().collect(),
    };
    for (name, value) in &reader.parameters {
        let long = |text: &str| text.chars().count() > LONGEST_PARAMETER;
        if long(name) || matches!(value, Value::String(text) if long(text)) {
            return Err(format!(
                "the parameter `{name}` or its value is longer than {LONGEST_PARAMETER} characters"
            ));
        }
    }
    let (mut ids, mut expressions) = (Vec::new(), Vec::new());
    for id in model.descendants(id).unwrap_or_default() {
        let of = model.read(id);
        if of.is(NODE_CLASS) {
            reader.nodes.insert(id, ids.len());
            ids.push(id);
        } else if of.is(EXPRESSION_CLASS) && of.item("NodeType", 0) == EXPRESSION {
            let mut written = attributes(model, id).into_iter();
            let text = match written.find(|(name, _)| name == "Expression") {
                Some((_, Value::String(text))) => text.trim().to_owned(),
                _ => continue,
            };
            let source = if is_parameter(&text, &reader.parameters) {
                Source::Parameter(text)
            } else {
                expressions.push(text);
                Source::Expression(expressions.len() - 1)
            };
            for output in model.children(id).unwrap_or_default() {
                if model.read(output).is(OUTPUT_CLASS) {
                    reader.values.insert(output, source.clone());
                }
            }
            reader.values.insert(id, source);
        }
    }
    if ids.len() > MOST_NODES {
        return Err(format!("it has more than {MOST_NODES} nodes"));
    }
    let mut nodes: Vec<Node> = ids.into_iter().map(|id| reader.node(id)).collect();
    // The condition of a way between states is an expression of its own.
    for way in nodes.iter_mut().flat_map(|node| &mut node.ways) {
        if let Some(Source::Fixed(Value::String(text))) = way.properties.get("Expression") {
            let text = text.trim().to_owned();
            let source = if is_parameter(&text, &reader.parameters) {
                Source::Parameter(text)
            } else {
                expressions.push(text);
                Source::Expression(expressions.len() - 1)
            };
            way.properties.insert("Expression".to_owned(), source);
        }
    }
    let output = nodes.iter().position(|node| node.kind == NodeKind::Output);
    let output = output.ok_or("it has no GraphOutput node")?;
    check(&nodes, output)?;
    let priority = model.read(id).item_name("Priority");
    Ok(Graph {
        name: model.name(id).unwrap_or_default().to_string(),
        priority: priority
            .and_then(|name| Priority::from_name(&name))
            .unwrap_or_default(),
        defaults: reader.parameters,
        expressions,
        nodes,
        output,
    })
}

/// Says what makes a graph one that does not load: a limit it passes, or a node that is
/// under itself.
fn check(nodes: &[Node], output: usize) -> Result<(), String> {
    for node in nodes {
        if node.kind == NodeKind::Blend2D && node.inputs.len() > MOST_BLEND_2D {
            return Err(format!("a Blend2D has more than {MOST_BLEND_2D} inputs"));
        }
        if node.kind != NodeKind::StateMachine {
            continue;
        }
        if node.inputs.len() > MOST_STATES {
            return Err(format!(
                "a state machine has more than {MOST_STATES} states"
            ));
        }
        for state in 0..node.inputs.len() {
            let leaving = node.ways.iter().filter(|way| way.from == Some(state));
            if leaving.count() > MOST_LEAVING {
                return Err(format!("a state has more than {MOST_LEAVING} transitions"));
            }
        }
    }
    let mut depths = vec![None; nodes.len()];
    let deepest = depth(nodes, output, &mut depths, &mut Vec::new())?;
    // The output itself is not one of them.
    if deepest > DEEPEST + 1 {
        return Err(format!("its nodes are more than {DEEPEST} deep"));
    }
    Ok(())
}

fn depth(
    nodes: &[Node],
    at: usize,
    depths: &mut [Option<usize>],
    above: &mut Vec<usize>,
) -> Result<usize, String> {
    if above.contains(&at) {
        return Err("one of its nodes is an input of itself".to_owned());
    }
    if let Some(depth) = depths[at] {
        return Ok(depth);
    }
    above.push(at);
    let mut deepest = 0;
    for input in &nodes[at].inputs {
        deepest = deepest.max(depth(nodes, input.node, depths, above)?);
    }
    above.pop();
    depths[at] = Some(deepest + 1);
    Ok(deepest + 1)
}
