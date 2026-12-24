//! The joints a rig's descriptions name, and the rig standing in a T-pose.
//!
//! Every frame is seen from the rig's root part, so that two rigs that stand in a
//! T-pose have their limbs along the same axes, however their joints are turned.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::constraint::ATTACHMENT;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use super::fingers::FINGERS;
use super::{BODY, HAND, STANDARD};
use crate::joints::{joint, posable, JOINT_CLASS};

/// The most joints from one to the root. A ring of joints has no root.
const DEEPEST: usize = 128;

/// The part a rig is moved by.
const ROOT_PART: &str = "HumanoidRootPart";

/// Which joint of a person a joint is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Label {
    /// A joint of the body, by its place in [`STANDARD`].
    Body(usize),
    /// A joint of a finger: whether it is of the right hand, the finger and how far out.
    Finger(bool, usize, usize),
}

impl Label {
    /// The joint it hangs from.
    pub(super) fn parent(self) -> Option<Label> {
        match self {
            Label::Body(at) => STANDARD[at].parent.map(Label::Body),
            Label::Finger(right, _, 0) => Some(Label::Body(if right { 13 } else { 9 })),
            Label::Finger(right, finger, out) => Some(Label::Finger(right, finger, out - 1)),
        }
    }

    /// The names an animation may know the joint by, the first of them the usual one.
    pub(super) fn animated_as(self) -> [String; 2] {
        match self {
            Label::Body(at) => [STANDARD[at].moves, STANDARD[at].moves].map(str::to_owned),
            Label::Finger(right, finger, out) => {
                let side = if right { "Right" } else { "Left" };
                let (finger, out) = (FINGERS[finger], out + 1);
                [
                    format!("{side}Hand{finger}{out}"),
                    format!("{side}{finger}{out}"),
                ]
            }
        }
    }

    /// How far an R15 rig at rest, whose arms hang, must turn this joint's limb about Z
    /// to stand in a T-pose, in quarter turns.
    pub(super) fn raised(self) -> f64 {
        match self {
            Label::Body(7..=9) | Label::Finger(false, ..) => -1.0,
            Label::Body(11..=13) | Label::Finger(true, ..) => 1.0,
            Label::Body(_) => 0.0,
        }
    }
}

/// One joint a description names.
#[derive(Clone, Debug)]
pub(super) struct Mapped {
    /// The `Motor6D`, `AnimationConstraint` or `Bone`.
    pub joint: InstanceId,
    /// The name an animation made for this rig knows it by.
    pub name: Rc<str>,
    /// Where the joint is in the T-pose, before its own turn.
    pub base: CFrame,
    /// Its `Transform` in the T-pose.
    pub adjustment: CFrame,
}

impl Mapped {
    /// The `Transform` that turns the joint by `turn` from the T-pose, about the axes of
    /// the root part.
    pub(super) fn turned(&self, turn: &CFrame) -> CFrame {
        let base = rotation(&self.base);
        base.inverse() * *turn * base * self.adjustment
    }
}

/// A frame's turn, without its place.
pub(super) fn rotation(frame: &CFrame) -> CFrame {
    CFrame {
        position: [0.0; 3],
        ..*frame
    }
}

/// How the tree joins a rig, to walk from any of it to its root.
pub(super) struct Frames<'a> {
    model: &'a DataModel,
    /// The joint that holds each part.
    held: BTreeMap<InstanceId, InstanceId>,
    /// The `Transform` each mapped joint has in the T-pose.
    adjusted: BTreeMap<InstanceId, CFrame>,
    root: CFrame,
}

impl Frames<'_> {
    /// Where a joint is before its own turn: in the T-pose, or as the rig stands now.
    pub(super) fn base(&self, joint_id: InstanceId, now: bool) -> CFrame {
        self.base_at(joint_id, now, DEEPEST)
    }

    fn base_at(&self, id: InstanceId, now: bool, left: usize) -> CFrame {
        let read = self.model.read(id);
        if let Some(joint) = joint(self.model, id) {
            return self.at(joint.part0, now, left) * joint.c0;
        }
        if read.is(ATTACHMENT) {
            let parent = self.model.parent(id).ok().flatten();
            let parent = parent.map(|parent| self.at(parent, now, left));
            let own = read.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
            return parent.unwrap_or(CFrame::IDENTITY) * own;
        }
        let first = read.instance_of("Attachment0", ATTACHMENT);
        first.map_or(CFrame::IDENTITY, |first| self.at(first, now, left))
    }

    /// Where a part, an attachment or a bone is, with its joint turned.
    fn at(&self, id: InstanceId, now: bool, left: usize) -> CFrame {
        let Some(left) = left.checked_sub(1) else {
            return CFrame::IDENTITY;
        };
        let read = self.model.read(id);
        let turn = |joint: InstanceId| {
            let turn = if now {
                self.model.read(joint).cframe("Transform")
            } else {
                self.adjusted.get(&joint).copied()
            };
            turn.unwrap_or(CFrame::IDENTITY)
        };
        if read.is(ATTACHMENT) {
            let base = self.base_at(id, now, left);
            return if read.is("Bone") {
                base * turn(id)
            } else {
                base
            };
        }
        if !read.is("BasePart") {
            return CFrame::IDENTITY;
        }
        let place = read.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
        let Some(&holder) = self.held.get(&id).filter(|_| !now) else {
            return if now {
                place
            } else {
                self.root.inverse() * place
            };
        };
        let end = match joint(self.model, holder) {
            Some(joint) => joint.c1,
            None => {
                let last = self.model.read(holder);
                let last = last.instance_of("Attachment1", ATTACHMENT);
                last.and_then(|last| self.model.read(last).cframe("CFrame"))
                    .unwrap_or(CFrame::IDENTITY)
            }
        };
        self.base_at(holder, now, left) * turn(holder) * end.inverse()
    }
}

/// The joints the descriptions under a rig name, by which joint of a person each is. A
/// rig with no description has none.
pub(super) fn mapped(model: &DataModel, rig: InstanceId) -> BTreeMap<Label, Mapped> {
    let all = model.descendants(rig).unwrap_or_default();
    let is_hand = |id: &InstanceId| model.class_name(*id).is_ok_and(|name| &*name == HAND);
    let mut named = body_names(model, rig);
    for hand in all.into_iter().filter(is_hand) {
        let right = match model.read(hand).item("Side", 0) {
            1 => false,
            2 => true,
            _ => continue,
        };
        named.extend(finger_names(hand, right));
    }
    described(model, rig, named)
}

/// The joints of the fingers one hand's description names, whichever side it is of.
pub(super) fn hand(
    model: &DataModel,
    rig: InstanceId,
    hand: InstanceId,
) -> BTreeMap<Label, Mapped> {
    let right = model.read(hand).item("Side", 0) == 2;
    let mut named = body_names(model, rig);
    named.extend(finger_names(hand, right));
    let mut mapped = described(model, rig, named);
    mapped.retain(|label, _| matches!(label, Label::Finger(..)));
    mapped
}

/// A joint to look up: which it is, and the property of a description that names it.
type Named = (Label, InstanceId, String);

fn body_names(model: &DataModel, rig: InstanceId) -> Vec<Named> {
    let all = model.descendants(rig).unwrap_or_default();
    let is_body = |id: &InstanceId| model.class_name(*id).is_ok_and(|name| &*name == BODY);
    // The first there is, as only one body can be described.
    let Some(body) = all.into_iter().find(is_body) else {
        return Vec::new();
    };
    let labels = STANDARD.iter().enumerate();
    labels
        .map(|(at, joint)| (Label::Body(at), body, joint.name.to_owned()))
        .collect()
}

fn finger_names(hand: InstanceId, right: bool) -> impl Iterator<Item = Named> {
    FINGERS.iter().enumerate().flat_map(move |(finger, name)| {
        (0..3).map(move |out| {
            let label = Label::Finger(right, finger, out);
            (label, hand, format!("{name}{}", out + 1))
        })
    })
}

fn described(model: &DataModel, rig: InstanceId, named: Vec<Named>) -> BTreeMap<Label, Mapped> {
    let mut mapped = BTreeMap::new();
    for (label, description, property) in named {
        let read = model.read(description);
        let Some(joint) = read.instance(&property) else {
            continue;
        };
        let Some((name, _)) = posable(model, joint) else {
            continue;
        };
        let adjustment = read.cframe(&format!("{property}TposeAdjustment"));
        let adjustment = adjustment.unwrap_or(CFrame::IDENTITY);
        mapped.insert(
            label,
            Mapped {
                joint,
                name,
                base: CFrame::IDENTITY,
                adjustment,
            },
        );
    }
    if mapped.is_empty() {
        return mapped;
    }
    let frames = frames(model, rig, mapped.values());
    let bases: Vec<CFrame> = mapped
        .values()
        .map(|joint| frames.base(joint.joint, false))
        .collect();
    for (joint, base) in mapped.values_mut().zip(bases) {
        joint.base = base;
    }
    mapped
}

/// How a rig is joined, with what its T-pose turns.
pub(super) fn frames<'a, 'b>(
    model: &'a DataModel,
    rig: InstanceId,
    mapped: impl Iterator<Item = &'b Mapped>,
) -> Frames<'a> {
    let mut held = BTreeMap::new();
    let mut root = CFrame::IDENTITY;
    for id in model.descendants(rig).unwrap_or_default() {
        let read = model.read(id);
        if read.is(JOINT_CLASS) {
            if let Some(joint) = joint(model, id) {
                held.entry(joint.part1).or_insert(id);
            }
        } else if read.is("AnimationConstraint") {
            let last = read.instance_of("Attachment1", ATTACHMENT);
            let part = last.and_then(|last| model.parent(last).ok().flatten());
            if let Some(part) = part {
                held.entry(part).or_insert(id);
            }
        } else if read.is("BasePart") && model.name(id).is_ok_and(|name| &*name == ROOT_PART) {
            root = read.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
        }
    }
    Frames {
        model,
        held,
        adjusted: mapped
            .map(|joint| (joint.joint, joint.adjustment))
            .collect(),
        root,
    }
}
