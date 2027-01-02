//! The welds of a tree, kept from step to step: what changed is read again, and not every
//! weld there is.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, Follower, InstanceId, TreeChange};

use crate::assembly::Weld;
use crate::local::MadeHere;

/// The classes that hold one part to another as one.
const CLASSES: [&str; 10] = [
    "WeldConstraint",
    "Weld",
    "Snap",
    "ManualWeld",
    "Glue",
    "ManualGlue",
    "Motor",
    "Motor6D",
    "RigidConstraint",
    "AnimationConstraint",
];

/// The property of a `WeldConstraint`, of no concern to scripts, that says where it
/// holds its second part from its first. The side that simulates writes it, for one
/// that follows: there the parts of a character are not where they were when it took
/// hold.
pub(crate) const HELD_AT: &str = "CFrame0";

/// Reads the welds of a tree. A `WeldConstraint` holds its parts as they were when it
/// took hold, which is kept here for as long as it holds.
#[derive(Debug, Default)]
pub(crate) struct Welds {
    follower: Option<Follower>,
    all: BTreeMap<InstanceId, Weld>,
    /// Whether another side's simulation was followed when they were read.
    follows: bool,
    /// Says which welds only this side has: those no other side's word places.
    pub(crate) made_here: Option<MadeHere>,
    /// The welds that hold each part.
    by_part: BTreeMap<InstanceId, BTreeSet<InstanceId>>,
    /// The welds between attachments, by each whose place they go by; and those of each.
    of_seat: HashMap<InstanceId, BTreeSet<InstanceId>>,
    seats: HashMap<InstanceId, Vec<InstanceId>>,
    /// Each `WeldConstraint` that took hold since this was last emptied, with the
    /// offset it holds.
    pub(crate) took: Vec<(InstanceId, CFrame)>,
}

/// What became of the welds since they were last looked at.
#[derive(Debug, PartialEq)]
pub(crate) enum Changed {
    /// These hold the same parts elsewhere, and these parts were held by one that came or
    /// went, or are now.
    Some {
        turned: Vec<Weld>,
        parts: BTreeSet<InstanceId>,
    },
    /// All were read again.
    Anew,
}

fn two_parts(model: &DataModel, id: InstanceId) -> Option<[InstanceId; 2]> {
    let part = |name: &str| model.read(id).instance_of(name, "BasePart");
    let parts = [part("Part0")?, part("Part1")?];
    (parts[0] != parts[1]).then_some(parts)
}

fn cframe(model: &DataModel, id: InstanceId, name: &str) -> CFrame {
    model.read(id).cframe(name).unwrap_or(CFrame::IDENTITY)
}

fn is_weld(model: &DataModel, id: InstanceId) -> bool {
    model
        .class_name(id)
        .is_ok_and(|class| CLASSES.contains(&&*class))
}

fn is_seat(model: &DataModel, id: InstanceId) -> bool {
    let class = model.class_name(id);
    class.is_ok_and(|class| &*class == constraint::ATTACHMENT || &*class == "Bone")
}

impl Welds {
    /// The enabled welds under `Workspace`.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Weld> {
        self.all.values()
    }

    /// Whether a weld holds the part.
    pub(crate) fn holds(&self, part: InstanceId) -> bool {
        self.by_part.contains_key(&part)
    }

    fn of_part(&self, part: InstanceId) -> impl Iterator<Item = InstanceId> + '_ {
        self.by_part.get(&part).into_iter().flatten().copied()
    }

    /// The parts that welds connect to any of these, straight or through others, with
    /// these; and those welds, in order.
    pub(crate) fn around(&self, parts: BTreeSet<InstanceId>) -> (BTreeSet<InstanceId>, Vec<Weld>) {
        let mut todo: Vec<InstanceId> = parts.iter().copied().collect();
        let mut met = parts;
        let mut welds = BTreeSet::new();
        while let Some(part) = todo.pop() {
            for id in self.of_part(part) {
                if welds.insert(id) {
                    let ends = self.all.get(&id).map(|weld| weld.parts);
                    todo.extend(ends.into_iter().flatten().filter(|end| met.insert(*end)));
                }
            }
        }
        let welds = welds.iter().filter_map(|id| self.all.get(id).copied());
        (met, welds.collect())
    }

    /// Takes what a weld holds now, and tells what it held.
    fn put(&mut self, id: InstanceId, now: Option<Weld>) -> Option<Weld> {
        let last = match now {
            Some(now) => self.all.insert(id, now),
            None => self.all.remove(&id),
        };
        for part in last.iter().flat_map(|last| last.parts) {
            if let Some(welds) = self.by_part.get_mut(&part) {
                welds.remove(&id);
                if welds.is_empty() {
                    self.by_part.remove(&part);
                }
            }
        }
        for part in now.iter().flat_map(|now| now.parts) {
            self.by_part.entry(part).or_default().insert(id);
        }
        last
    }

    /// Whether where the weld took hold has been written to the tree.
    fn told(&self, id: InstanceId) -> bool {
        self.took.iter().all(|(weld, _)| *weld != id)
    }

    /// Brings the welds up to date with the tree. One that `follows` another side's
    /// simulation holds a `WeldConstraint`'s parts where that side said. One that holds a
    /// part of `reseated`, which was moved in its body, takes hold anew.
    pub(crate) fn refresh(
        &mut self,
        model: &DataModel,
        workspace: InstanceId,
        follows: bool,
        reseated: &BTreeSet<InstanceId>,
    ) -> Changed {
        let changes = match self.follower {
            Some(follower) if !model.has_changes_for(follower) => Some(Vec::new()),
            Some(follower) => model.changes_for(follower),
            None => {
                self.follower = Some(model.follow());
                None
            }
        };
        let same_side = std::mem::replace(&mut self.follows, follows) == follows;
        let Some(changes) = changes.filter(|_| same_side) else {
            return self.read_all(model, workspace, reseated);
        };
        let mut dirty = self.dirty(model, changes);
        dirty.extend(reseated.iter().flat_map(|part| self.of_part(*part)));
        let mut turned = Vec::new();
        let mut parts = BTreeSet::new();
        for id in dirty {
            let inside = model.is_descendant_of(id, workspace) == Ok(true);
            self.note_seats(model, id);
            let now = if inside {
                self.read(model, id, reseated)
            } else {
                None
            };
            if self.all.get(&id) == now.as_ref() {
                continue;
            }
            let last = self.put(id, now);
            match (last, now) {
                (Some(last), Some(now)) if last.parts == now.parts => turned.push(now),
                _ => parts.extend([last, now].into_iter().flatten().flat_map(|one| one.parts)),
            }
        }
        Changed::Some { turned, parts }
    }

    /// The welds that changes may be of.
    fn dirty(&self, model: &DataModel, changes: Vec<TreeChange>) -> BTreeSet<InstanceId> {
        let mut dirty = BTreeSet::new();
        let seated = |id: &InstanceId| self.of_seat.get(id).into_iter().flatten().copied();
        for change in changes {
            match change {
                TreeChange::Property { id, .. } => {
                    dirty.extend(seated(&id));
                    if is_weld(model, id) {
                        dirty.insert(id);
                    }
                }
                TreeChange::Parent { id, .. } => {
                    dirty.extend(self.of_part(id).filter(|_| !model.contains(id)));
                    let below = model.descendants(id).unwrap_or_default();
                    for id in std::iter::once(id).chain(below) {
                        dirty.extend(seated(&id));
                        if self.all.contains_key(&id) || is_weld(model, id) {
                            dirty.insert(id);
                        }
                    }
                }
            }
        }
        dirty
    }

    fn read_all(
        &mut self,
        model: &DataModel,
        workspace: InstanceId,
        reseated: &BTreeSet<InstanceId>,
    ) -> Changed {
        let mut all = BTreeMap::new();
        self.of_seat.clear();
        self.seats.clear();
        for id in CLASSES
            .iter()
            .flat_map(|class| model.instances_of(class))
            .filter(|id| model.is_descendant_of(*id, workspace) == Ok(true))
        {
            self.note_seats(model, id);
            if let Some(weld) = self.read(model, id, reseated) {
                all.insert(id, weld);
            }
        }
        self.by_part.clear();
        for (id, weld) in &all {
            for part in weld.parts {
                self.by_part.entry(part).or_default().insert(*id);
            }
        }
        self.all = all;
        Changed::Anew
    }

    /// Notes which attachments say where a weld between two is: its own, and those they
    /// are in.
    fn note_seats(&mut self, model: &DataModel, id: InstanceId) {
        for seat in self.seats.remove(&id).unwrap_or_default() {
            if let Some(all) = self.of_seat.get_mut(&seat) {
                all.remove(&id);
                if all.is_empty() {
                    self.of_seat.remove(&seat);
                }
            }
        }
        if model.is_a(id, constraint::CLASS) != Ok(true) {
            return;
        }
        let mut seats = Vec::new();
        for name in ["Attachment0", "Attachment1"] {
            let mut at = model.read(id).instance(name);
            while let Some(seat) = at.filter(|at| is_seat(model, *at)) {
                seats.push(seat);
                at = model.parent(seat).ok().flatten();
            }
        }
        for seat in &seats {
            self.of_seat.entry(*seat).or_default().insert(id);
        }
        if !seats.is_empty() {
            self.seats.insert(id, seats);
        }
    }

    /// What an instance under `Workspace` holds, if it is a weld that works.
    fn read(
        &mut self,
        model: &DataModel,
        id: InstanceId,
        reseated: &BTreeSet<InstanceId>,
    ) -> Option<Weld> {
        let class = model.class_name(id).ok()?;
        let kind = &*class;
        if !model.read(id).flag("Enabled", true) {
            return None;
        }
        // What holds a character in a seat holds the character, not the seat.
        let named = |name: &str| model.name(id).is_ok_and(|own| *own == *name);
        if kind == "Weld" && named(placewright_core::humanoid::SEAT_WELD) {
            return None;
        }
        let local = self.made_here.is_some_and(|made_here| made_here(model, id));
        match kind {
            "WeldConstraint" => {
                let parts = two_parts(model, id)?;
                // What the tree says is followed on the simulating side too once it
                // holds the weld: scaling a model scales where its welds hold.
                let last = self.all.get(&id).filter(|weld| {
                    weld.parts == parts && !parts.iter().any(|part| reseated.contains(part))
                });
                let follows = self.follows && !local;
                let told = (follows || last.is_some() && self.told(id))
                    .then(|| model.read(id).cframe(HELD_AT))
                    .flatten();
                let offset = told.or(last.map(|last| last.offset)).unwrap_or_else(|| {
                    let offset = cframe(model, parts[0], "CFrame")
                        .inverse()
                        .times(&cframe(model, parts[1], "CFrame"));
                    if !follows {
                        self.took.push((id, offset));
                    }
                    offset
                });
                Some(Weld {
                    parts,
                    offset,
                    motor: false,
                    local,
                })
            }
            "RigidConstraint" | "AnimationConstraint" => {
                let animated = kind == "AnimationConstraint";
                if animated && !model.read(id).flag("IsKinematic", false) {
                    return None;
                }
                let seats = constraint::attachments(model, id)
                    .map(|both| both.map(|one| constraint::seat(model, one)));
                let Some([Some((Some(one), first)), Some((Some(two), second))]) = seats else {
                    return None;
                };
                if one == two {
                    return None;
                }
                let first = if animated {
                    first.times(&cframe(model, id, "Transform"))
                } else {
                    first
                };
                Some(Weld {
                    parts: [one, two],
                    offset: first.times(&second.inverse()),
                    motor: false,
                    local,
                })
            }
            _ => {
                let parts = two_parts(model, id)?;
                let turned = match kind {
                    "Motor6D" => cframe(model, id, "Transform"),
                    "Motor" => crate::movers::turned(model, id),
                    _ => CFrame::IDENTITY,
                };
                let first = cframe(model, id, "C0").times(&turned);
                Some(Weld {
                    parts,
                    offset: first.times(&cframe(model, id, "C1").inverse()),
                    motor: kind == "Motor6D",
                    local,
                })
            }
        }
    }
}
