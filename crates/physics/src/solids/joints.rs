//! What holds which parts together, for whoever asks which parts move as one.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::mechanism::{link, Link, PARTS_ONLY};
use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, InstanceId};

use super::Solids;
use crate::assembly::{self, Assembly, Weld};

/// One joint or constraint that works.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Joint {
    pub(crate) id: InstanceId,
    /// The two parts; `None` for the world.
    pub(crate) parts: [Option<InstanceId>; 2],
    /// Whether it holds them as one.
    pub(crate) rigid: bool,
    /// Whether it only lets the two pass through each other.
    pub(crate) parts_only: bool,
}

/// Every joint and constraint that works between parts of the world. One that changed is
/// read again by itself, and what it joined and joins is worked out again, however many
/// others there are.
#[derive(Debug, Default)]
pub(crate) struct Joints {
    all: BTreeMap<InstanceId, Joint>,
    of: BTreeMap<InstanceId, BTreeSet<InstanceId>>,
    /// For each part something is rigidly joined to, the first part of the lot.
    lots: BTreeMap<InstanceId, InstanceId>,
    /// The lots with an anchored part.
    held: BTreeSet<InstanceId>,
    /// The parts and attachments that a joint in the world names, whether or not it works,
    /// and the joints that name each.
    named: BTreeMap<InstanceId, BTreeSet<InstanceId>>,
    /// What each of those joints names.
    names: BTreeMap<InstanceId, Vec<InstanceId>>,
    /// The joints to read again.
    touched: BTreeSet<InstanceId>,
    /// The parts that may be joined to others than they were, or be another's to lead.
    loose: BTreeSet<InstanceId>,
    /// The assemblies of the lots asked about, by the part that stands for each.
    trees: BTreeMap<InstanceId, Rc<Lot>>,
    /// The parts of characters those were made with.
    leads: BTreeSet<InstanceId>,
}

/// The assemblies that the parts of a lot make.
#[derive(Debug)]
struct Lot {
    assemblies: Vec<Rc<Together>>,
    /// What holds what in them, one after another.
    tree: Vec<Held>,
}

/// A part of an assembly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub part: InstanceId,
    /// Where in the list the part that holds it is; none for the root of the assembly.
    pub by: Option<usize>,
}

impl Joints {
    /// Notes that a property of an instance changed, or with `None` that it came, went or
    /// is under something else.
    pub(super) fn changed(&mut self, model: &DataModel, id: InstanceId, property: Option<&str>) {
        // Where a joint holds its parts is not what it holds.
        const FROM_STEP_TO_STEP: [&str; 6] = [
            "Transform",
            "CurrentAngle",
            "ReplicateCurrentAngle",
            "C0",
            "C1",
            "CFrame",
        ];
        // What says which part leads the others.
        const OF_PARTS: [&str; 4] = ["Anchored", "Massless", "RootPriority", "Size"];
        if let Some(property) = property {
            if self.of.contains_key(&id) {
                if OF_PARTS.contains(&property) {
                    self.loose.insert(id);
                }
            } else if !FROM_STEP_TO_STEP.contains(&property) && is_joint(model, id) {
                self.touched.insert(id);
            }
            return;
        }
        if self.names.contains_key(&id) || is_joint(model, id) {
            self.touched.insert(id);
        }
        if let Some(joints) = self.named.get(&id) {
            self.touched.extend(joints);
        }
    }

    /// Forgets every joint and reads them all.
    pub(super) fn read_all(&mut self, model: &DataModel, world: Option<InstanceId>) {
        *self = Joints::default();
        let classes = model.class_db();
        for class in classes.classes() {
            if is_joint_class(model, class.name()) {
                self.touched.extend(model.instances_of(class.name()));
            }
        }
        self.read(model, world);
    }

    /// How many are to be read again.
    pub(super) fn unread(&self) -> usize {
        self.touched.len()
    }

    /// Reads the joints that changed.
    pub(super) fn read(&mut self, model: &DataModel, world: Option<InstanceId>) {
        for id in std::mem::take(&mut self.touched) {
            self.read_one(model, world, id);
        }
        while let Some(part) = self.loose.pop_first() {
            let lot = self.joined(part);
            let mut first = part;
            for one in &lot {
                self.loose.remove(one);
                first = first.min(*one);
                if let Some(old) = self.lots.remove(one) {
                    self.held.remove(&old);
                    self.trees.remove(&old);
                }
            }
            if !self.of.contains_key(&part) {
                continue;
            }
            let anchored = |one: &InstanceId| model.read(*one).flag("Anchored", false);
            if lot.iter().any(anchored) {
                self.held.insert(first);
            }
            self.lots.extend(lot.into_iter().map(|one| (one, first)));
        }
    }

    fn read_one(&mut self, model: &DataModel, world: Option<InstanceId>, id: InstanceId) {
        let (names, now) = joint(model, world, id);
        // Most of what is written to one, as a force at every step, says nothing of what it
        // joins.
        if self.names.get(&id) == names.as_ref() && self.all.get(&id) == now.as_ref() {
            return;
        }
        for name in self.names.remove(&id).into_iter().flatten() {
            if let Some(joints) = self.named.get_mut(&name) {
                joints.remove(&id);
                if joints.is_empty() {
                    self.named.remove(&name);
                }
            }
        }
        if let Some(old) = self.all.remove(&id) {
            for part in old.parts.into_iter().flatten() {
                self.loose.insert(part);
                if let Some(joints) = self.of.get_mut(&part) {
                    joints.remove(&id);
                    if joints.is_empty() {
                        self.of.remove(&part);
                    }
                }
            }
        }
        if let Some(names) = names {
            for name in &names {
                self.named.entry(*name).or_default().insert(id);
            }
            self.names.insert(id, names);
        }
        if let Some(joint) = now {
            for part in joint.parts.into_iter().flatten() {
                self.of.entry(part).or_default().insert(id);
                self.loose.insert(part);
            }
            self.all.insert(id, joint);
        }
    }

    pub(super) fn forget_trees(&mut self) {
        self.trees.clear();
    }

    /// One part that stands for all those rigidly joined to a part: the same for two
    /// that move as one.
    pub(crate) fn lot(&self, part: InstanceId) -> InstanceId {
        self.lots.get(&part).copied().unwrap_or(part)
    }

    /// Whether something anchored is rigidly joined to a part.
    pub(crate) fn is_held(&self, part: InstanceId) -> bool {
        self.held.contains(&self.lot(part))
    }

    /// The joints of a part.
    pub(crate) fn of(&self, part: InstanceId) -> impl Iterator<Item = &Joint> {
        let joints = self.of.get(&part).into_iter().flatten();
        joints.filter_map(|id| self.all.get(id))
    }

    /// The parts rigidly joined to a part, straight or through others, and it itself,
    /// nearest first.
    pub(crate) fn joined(&self, part: InstanceId) -> Vec<InstanceId> {
        let mut found = vec![part];
        let mut seen = BTreeSet::from([part]);
        let mut next = 0;
        while let Some(from) = found.get(next).copied() {
            next += 1;
            for to in self.neighbours(from) {
                if seen.insert(to) {
                    found.push(to);
                }
            }
        }
        found
    }

    /// The parts rigidly joined straight to a part.
    pub(crate) fn neighbours(&self, part: InstanceId) -> impl Iterator<Item = InstanceId> + '_ {
        self.of(part)
            .filter(|joint| joint.rigid)
            .flat_map(|joint| joint.parts)
            .flatten()
            .filter(move |other| *other != part)
    }
}

/// What a joint in the world names, and the joint itself if it works.
fn joint(
    model: &DataModel,
    world: Option<InstanceId>,
    id: InstanceId,
) -> (Option<Vec<InstanceId>>, Option<Joint>) {
    let inside = |id: InstanceId| world.is_some() && super::world_of(model, id) == world;
    if !model.contains(id) || !inside(id) {
        return (None, None);
    }
    let read = model.read(id);
    let link = link(model, id);
    // An attachment that comes into a part, or a part into the world, may have it work.
    let mut names: Vec<InstanceId> = ["Part0", "Part1", "Attachment0", "Attachment1"]
        .into_iter()
        .filter_map(|name| read.instance(name))
        .chain(link.iter().flat_map(|link| link.parts).flatten())
        .collect();
    names.sort();
    names.dedup();
    let works = |link: &Link| link.parts.iter().flatten().all(|part| inside(*part));
    let joint = link.filter(works).map(|Link { parts, rigid }| Joint {
        id,
        parts,
        rigid,
        parts_only: model.is_a(id, PARTS_ONLY) == Ok(true),
    });
    (Some(names), joint)
}

fn is_joint(model: &DataModel, id: InstanceId) -> bool {
    model
        .class_name(id)
        .is_ok_and(|class| is_joint_class(model, &class))
}

fn is_joint_class(model: &DataModel, class: &str) -> bool {
    let classes = model.class_db();
    [
        "JointInstance",
        "WeldConstraint",
        PARTS_ONLY,
        constraint::CLASS,
    ]
    .iter()
    .any(|base| classes.is_a(class, base))
}

/// Parts that move as one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Together {
    pub(crate) root: InstanceId,
    pub(crate) members: Vec<InstanceId>,
}

impl Solids {
    /// The assembly a part is in: those rigidly joined to it, and which of them
    /// stands for all. An anchored part is of no other's assembly. A root part of
    /// `leads`, a character's, comes before every other part that is not anchored, but
    /// for the seat it sits in.
    pub(crate) fn assembly(
        &mut self,
        model: &DataModel,
        part: InstanceId,
        leads: &BTreeSet<InstanceId>,
    ) -> Option<Rc<Together>> {
        self.part(part)?;
        self.joints(model);
        if self.joints.neighbours(part).next().is_none() {
            return Some(Rc::new(Together {
                root: part,
                members: vec![part],
            }));
        }
        let lot = self.kept_lot(self.joints.lot(part), leads);
        let mut assemblies = lot.assemblies.iter();
        assemblies
            .find(|together| together.members.contains(&part))
            .cloned()
    }

    /// The assemblies that parts joined to each other make, each with its root first.
    fn groups(&self, joined: &[InstanceId], leads: &BTreeSet<InstanceId>) -> Vec<Assembly> {
        let mut parts = BTreeMap::new();
        let mut welds = Vec::new();
        let sits = joined
            .iter()
            .any(|id| self.part(*id).is_some_and(|part| part.seat));
        for id in joined {
            let Some(mut part) = self.part(*id).copied() else {
                continue;
            };
            if leads.contains(id) && !sits {
                part.massless = false;
                part.priority = i32::MAX;
            }
            parts.insert(*id, part);
            for other in self.joints.neighbours(*id) {
                welds.push(Weld {
                    parts: [*id, other],
                    offset: CFrame::IDENTITY,
                    motor: false,
                    local: false,
                });
            }
        }
        assembly::group(&parts, &welds)
    }

    /// See [`Physics::held`](crate::Physics::held).
    pub(crate) fn held(
        &mut self,
        model: &DataModel,
        moved: impl Iterator<Item = InstanceId>,
        leads: &BTreeSet<InstanceId>,
    ) -> Vec<Held> {
        self.joints(model);
        let mut all = Vec::new();
        let mut done = BTreeSet::new();
        for part in moved {
            if self.joints.neighbours(part).next().is_none() {
                all.push(Held { part, by: None });
                continue;
            }
            let lot = self.joints.lot(part);
            if !done.insert(lot) {
                continue;
            }
            let kept = self.kept_lot(lot, leads);
            let first = all.len();
            all.extend(kept.tree.iter().map(|held| Held {
                by: held.by.map(|by| by + first),
                ..*held
            }));
        }
        all
    }

    /// The part that stands for the assembly a part is in, as [`assembly`](Self::assembly)
    /// has it, from what is kept of the parts joined to it.
    pub(crate) fn root_of(
        &mut self,
        model: &DataModel,
        part: InstanceId,
        leads: &BTreeSet<InstanceId>,
    ) -> Option<InstanceId> {
        self.part(part)?;
        self.joints(model);
        if self.joints.neighbours(part).next().is_none() {
            return Some(part);
        }
        let lot = self.kept_lot(self.joints.lot(part), leads);
        let tree = &lot.tree;
        let mut held = tree.iter().find(|held| held.part == part)?;
        while let Some(by) = held.by {
            held = tree.get(by)?;
        }
        Some(held.part)
    }

    /// The assemblies of a lot, which stay as they are for as long as its joints, what
    /// says which part leads the others and `leads` do.
    fn kept_lot(&mut self, lot: InstanceId, leads: &BTreeSet<InstanceId>) -> Rc<Lot> {
        if self.joints.leads != *leads {
            self.joints.leads.clone_from(leads);
            self.joints.trees.clear();
        }
        if let Some(kept) = self.joints.trees.get(&lot) {
            return Rc::clone(kept);
        }
        let groups = self.groups(&self.joints.joined(lot), leads);
        let assemblies = groups.iter().map(|group| {
            let members: Vec<InstanceId> = group.members.iter().map(|(id, _)| *id).collect();
            let root = members[0];
            Rc::new(Together { root, members })
        });
        let kept = Rc::new(Lot {
            assemblies: assemblies.collect(),
            tree: self.tree(&groups),
        });
        self.joints.trees.insert(lot, Rc::clone(&kept));
        kept
    }

    /// What holds what in each of some assemblies.
    fn tree(&self, groups: &[Assembly]) -> Vec<Held> {
        let mut tree = Vec::new();
        for group in groups {
            let mut left: BTreeSet<InstanceId> = group.members.iter().map(|(id, _)| *id).collect();
            let root = group.members[0].0;
            left.remove(&root);
            let mut next = tree.len();
            tree.push(Held {
                part: root,
                by: None,
            });
            while let Some(from) = tree.get(next).map(|held: &Held| held.part) {
                for to in self.joints.neighbours(from) {
                    if left.remove(&to) {
                        tree.push(Held {
                            part: to,
                            by: Some(next),
                        });
                    }
                }
                next += 1;
            }
        }
        tree
    }
}
