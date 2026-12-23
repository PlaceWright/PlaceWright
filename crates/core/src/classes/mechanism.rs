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

/// The parts an enabled instance holds together as one body, or as two if `welds` is
/// false.
struct Link {
    parts: [InstanceId; 2],
    welds: bool,
}

fn link(model: &DataModel, id: InstanceId) -> Option<Link> {
    let is = |class: &str| model.is_a(id, class) == Ok(true);
    let of_parts = is("JointInstance") || is("WeldConstraint");
    if !(of_parts || is("Constraint")) || !model.read(id).flag("Enabled", true) {
        return None;
    }
    let (parts, welds) = if of_parts {
        let part = |name: &str| model.read(id).instance_of(name, "BasePart");
        // What holds a character in a seat holds two bodies together.
        let seats = is("Weld") && model.name(id).is_ok_and(|name| *name == *SEAT_WELD);
        ([part("Part0")?, part("Part1")?], !seats)
    } else {
        let [one, two] = constraint::attachments(model, id)?;
        let on = |attachment| constraint::seat(model, attachment)?.0;
        let welds = is("RigidConstraint") || is("AnimationConstraint");
        ([on(one)?, on(two)?], welds)
    };
    (parts[0] != parts[1]).then_some(Link { parts, welds })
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
        } else if let Some(link) = link(model, id) {
            links.push(link);
        }
    }
    let links: Vec<([usize; 2], bool)> = links
        .iter()
        .filter_map(|link| {
            let [one, two] = link.parts;
            Some(([*index.get(&one)?, *index.get(&two)?], link.welds))
        })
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
