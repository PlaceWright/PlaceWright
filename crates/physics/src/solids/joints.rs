//! What holds which parts together, for whoever asks which parts move as one.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::mechanism::{link, Link, PARTS_ONLY};
use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, InstanceId};

use super::Solids;
use crate::assembly::{self, Assembly, Weld};

/// One joint or constraint that works.
#[derive(Clone, Debug)]
pub(crate) struct Joint {
    pub(crate) id: InstanceId,
    /// The two parts; `None` for the world.
    pub(crate) parts: [Option<InstanceId>; 2],
    /// Whether it holds them as one.
    pub(crate) rigid: bool,
    /// Whether it only lets the two pass through each other.
    pub(crate) parts_only: bool,
}

/// Every joint and constraint that works between parts under `Workspace`.
#[derive(Debug, Default)]
pub(crate) struct Joints {
    all: Vec<Joint>,
    of: BTreeMap<InstanceId, Vec<usize>>,
    /// For each part something is rigidly joined to, the first part of the lot.
    lots: BTreeMap<InstanceId, InstanceId>,
    /// The lots with an anchored part.
    held: BTreeSet<InstanceId>,
    /// The classes there are of them, once looked up.
    classes: Vec<Rc<str>>,
    /// What holds what in the lots asked about, by the part that stands for each.
    trees: BTreeMap<InstanceId, Rc<[Held]>>,
}

/// A part of an assembly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub part: InstanceId,
    /// Where in the list the part that holds it is; none for the root of the assembly.
    pub by: Option<usize>,
}

impl Joints {
    /// Whether the instance is a joint or a constraint, or what one is fixed to.
    pub(super) fn is_one(&self, model: &DataModel, id: InstanceId) -> bool {
        let Ok(class) = model.class_name(id) else {
            return false;
        };
        &*class == constraint::ATTACHMENT
            || &*class == "Bone"
            || if self.classes.is_empty() {
                is_joint_class(model, &class)
            } else {
                self.classes.contains(&class)
            }
    }

    pub(super) fn any(&self) -> bool {
        !self.all.is_empty()
    }

    pub(super) fn read(&mut self, model: &DataModel, workspace: Option<InstanceId>) {
        if self.classes.is_empty() {
            let classes = model.class_db();
            self.classes = classes
                .classes()
                .map(|class| Rc::clone(class.name()))
                .filter(|class| is_joint_class(model, class))
                .collect();
            self.classes.sort();
        }
        self.all.clear();
        self.of.clear();
        self.lots.clear();
        self.held.clear();
        self.trees.clear();
        let Some(workspace) = workspace else {
            return;
        };
        let inside = |id: InstanceId| super::world_of(model, id) == Some(workspace);
        for class in &self.classes {
            for id in model.instances_of(class) {
                let Some(Link { parts, rigid }) = link(model, id) else {
                    continue;
                };
                let works = inside(id) && parts.iter().flatten().all(|part| inside(*part));
                if !works {
                    continue;
                }
                let at = self.all.len();
                for part in parts.iter().flatten() {
                    self.of.entry(*part).or_default().push(at);
                }
                self.all.push(Joint {
                    id,
                    parts,
                    rigid,
                    parts_only: &**class == PARTS_ONLY,
                });
            }
        }
        for part in self.of.keys().copied().collect::<Vec<_>>() {
            if !self.lots.contains_key(&part) {
                for one in self.joined(part) {
                    if model.read(one).flag("Anchored", false) {
                        self.held.insert(part);
                    }
                    self.lots.insert(one, part);
                }
            }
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
        let at = self.of.get(&part).map(Vec::as_slice).unwrap_or_default();
        at.iter().map(|at| &self.all[*at])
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
    ) -> Option<Together> {
        self.part(part)?;
        let joined = self.joints(model).joined(part);
        if joined.len() == 1 {
            return Some(Together {
                root: part,
                members: joined,
            });
        }
        let groups = self.groups(&joined, leads);
        groups.into_iter().find_map(|group| {
            let members: Vec<InstanceId> = group.members.iter().map(|(id, _)| *id).collect();
            members.contains(&part).then(|| Together {
                root: members[0],
                members,
            })
        })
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
            let tree = match self.joints.trees.get(&lot) {
                Some(tree) => Rc::clone(tree),
                None => {
                    let tree: Rc<[Held]> = self.tree(lot, leads).into();
                    self.joints.trees.insert(lot, Rc::clone(&tree));
                    tree
                }
            };
            let first = all.len();
            all.extend(tree.iter().map(|held| Held {
                by: held.by.map(|by| by + first),
                ..*held
            }));
        }
        all
    }

    /// What holds what among the parts joined to one.
    fn tree(&self, part: InstanceId, leads: &BTreeSet<InstanceId>) -> Vec<Held> {
        let mut tree = Vec::new();
        for group in self.groups(&self.joints.joined(part), leads) {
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
