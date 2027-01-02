//! Which parts are welded into one body, and where each is in it.
//! The welds are read in [`welds`](crate::welds).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use placewright_core::value::CFrame;
use placewright_core::InstanceId;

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
    /// For an anchored one, how its surface moves: along, and about its centre.
    pub(crate) belt: [[f32; 3]; 2],
}

impl Part {
    /// What it goes by which part stands for an assembly, the least first.
    pub(crate) fn rank(&self) -> impl Ord {
        let size = self.desc.size;
        (
            self.desc.motion != Motion::Fixed,
            self.massless,
            std::cmp::Reverse(self.priority),
            !self.seat,
            std::cmp::Reverse((size[0] * size[1] * size[2] * 1000.0) as i64),
        )
    }
}

/// One weld: the second part is where the first's frame times `offset` says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Weld {
    pub(crate) parts: [InstanceId; 2],
    pub(crate) offset: CFrame,
    /// Whether a motor holds the second part, which its owner turns and places.
    pub(crate) motor: bool,
    /// Whether only this side has it.
    pub(crate) local: bool,
}

/// Parts that move as one: the root, and each other part with where it is from it.
#[derive(Clone, Debug)]
pub(crate) struct Assembly {
    pub(crate) members: Vec<(InstanceId, CFrame)>,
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
    order.sort_by_key(|id| parts[id].rank());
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
