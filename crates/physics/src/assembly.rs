//! Which parts are welded into one body, and where each is in it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use placewright_core::constraint;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use crate::world::{BoxDesc, Motion};

/// A part as the tree has it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Part {
    pub(crate) desc: BoxDesc,
    pub(crate) massless: bool,
    pub(crate) priority: i32,
    /// Whether it is a seat, which stands for an assembly before a larger part.
    pub(crate) seat: bool,
    /// Whether queries see it while it does not collide.
    pub(crate) queries: bool,
    /// Whether touches of it are told.
    pub(crate) touches: bool,
    /// Whether it names a collision group other than the usual.
    pub(crate) grouped: bool,
    /// Whether `MaterialService` may have a say in what it is made of.
    pub(crate) varied: bool,
    /// Whether it is made from a mesh.
    pub(crate) meshed: bool,
    /// For an anchored one, how its surface moves: along, and about its centre.
    pub(crate) belt: [[f32; 3]; 2],
}

/// One weld: the second part is where the first's frame times `offset` says.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Weld {
    pub(crate) parts: [InstanceId; 2],
    pub(crate) offset: CFrame,
    /// Whether a motor holds the second part, which its owner turns and places.
    pub(crate) motor: bool,
}

/// Parts that move as one: the root, and each other part with where it is from it.
#[derive(Clone, Debug)]
pub(crate) struct Assembly {
    pub(crate) members: Vec<(InstanceId, CFrame)>,
}

/// Reads the welds of a tree. A `WeldConstraint` holds its parts as they were when it
/// took hold, which is kept here for as long as it holds.
#[derive(Debug, Default)]
pub(crate) struct Welds {
    held: BTreeMap<InstanceId, Weld>,
    /// Each `WeldConstraint` that took hold since this was last emptied, with the
    /// offset it holds.
    pub(crate) took: Vec<(InstanceId, CFrame)>,
}

/// The property of a `WeldConstraint`, of no concern to scripts, that says where it
/// holds its second part from its first. The side that simulates writes it, for one
/// that follows: there the parts of a character are not where they were when it took
/// hold.
pub(crate) const HELD_AT: &str = "CFrame0";

fn two_parts(model: &DataModel, id: InstanceId) -> Option<[InstanceId; 2]> {
    let part = |name: &str| model.read(id).instance_of(name, "BasePart");
    let parts = [part("Part0")?, part("Part1")?];
    (parts[0] != parts[1]).then_some(parts)
}

fn cframe(model: &DataModel, id: InstanceId, name: &str) -> CFrame {
    model.read(id).cframe(name).unwrap_or(CFrame::IDENTITY)
}

impl Welds {
    /// Whether where the weld took hold has been written to the tree.
    fn told(&self, id: InstanceId) -> bool {
        self.took.iter().all(|(weld, _)| *weld != id)
    }

    /// The enabled welds among those instances, in their order. One that `follows`
    /// another side's simulation holds a `WeldConstraint`'s parts where that side said.
    /// One that holds a part of `reseated`, which was moved in its body, takes hold anew.
    pub(crate) fn read(
        &mut self,
        model: &DataModel,
        all: &[InstanceId],
        follows: bool,
        reseated: &BTreeSet<InstanceId>,
    ) -> Vec<Weld> {
        let mut welds = Vec::new();
        let mut held = BTreeMap::new();
        for id in all {
            let Ok(class) = model.class_name(*id) else {
                continue;
            };
            let kind = match &*class {
                "WeldConstraint"
                | "Weld"
                | "Snap"
                | "ManualWeld"
                | "Glue"
                | "ManualGlue"
                | "Motor"
                | "Motor6D"
                | "RigidConstraint"
                | "AnimationConstraint" => &*class,
                _ => continue,
            };
            if !model.read(*id).flag("Enabled", true) {
                continue;
            }
            // What holds a character in a seat holds the character, not the seat.
            let named = |name: &str| model.name(*id).is_ok_and(|own| *own == *name);
            if kind == "Weld" && named(placewright_core::humanoid::SEAT_WELD) {
                continue;
            }
            let weld = match kind {
                "WeldConstraint" => {
                    let Some(parts) = two_parts(model, *id) else {
                        continue;
                    };
                    // What the tree says is followed on the simulating side too once it
                    // holds the weld: scaling a model scales where its welds hold.
                    let last = self.held.get(id).filter(|weld| {
                        weld.parts == parts && !parts.iter().any(|part| reseated.contains(part))
                    });
                    let told = (follows || last.is_some() && self.told(*id))
                        .then(|| model.read(*id).cframe(HELD_AT))
                        .flatten();
                    let told = told.map(|offset| Weld {
                        parts,
                        offset,
                        motor: false,
                    });
                    let weld = told.or(last.copied()).unwrap_or_else(|| {
                        let offset = cframe(model, parts[0], "CFrame")
                            .inverse()
                            .times(&cframe(model, parts[1], "CFrame"));
                        if !follows {
                            self.took.push((*id, offset));
                        }
                        Weld {
                            parts,
                            offset,
                            motor: false,
                        }
                    });
                    held.insert(*id, weld);
                    weld
                }
                "RigidConstraint" | "AnimationConstraint" => {
                    let animated = kind == "AnimationConstraint";
                    if animated && !model.read(*id).flag("IsKinematic", false) {
                        continue;
                    }
                    let seats = constraint::attachments(model, *id)
                        .map(|both| both.map(|one| constraint::seat(model, one)));
                    let Some([Some((Some(one), first)), Some((Some(two), second))]) = seats else {
                        continue;
                    };
                    if one == two {
                        continue;
                    }
                    let first = if animated {
                        first.times(&cframe(model, *id, "Transform"))
                    } else {
                        first
                    };
                    Weld {
                        parts: [one, two],
                        offset: first.times(&second.inverse()),
                        motor: false,
                    }
                }
                _ => {
                    let Some(parts) = two_parts(model, *id) else {
                        continue;
                    };
                    let turned = match kind {
                        "Motor6D" => cframe(model, *id, "Transform"),
                        "Motor" => crate::movers::turned(model, *id),
                        _ => CFrame::IDENTITY,
                    };
                    let first = cframe(model, *id, "C0").times(&turned);
                    Weld {
                        parts,
                        offset: first.times(&cframe(model, *id, "C1").inverse()),
                        motor: kind == "Motor6D",
                    }
                }
            };
            welds.push(weld);
        }
        self.held = held;
        welds
    }
}

/// The parts motors hold to a character, straight or through others: whoever poses it
/// places them.
pub(crate) fn limbs(claimed: &BTreeSet<InstanceId>, welds: &[Weld]) -> BTreeSet<InstanceId> {
    if claimed.is_empty() || !welds.iter().any(|weld| weld.motor) {
        return BTreeSet::new();
    }
    let reached = followers(claimed, &BTreeSet::new(), welds);
    let reached: BTreeSet<InstanceId> = reached.into_iter().map(|(_, part, _)| part).collect();
    let motors = welds.iter().filter(|weld| weld.motor);
    motors
        .map(|weld| weld.parts[1])
        .filter(|part| claimed.contains(part) || reached.contains(part))
        .collect()
}

/// The parts welds hold, straight or through others, to one of `leaders`, which
/// something else moves, with the part each hangs from and where it is from that.
/// The order is one they can be placed in. A part of `idle` leads only if no leader
/// is welded to it.
pub(crate) fn followers(
    leaders: &BTreeSet<InstanceId>,
    idle: &BTreeSet<InstanceId>,
    welds: &[Weld],
) -> Vec<(InstanceId, InstanceId, CFrame)> {
    let mut found = Vec::new();
    let mut reached = BTreeSet::new();
    let touching = by_part(welds);
    for leaders in [leaders, idle] {
        let mut todo: VecDeque<InstanceId> = leaders
            .iter()
            .filter(|leader| touching.contains_key(leader) && !reached.contains(*leader))
            .copied()
            .collect();
        reached.extend(&todo);
        while let Some(from) = todo.pop_front() {
            for (to, offset) in touching.get(&from).map(Vec::as_slice).unwrap_or_default() {
                if reached.insert(*to) {
                    found.push((from, *to, *offset));
                    todo.push_back(*to);
                }
            }
        }
    }
    found
}

/// The parts each part is welded to, with where they are from it.
fn by_part(welds: &[Weld]) -> BTreeMap<InstanceId, Vec<(InstanceId, CFrame)>> {
    let mut touching: BTreeMap<InstanceId, Vec<(InstanceId, CFrame)>> = BTreeMap::new();
    for Weld {
        parts: [one, two],
        offset,
        ..
    } in welds
    {
        touching.entry(*one).or_default().push((*two, *offset));
        touching
            .entry(*two)
            .or_default()
            .push((*one, offset.inverse()));
    }
    touching
}

/// Groups welded parts. An anchored part is always a root, so two of them are never of
/// one assembly and what is welded to both goes with the nearer. Otherwise the root is
/// a part with mass before one without, then the one of the highest `RootPriority`,
/// then a seat, then the largest. A part welded to nothing is in no group.
pub(crate) fn group(parts: &BTreeMap<InstanceId, Part>, welds: &[Weld]) -> Vec<Assembly> {
    let mut touching = by_part(welds);
    touching.retain(|part, _| parts.contains_key(part));
    let mut order: Vec<InstanceId> = touching.keys().copied().collect();
    let rank = |id: &InstanceId| {
        let part = &parts[id];
        let size = part.desc.size;
        (
            part.desc.motion != Motion::Fixed,
            part.massless,
            std::cmp::Reverse(part.priority),
            !part.seat,
            std::cmp::Reverse((size[0] * size[1] * size[2] * 1000.0) as i64),
        )
    };
    order.sort_by_key(rank);
    let mut reached: BTreeSet<InstanceId> = BTreeSet::new();
    let mut groups = Vec::new();
    // Every anchored part spreads at once; then each root that is left on its own.
    let anchored = order
        .iter()
        .take_while(|id| parts[id].desc.motion == Motion::Fixed)
        .count();
    let (fixed, loose) = order.split_at(anchored);
    let mut spread = |roots: &[InstanceId]| {
        let mut todo = VecDeque::new();
        for root in roots {
            if reached.insert(*root) {
                todo.push_back((groups.len(), *root, CFrame::IDENTITY));
                groups.push(Assembly {
                    members: vec![(*root, CFrame::IDENTITY)],
                });
            }
        }
        while let Some((group, from, at)) = todo.pop_front() {
            for (to, offset) in &touching[&from] {
                if parts.contains_key(to) && reached.insert(*to) {
                    let place = at.times(offset);
                    groups[group].members.push((*to, place));
                    todo.push_back((group, *to, place));
                }
            }
        }
    };
    spread(fixed);
    for root in loose {
        spread(std::slice::from_ref(root));
    }
    groups
}
