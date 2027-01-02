//! What moves what in a rig: each part and bone with the joint that moves it, read once and
//! kept for as long as nothing under the rig changes.

use std::collections::HashMap;

use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, InstanceId, Value};

use super::limit::{self, Limit};
use crate::bundled;
use crate::joints::{joint, JOINT_CLASS};

/// The most joints from one to the root. A ring of joints has no root.
pub(super) const DEEPEST: usize = 128;

pub(super) const CLASS: &str = "IKControl";
pub(super) const BONE: &str = "Bone";
const PART: &str = "BasePart";
/// What a limb of one of our own characters has in it that no other rig's does: the surface
/// its clothes lie on, which is one of ours.
const CAGE: &str = "WrapTarget";
const BY_ATTACHMENTS: &str = "AnimationConstraint";

/// The welds that hold a part as one with another, by their parts.
const WELDS: [&str; 6] = [
    "Weld",
    "WeldConstraint",
    "Motor",
    "Snap",
    "ManualWeld",
    "Glue",
];

/// The joint that moves a part or a bone. A bone is its own.
#[derive(Clone, Copy, Debug)]
pub(super) struct Link {
    pub(super) joint: InstanceId,
    /// What it hangs from.
    pub(super) above: InstanceId,
}

/// An instance as a place on a part or a bone that a joint moves.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    pub(super) on: InstanceId,
    pub(super) at: CFrame,
}

/// What is under one rig.
#[derive(Debug, Default)]
pub(super) struct Links {
    below: Option<u64>,
    of: HashMap<InstanceId, Link>,
    moved: HashMap<InstanceId, InstanceId>,
    /// Each part that is welded to others, with those.
    welded: HashMap<InstanceId, Vec<InstanceId>>,
    /// The constraints that may limit a joint, by each part they are on.
    limits: HashMap<InstanceId, Vec<InstanceId>>,
    /// The limits of the joints that move the limbs of a character of our own, by limb.
    /// Nothing in the tree says that it has them.
    own_limits: HashMap<InstanceId, Limit>,
    /// In the order of the tree.
    pub(super) controls: Vec<InstanceId>,
}

pub(super) fn is_finite(frame: &CFrame) -> bool {
    let turned = frame.rotation.iter().flatten();
    frame.position.iter().chain(turned).all(|n| n.is_finite())
}

fn frame_of(model: &DataModel, id: InstanceId, name: &str) -> CFrame {
    model.place(id, name).unwrap_or(CFrame::IDENTITY)
}

fn is(model: &DataModel, id: InstanceId, class: &str) -> bool {
    model.is_a(id, class) == Ok(true)
}

/// The two parts a constraint is on.
fn seats(model: &DataModel, id: InstanceId) -> Option<[InstanceId; 2]> {
    let [one, two] = constraint::attachments(model, id)?;
    let part = |attachment| constraint::seat(model, attachment)?.0;
    let parts = [part(one)?, part(two)?];
    (parts[0] != parts[1]).then_some(parts)
}

impl Links {
    /// Reads what is under a rig, unless it is as it was.
    pub(super) fn refresh(&mut self, model: &DataModel, rig: InstanceId) {
        let below = model.below_revision(rig).ok();
        if self.below.is_some() && self.below == below {
            return;
        }
        *self = Links {
            below,
            ..Links::default()
        };
        for id in model.descendants(rig).unwrap_or_default() {
            let Ok(class) = model.class_name(id) else {
                continue;
            };
            match &*class {
                CLASS => self.controls.push(id),
                BONE => {
                    if let Ok(Some(above)) = model.parent(id) {
                        self.link(id, id, above);
                    }
                }
                JOINT_CLASS => {
                    if let Some(joint) = joint(model, id) {
                        self.link(joint.part1, id, joint.part0);
                    }
                }
                CAGE => {
                    let is_own = match model.get(id, "CageMeshContent") {
                        Ok(Value::Content(Some(cage))) => {
                            [bundled::LIMB_CAGE, bundled::HEAD_CAGE].contains(&&*cage)
                        }
                        _ => false,
                    };
                    if let (true, Ok(Some(limb))) = (is_own, model.parent(id)) {
                        let limit = model.name(limb).ok().and_then(|name| Limit::of_limb(&name));
                        self.own_limits.extend(limit.map(|limit| (limb, limit)));
                    }
                }
                BY_ATTACHMENTS => {
                    let parts = seats(model, id).filter(|_| model.read(id).flag("Enabled", true));
                    if let Some([above, moved]) = parts {
                        self.link(moved, id, above);
                    }
                }
                class if limit::CLASSES.contains(&class) => {
                    for part in seats(model, id).into_iter().flatten() {
                        self.limits.entry(part).or_default().push(id);
                    }
                }
                class if WELDS.contains(&class) => {
                    let read = model.read(id);
                    let parts = ["Part0", "Part1"].map(|name| read.instance_of(name, PART));
                    if let ([Some(one), Some(two)], true) = (parts, read.flag("Enabled", true)) {
                        self.welded.entry(one).or_default().push(two);
                        self.welded.entry(two).or_default().push(one);
                    }
                }
                _ => {}
            }
        }
    }

    /// A part held by two joints goes where the first puts it.
    fn link(&mut self, moved: InstanceId, joint: InstanceId, above: InstanceId) {
        self.of.entry(moved).or_insert(Link { joint, above });
        self.moved.entry(joint).or_insert(moved);
    }

    pub(super) fn link_of(&self, moved: InstanceId) -> Option<Link> {
        self.of.get(&moved).copied()
    }

    /// The part or bone that a joint moves.
    pub(super) fn moved_by(&self, joint: InstanceId) -> Option<InstanceId> {
        self.moved.get(&joint).copied()
    }

    /// Where a joint is at no `Transform`, seen from what it hangs from, and where it is
    /// seen from what it moves.
    pub(super) fn ends(&self, model: &DataModel, joint: InstanceId) -> [CFrame; 2] {
        if is(model, joint, BONE) {
            return [frame_of(model, joint, "CFrame"), CFrame::IDENTITY];
        }
        if is(model, joint, JOINT_CLASS) {
            let read = model.read(joint);
            return ["C0", "C1"].map(|name| read.cframe(name).unwrap_or(CFrame::IDENTITY));
        }
        let seats = constraint::attachments(model, joint)
            .map(|both| both.map(|one| constraint::seat(model, one).map(|(_, at)| at)));
        let [one, two] = seats.unwrap_or_default();
        [one, two].map(|at| at.unwrap_or(CFrame::IDENTITY))
    }

    /// What lets the joint between two parts turn only so far: a constraint in the tree, or
    /// else what one of our own characters has of itself.
    pub(super) fn limit(
        &self,
        model: &DataModel,
        [above, moved]: [InstanceId; 2],
        ends: [CFrame; 2],
    ) -> Option<Limit> {
        let on = self.limits.get(&moved).into_iter().flatten();
        on.copied()
            .find_map(|id| Limit::read(model, id, [above, moved], ends))
            .or_else(|| self.own_limits.get(&moved).copied())
    }

    /// The part that a joint moves which holds another by welds, as a hand holds a tool.
    fn holder(&self, part: InstanceId) -> Option<InstanceId> {
        let mut seen = vec![part];
        let mut next = 0;
        while let Some(part) = seen.get(next).copied() {
            if self.of.contains_key(&part) {
                return Some(part);
            }
            for other in self.welded.get(&part).into_iter().flatten() {
                if !seen.contains(other) {
                    seen.push(*other);
                }
            }
            next += 1;
        }
        None
    }

    /// An instance as a place on what a joint of the rig moves: a part or a bone that one
    /// does, what is welded to it, an attachment on any of these, or a joint itself.
    pub(super) fn spot(&self, model: &DataModel, id: InstanceId) -> Option<Spot> {
        if let Some(on) = self.moved_by(id) {
            let at = self.ends(model, id)[1];
            return Some(Spot { on, at });
        }
        let mut at = CFrame::IDENTITY;
        let mut id = id;
        for _ in 0..DEEPEST {
            if self.of.contains_key(&id) {
                return Some(Spot { on: id, at });
            }
            if is(model, id, PART) {
                let on = self.holder(id)?;
                // Both were placed by the same step, so this is how the weld holds them.
                let held = frame_of(model, on, "CFrame").inverse() * frame_of(model, id, "CFrame");
                return Some(Spot { on, at: held * at });
            }
            if !is(model, id, constraint::ATTACHMENT) {
                return None;
            }
            at = frame_of(model, id, "CFrame") * at;
            id = model.parent(id).ok()??;
        }
        None
    }

    /// Where a part or a bone is with the joints as they are posed now, which the parts are
    /// not placed by yet.
    pub(super) fn place(&self, model: &DataModel, id: InstanceId) -> CFrame {
        let mut from = CFrame::IDENTITY;
        let mut id = id;
        for _ in 0..DEEPEST {
            let Some(link) = self.link_of(id) else {
                break;
            };
            let [c0, c1] = self.ends(model, link.joint);
            let posed = c0 * frame_of(model, link.joint, "Transform");
            from = posed * c1.inverse() * from;
            id = link.above;
        }
        let root = if is(model, id, constraint::ATTACHMENT) {
            constraint::world_frame(model, id)
        } else {
            frame_of(model, id, "CFrame")
        };
        root * from
    }

    /// Where anything that has a place is: a part, an attachment, a bone or a joint, of this
    /// rig or not.
    pub(super) fn world(&self, model: &DataModel, id: InstanceId) -> Option<CFrame> {
        if let Some(spot) = self.spot(model, id) {
            return Some(self.place(model, spot.on) * spot.at);
        }
        if is(model, id, PART) {
            return Some(frame_of(model, id, "CFrame"));
        }
        if is(model, id, constraint::ATTACHMENT) {
            // A bone of another rig, or an attachment on one, stands as it is posed.
            let mut frame = CFrame::IDENTITY;
            let mut id = id;
            for _ in 0..DEEPEST {
                if is(model, id, constraint::ATTACHMENT) {
                    let mut own = frame_of(model, id, "CFrame");
                    if is(model, id, BONE) {
                        own = own * frame_of(model, id, "Transform");
                    }
                    frame = own * frame;
                } else {
                    if is(model, id, PART) && !is(model, id, "Terrain") {
                        frame = frame_of(model, id, "CFrame") * frame;
                    }
                    break;
                }
                let Ok(Some(above)) = model.parent(id) else {
                    break;
                };
                id = above;
            }
            return Some(frame);
        }
        if is(model, id, JOINT_CLASS) {
            let joint = joint(model, id)?;
            let on = frame_of(model, joint.part0, "CFrame");
            return Some(on * joint.c0 * joint.transform);
        }
        None
    }
}
