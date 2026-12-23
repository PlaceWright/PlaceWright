//! Which parts move together: assemblies, whose parts are welded or jointed into one
//! body, and mechanisms, whose assemblies are connected by constraints.

use std::collections::{BTreeMap, HashMap};

use crate::classes::constraint;
use crate::classes::humanoid::SEAT_WELD;
use crate::tree::datamodel::DataModel;
use crate::InstanceId;

/// One mechanism under `Workspace`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mechanism {
    /// Its assemblies, each part in the order the tree has it. An anchored assembly is
    /// one of its own, whatever is connected to it.
    pub assemblies: Vec<Vec<InstanceId>>,
    /// Whether it is one anchored assembly.
    pub anchored: bool,
}

/// The classes whose joints hold two parts as one. An `AnimationConstraint` does only
/// while it is kinematic.
const RIGID: [&str; 10] = [
    "Weld",
    "Snap",
    "ManualWeld",
    "Glue",
    "ManualGlue",
    "Motor",
    "Motor6D",
    "WeldConstraint",
    "RigidConstraint",
    "AnimationConstraint",
];

/// The class that only lets two parts pass through each other.
pub const PARTS_ONLY: &str = "NoCollisionConstraint";

/// What a joint or a constraint is between.
#[derive(Clone, Copy, Debug)]
pub struct Link {
    /// Its `Part0` and `Part1`, or what its attachments are in; `None` for the world.
    pub parts: [Option<InstanceId>; 2],
    /// Whether it holds them as one.
    pub rigid: bool,
}

/// What an instance of a joint's or a constraint's class is between. `None` for one that
/// is off, names fewer parts than it needs, or one twice.
pub fn link(model: &DataModel, id: InstanceId) -> Option<Link> {
    let read = model.read(id);
    let parts = if read.is(constraint::CLASS) {
        match constraint::attachments(model, id) {
            Some(both) => {
                let [one, two] = both.map(|one| constraint::seat(model, one));
                [one?.0, two?.0]
            }
            None if constraint::works_alone(model, id) => {
                let one = read.instance("Attachment0")?;
                [None, constraint::seat(model, one)?.0]
            }
            None => return None,
        }
    } else {
        let part = |name: &str| read.instance_of(name, "BasePart");
        [Some(part("Part0")?), Some(part("Part1")?)]
    };
    if parts[0] == parts[1] || !read.flag("Enabled", true) {
        return None;
    }
    let class = model.class_name(id).ok()?;
    let rigid = RIGID.contains(&&*class)
        && (&*class != "AnimationConstraint" || read.flag("IsKinematic", false));
    Some(Link { parts, rigid })
}

/// The two parts a link moves together under one owner, and whether as one body. What
/// holds a character in a seat holds two bodies.
fn ties(model: &DataModel, id: InstanceId) -> Option<([InstanceId; 2], bool)> {
    let is = |class: &str| model.is_a(id, class) == Ok(true);
    let one = is("JointInstance") || is("WeldConstraint") || is(constraint::CLASS);
    if !one || is(PARTS_ONLY) {
        return None;
    }
    let link = link(model, id)?;
    let seats = is("Weld") && model.name(id).is_ok_and(|name| *name == *SEAT_WELD);
    Some(([link.parts[0]?, link.parts[1]?], link.rigid && !seats))
}

/// Sets of parts that are joined two at a time.
struct Sets(Vec<usize>);

impl Sets {
    fn of(&mut self, mut at: usize) -> usize {
        while self.0[at] != at {
            self.0[at] = self.0[self.0[at]];
            at = self.0[at];
        }
        at
    }

    /// Joins two sets; the one that comes first names both.
    fn join(&mut self, one: usize, two: usize) {
        let (one, two) = (self.of(one), self.of(two));
        self.0[one.max(two)] = one.min(two);
    }
}

/// Every mechanism under `Workspace`, in the order the tree has their first parts.
pub fn mechanisms(model: &DataModel) -> Vec<Mechanism> {
    let Some(workspace) = model.service("Workspace") else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    let mut index = HashMap::new();
    let mut links = Vec::new();
    for id in model.descendants(workspace).unwrap_or_default() {
        let read = model.read(id);
        if read.is("BasePart") {
            if !read.is("Terrain") {
                index.insert(id, parts.len());
                parts.push(id);
            }
        } else if let Some(link) = ties(model, id) {
            links.push(link);
        }
    }
    let links: Vec<([usize; 2], bool)> = links
        .iter()
        .filter_map(|([one, two], welds)| Some(([*index.get(one)?, *index.get(two)?], *welds)))
        .collect();

    let mut assemblies = Sets((0..parts.len()).collect());
    for ([one, two], welds) in &links {
        if *welds {
            assemblies.join(*one, *two);
        }
    }
    let mut anchored = vec![false; parts.len()];
    for (at, part) in parts.iter().enumerate() {
        if model.read(*part).flag("Anchored", false) {
            anchored[assemblies.of(at)] = true;
        }
    }
    let mut whole = Sets((0..parts.len()).map(|at| assemblies.of(at)).collect());
    for ([one, two], _) in &links {
        let ends = [assemblies.of(*one), assemblies.of(*two)];
        if !ends.iter().any(|end| anchored[*end]) {
            whole.join(ends[0], ends[1]);
        }
    }

    let mut found: BTreeMap<usize, BTreeMap<usize, Vec<InstanceId>>> = BTreeMap::new();
    for (at, part) in parts.iter().enumerate() {
        let mechanism = found.entry(whole.of(at)).or_default();
        mechanism.entry(assemblies.of(at)).or_default().push(*part);
    }
    found
        .into_iter()
        .map(|(first, assemblies)| Mechanism {
            assemblies: assemblies.into_values().collect(),
            anchored: anchored[first],
        })
        .collect()
}
