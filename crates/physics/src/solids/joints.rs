//! What holds which parts together, for whoever asks which parts move as one.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, InstanceId};

use super::Solids;
use crate::assembly::{self, Weld};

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
        let Some(workspace) = workspace else {
            return;
        };
        let inside = |id: InstanceId| model.is_descendant_of(id, workspace) == Ok(true);
        for class in &self.classes {
            for id in model.instances_of(class) {
                let Some(parts) = parts_of(model, id) else {
                    continue;
                };
                let works = model.read(id).flag("Enabled", true)
                    && inside(id)
                    && parts.iter().flatten().all(|part| inside(*part));
                if !works {
                    continue;
                }
                let at = self.all.len();
                for part in parts.iter().flatten() {
                    self.of.entry(*part).or_default().push(at);
                }
                let rigid = RIGID.contains(&&**class)
                    && (&**class != "AnimationConstraint"
                        || model.read(id).flag("IsKinematic", false));
                self.all.push(Joint {
                    id,
                    parts,
                    rigid,
                    parts_only: &**class == "NoCollisionConstraint",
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
        "NoCollisionConstraint",
        constraint::CLASS,
    ]
    .iter()
    .any(|base| classes.is_a(class, base))
}

/// The parts a joint or a constraint is between: its `Part0` and `Part1`, or what its
/// attachments are in. `None` for one that names fewer than it needs, or one twice.
fn parts_of(model: &DataModel, id: InstanceId) -> Option<[Option<InstanceId>; 2]> {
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
        let part = |name: &str| read.instance_of(name, super::PART_CLASS);
        [Some(part("Part0")?), Some(part("Part1")?)]
    };
    (parts[0] != parts[1]).then_some(parts)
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
    /// `leads`, a character's, comes before every other part that is not anchored.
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
        let mut parts = BTreeMap::new();
        let mut welds = Vec::new();
        for id in &joined {
            let Some(mut part) = self.part(*id).copied() else {
                continue;
            };
            if leads.contains(id) {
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
        let groups = assembly::group(&parts, &welds);
        groups.into_iter().find_map(|group| {
            let members: Vec<InstanceId> = group.members.iter().map(|(id, _)| *id).collect();
            members.contains(&part).then(|| Together {
                root: members[0],
                members,
            })
        })
    }
}
