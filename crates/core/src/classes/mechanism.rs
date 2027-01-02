//! Which parts move together: assemblies, whose parts are welded or jointed into one
//! body, and mechanisms, whose assemblies are connected by constraints.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::classes::constraint;
use crate::classes::humanoid::{CLASS as HUMANOID, SEAT_WELD};
use crate::tree::datamodel::DataModel;
use crate::{Follower, InstanceId, TreeChange};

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

/// Two parts a link moves together, and whether as one body.
type Tie = ([InstanceId; 2], bool);

/// Whether an instance is of a class that can move two parts together.
fn may_tie(model: &DataModel, id: InstanceId) -> bool {
    let is = |class: &str| model.is_a(id, class) == Ok(true);
    (is("JointInstance") || is("WeldConstraint") || is(constraint::CLASS)) && !is(PARTS_ONLY)
}

/// Whether an instance is a part that can be of a mechanism.
fn is_part(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, "BasePart") == Ok(true) && model.is_a(id, "Terrain") != Ok(true)
}

/// The two parts a link moves together under one owner, and whether as one body. What
/// holds a character in a seat holds two bodies.
fn ties(model: &DataModel, id: InstanceId) -> Option<Tie> {
    let is = |class: &str| model.is_a(id, class) == Ok(true);
    if !may_tie(model, id) {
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

/// The mechanisms of some parts, which nothing but these ties connects, in the order of
/// their first parts.
fn sort(model: &DataModel, parts: &[InstanceId], ties: &[Tie]) -> Vec<Mechanism> {
    let index: HashMap<InstanceId, usize> = (parts.iter().enumerate())
        .map(|(at, id)| (*id, at))
        .collect();
    let links: Vec<([usize; 2], bool)> = ties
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

/// Every mechanism under `Workspace` that has a part free of an anchor, found by a walk of
/// all there is. [`Mechanisms`] keeps the same from one time to the next.
pub fn mechanisms(model: &DataModel) -> Vec<Mechanism> {
    let mut all = Mechanisms::default();
    all.read_all(model);
    all.iter().cloned().collect()
}

/// The mechanisms of a tree, kept as it changes: what changed is sorted again, with what is
/// tied to it, and not every part there is.
#[derive(Debug, Default)]
pub struct Mechanisms {
    follower: Option<Follower>,
    /// What each joint and constraint under `Workspace` ties.
    ties: HashMap<InstanceId, Tie>,
    /// The joints and constraints that tie each part.
    of_part: HashMap<InstanceId, BTreeSet<InstanceId>>,
    /// The constraints that name each attachment, and the two each names, wherever the
    /// attachments are: what one ties goes by the parts they are in.
    of_seat: HashMap<InstanceId, BTreeSet<InstanceId>>,
    seats: HashMap<InstanceId, Vec<InstanceId>>,
    /// The parts that ties connect, straight or through others, by the first of them, if
    /// one of them is loose; and which each part is of.
    clusters: BTreeMap<InstanceId, Cluster>,
    of: HashMap<InstanceId, InstanceId>,
    revision: u64,
}

#[derive(Debug)]
struct Cluster {
    parts: Vec<InstanceId>,
    mechanisms: Vec<Mechanism>,
}

/// The properties of a joint or a constraint that say what it ties.
const TIED_BY: [&str; 7] = [
    "Part0",
    "Part1",
    "Attachment0",
    "Attachment1",
    "Enabled",
    "IsKinematic",
    "Name",
];

/// The mechanisms of a tree, up to date with it. Whoever asks gets the same ones, so what
/// changed is sorted once.
pub fn kept(model: &DataModel) -> Option<Rc<RefCell<Mechanisms>>> {
    let workspace = model.service("Workspace")?;
    let kept = model.attached::<RefCell<Mechanisms>>(workspace).ok()?;
    kept.borrow_mut().refresh(model);
    Some(kept)
}

impl Mechanisms {
    /// Every mechanism with a part that is not anchored, in an order that stays.
    pub fn iter(&self) -> impl Iterator<Item = &Mechanism> {
        self.clusters.values().flat_map(|one| &one.mechanisms)
    }

    /// The mechanism a part is of, if that has a part that is not anchored.
    pub fn of_part(&self, part: InstanceId) -> Option<&Mechanism> {
        let cluster = self.clusters.get(self.of.get(&part)?)?;
        let mut all = cluster.mechanisms.iter();
        all.find(|one| one.assemblies.iter().flatten().any(|id| *id == part))
    }

    /// Another number whenever a mechanism came, went or changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The parts of the assembly a part is of, if there are others and welds alone hold them:
    /// no motor, which turns what it holds, and none of a character, whose joints let go and
    /// hold otherwise as it dies.
    pub fn welded(&self, model: &DataModel, part: InstanceId) -> Option<&[InstanceId]> {
        let cluster = self.clusters.get(self.of.get(&part)?)?;
        let assemblies = cluster.mechanisms.iter().flat_map(|one| &one.assemblies);
        let parts = assemblies.into_iter().find(|parts| parts.contains(&part))?;
        let turns = |joint: &InstanceId| {
            let read = model.read(*joint);
            read.is("Motor") || read.is("AnimationConstraint")
        };
        let joints = |part: &InstanceId| self.of_part.get(part).into_iter().flatten();
        let still = parts.len() > 1 && !parts.iter().flat_map(joints).any(turns);
        let limbs = || parts.iter().any(|part| is_of_character(model, *part));
        (still && !limbs()).then_some(parts)
    }

    fn refresh(&mut self, model: &DataModel) {
        let changes = match self.follower {
            Some(follower) if !model.has_changes_for(follower) => return,
            Some(follower) => model.changes_for(follower),
            None => {
                self.follower = Some(model.follow());
                None
            }
        };
        let Some(changes) = changes else {
            self.read_all(model);
            return;
        };
        // The parts to sort again, and the joints and constraints to read again.
        let mut parts = BTreeSet::new();
        let mut joints = BTreeSet::new();
        let mut moved = HashSet::new();
        for change in changes {
            match change {
                TreeChange::Property { id, property } => {
                    if &*property == "Anchored" {
                        parts.insert(id);
                    } else if TIED_BY.contains(&&*property)
                        && (self.seats.contains_key(&id) || may_tie(model, id))
                    {
                        joints.insert(id);
                    }
                }
                TreeChange::Parent { id, .. } => {
                    moved.insert(id);
                }
            }
        }
        for top in &moved {
            // What is in another that moved is met there.
            let mut above = model.parent(*top).ok().flatten();
            while let Some(id) = above.filter(|id| !moved.contains(id)) {
                above = model.parent(id).ok().flatten();
            }
            if above.is_some() {
                continue;
            }
            let under = model.descendants(*top).unwrap_or_default();
            for id in std::iter::once(*top).chain(under) {
                joints.extend(self.of_seat.get(&id).into_iter().flatten());
                if self.seats.contains_key(&id) || may_tie(model, id) {
                    joints.insert(id);
                } else if self.of.contains_key(&id)
                    || self.of_part.contains_key(&id)
                    || is_part(model, id)
                {
                    parts.insert(id);
                }
            }
        }
        for id in joints {
            self.read_joint(model, id, &mut parts);
        }
        self.sort_again(model, parts);
    }

    fn read_all(&mut self, model: &DataModel) {
        *self = Mechanisms {
            follower: self.follower,
            revision: self.revision,
            ..Mechanisms::default()
        };
        let mut parts = BTreeSet::new();
        if let Some(workspace) = model.service("Workspace") {
            for id in model.descendants(workspace).unwrap_or_default() {
                if is_part(model, id) {
                    parts.insert(id);
                } else if may_tie(model, id) {
                    self.read_joint(model, id, &mut BTreeSet::new());
                }
            }
        }
        self.sort_again(model, parts);
        self.revision += 1;
    }

    /// Reads what a joint or a constraint ties, and adds the parts it tied and ties if that
    /// changed.
    fn read_joint(&mut self, model: &DataModel, id: InstanceId, parts: &mut BTreeSet<InstanceId>) {
        for seat in self.seats.remove(&id).unwrap_or_default() {
            if let Some(all) = self.of_seat.get_mut(&seat) {
                all.remove(&id);
                if all.is_empty() {
                    self.of_seat.remove(&seat);
                }
            }
        }
        let mut now = None;
        if is_inside(model, id) {
            now = ties(model, id);
            let named = ["Attachment0", "Attachment1"].map(|name| model.read(id).instance(name));
            let named: Vec<InstanceId> = named.into_iter().flatten().collect();
            for seat in &named {
                self.of_seat.entry(*seat).or_default().insert(id);
            }
            self.seats.insert(id, named);
        }
        let last = self.ties.get(&id).copied();
        if last == now {
            return;
        }
        for part in last.iter().flat_map(|(ends, _)| ends) {
            parts.insert(*part);
            if let Some(all) = self.of_part.get_mut(part) {
                all.remove(&id);
                if all.is_empty() {
                    self.of_part.remove(part);
                }
            }
        }
        self.ties.remove(&id);
        if let Some(now) = now {
            for part in now.0 {
                parts.insert(part);
                self.of_part.entry(part).or_default().insert(id);
            }
            self.ties.insert(id, now);
        }
    }

    /// Lets go of the cluster a part was of and gives its parts.
    fn dissolve(&mut self, part: InstanceId) -> Vec<InstanceId> {
        let cluster = (self.of.get(&part)).and_then(|first| self.clusters.remove(first));
        let parts = cluster.map(|cluster| cluster.parts).unwrap_or_default();
        for part in &parts {
            self.of.remove(part);
        }
        self.revision += u64::from(!parts.is_empty());
        parts
    }

    /// Sorts parts again, with all they were connected to and are now.
    fn sort_again(&mut self, model: &DataModel, mut parts: BTreeSet<InstanceId>) {
        let mut met = HashSet::new();
        while let Some(first) = parts.pop_first() {
            let mut together = Vec::new();
            let mut todo = vec![first];
            while let Some(part) = todo.pop() {
                if !met.insert(part) {
                    continue;
                }
                // What was with it may be so no longer.
                parts.extend(self.dissolve(part));
                if !is_part(model, part) || !is_inside(model, part) {
                    continue;
                }
                together.push(part);
                for tie in self.of_part.get(&part).into_iter().flatten() {
                    if let Some((ends, _)) = self.ties.get(tie) {
                        todo.extend(ends.iter().filter(|end| !met.contains(end)));
                    }
                }
            }
            let loose = |part: &InstanceId| !model.read(*part).flag("Anchored", false);
            if !together.iter().any(loose) {
                continue;
            }
            together.sort_unstable();
            let joints: BTreeSet<&InstanceId> = (together.iter())
                .filter_map(|part| self.of_part.get(part))
                .flatten()
                .collect();
            let ties: Vec<Tie> = joints
                .into_iter()
                .filter_map(|joint| self.ties.get(joint).copied())
                .collect();
            let mut mechanisms = sort(model, &together, &ties);
            mechanisms.retain(|one| !one.anchored || one.assemblies.iter().flatten().any(loose));
            for part in &together {
                self.of.insert(*part, together[0]);
            }
            let cluster = Cluster {
                parts: together,
                mechanisms,
            };
            self.clusters.insert(cluster.parts[0], cluster);
            self.revision += 1;
        }
    }
}

/// Whether a part is in a model that has a `Humanoid`.
fn is_of_character(model: &DataModel, part: InstanceId) -> bool {
    let mut at = part;
    while let Ok(Some(parent)) = model.parent(at) {
        if matches!(
            model.find_first_child_of_class(parent, HUMANOID),
            Ok(Some(_))
        ) {
            return true;
        }
        at = parent;
    }
    false
}

/// Whether an instance is under `Workspace`.
fn is_inside(model: &DataModel, id: InstanceId) -> bool {
    (model.service("Workspace")).is_some_and(|top| model.is_descendant_of(id, top) == Ok(true))
}
