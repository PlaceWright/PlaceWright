//! `Motor6D` joints in the tree: placing the parts they hold, and posing them.
//!
//! A joint holds its `Part1` to its `Part0`:
//! `Part1.CFrame = Part0.CFrame * C0 * Transform * C1:Inverse()`.
//!
//! A `Weld` holds two parts together the same way with no `Transform`, and either
//! part can be the one that is placed: whichever the joints reach first holds the
//! other.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::pose::JointPose;

/// The class of the joints this module places.
pub const JOINT_CLASS: &str = "Motor6D";

/// One enabled joint between two parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    /// The `Motor6D`.
    pub instance: InstanceId,
    /// The part it hangs from.
    pub part0: InstanceId,
    /// The part it moves.
    pub part1: InstanceId,
    /// Where the joint is, seen from `part0`.
    pub c0: CFrame,
    /// Where the joint is, seen from `part1`.
    pub c1: CFrame,
    /// The turn and move an animation gave it.
    pub transform: CFrame,
}

fn cframe(model: &DataModel, id: InstanceId, property: &str) -> CFrame {
    match model.get(id, property) {
        Ok(Value::CFrame(cframe)) => cframe,
        _ => CFrame::IDENTITY,
    }
}

fn part(model: &DataModel, id: InstanceId, property: &str) -> Option<InstanceId> {
    match model.get(id, property) {
        Ok(Value::Instance(Some(part))) if model.is_a(part, "BasePart").unwrap_or(false) => {
            Some(part)
        }
        _ => None,
    }
}

/// The class of the rigid joints this module places.
pub const WELD_CLASS: &str = "Weld";

/// The instance as a joint, if it is an enabled `Motor6D` between two parts.
pub fn joint(model: &DataModel, id: InstanceId) -> Option<Joint> {
    joint_of_class(model, id, JOINT_CLASS)
}

/// The instance as a rigid joint, if it is an enabled `Weld` between two parts. Its
/// `transform` is no move at all.
pub fn weld(model: &DataModel, id: InstanceId) -> Option<Joint> {
    let mut weld = joint_of_class(model, id, WELD_CLASS)?;
    weld.transform = CFrame::IDENTITY;
    Some(weld)
}

fn joint_of_class(model: &DataModel, id: InstanceId, class: &str) -> Option<Joint> {
    if !model.is_a(id, class).unwrap_or(false) {
        return None;
    }
    if model.get(id, "Enabled") == Ok(Value::Bool(false)) {
        return None;
    }
    let (part0, part1) = (part(model, id, "Part0")?, part(model, id, "Part1")?);
    (part0 != part1).then(|| Joint {
        instance: id,
        part0,
        part1,
        c0: cframe(model, id, "C0"),
        c1: cframe(model, id, "C1"),
        transform: cframe(model, id, "Transform"),
    })
}

/// Every joint under an instance, in tree order.
pub fn joints_under(model: &DataModel, ancestor: InstanceId) -> Vec<Joint> {
    let all = model.descendants(ancestor).unwrap_or_default();
    all.into_iter().filter_map(|id| joint(model, id)).collect()
}

/// Places every part that a joint under `ancestor` holds, and returns how many parts
/// it moved.
///
/// A part that joints hang from and that no joint holds is the root of its assembly:
/// it stays where it is and every part joined to it, directly or through others, is
/// placed from it. The moves queue no events, as a move by the simulation does not. A
/// ring of joints with no root is left alone.
///
/// A `Weld` under `ancestor` carries the placing on from a placed part to the part at
/// its other end. Welds alone make no assembly: parts that only welds join stay
/// where they are.
pub fn assemble_under(model: &mut DataModel, ancestor: InstanceId) -> usize {
    let all = model.descendants(ancestor).unwrap_or_default();
    let joints: Vec<Joint> = all.iter().filter_map(|id| joint(model, *id)).collect();
    if joints.is_empty() {
        return 0;
    }
    // Each weld both ways round, so it is followed from whichever end is placed.
    let welds: Vec<Joint> = all
        .iter()
        .filter_map(|id| weld(model, *id))
        .flat_map(|weld| {
            let back = Joint {
                part0: weld.part1,
                part1: weld.part0,
                c0: weld.c1,
                c1: weld.c0,
                ..weld
            };
            [weld, back]
        })
        .collect();
    let held: BTreeSet<InstanceId> = joints.iter().map(|joint| joint.part1).collect();
    let mut hanging: BTreeMap<InstanceId, Vec<&Joint>> = BTreeMap::new();
    for joint in &joints {
        hanging.entry(joint.part0).or_default().push(joint);
    }
    // Only joints make a root: a part no joint holds that joints hang from.
    let roots = hanging.keys().filter(|part| !held.contains(part));
    let mut todo: Vec<(InstanceId, CFrame)> = roots
        .map(|root| (*root, cframe(model, *root, "CFrame")))
        .collect();
    // A weld never places a part that a joint holds.
    for weld in welds.iter().filter(|weld| !held.contains(&weld.part1)) {
        hanging.entry(weld.part0).or_default().push(weld);
    }
    let mut placed: BTreeSet<InstanceId> = todo.iter().map(|(root, _)| *root).collect();
    let mut moved = 0;
    while let Some((parent, at)) = todo.pop() {
        for joint in hanging.get(&parent).map(Vec::as_slice).unwrap_or_default() {
            // A part held by two joints goes where the first to reach it puts it.
            if !placed.insert(joint.part1) {
                continue;
            }
            let child = at * joint.c0 * joint.transform * joint.c1.inverse();
            if cframe(model, joint.part1, "CFrame") != child {
                let set = model.set_quietly(joint.part1, "CFrame", Value::CFrame(child));
                moved += usize::from(set.is_ok());
            }
            todo.push((joint.part1, child));
        }
    }
    moved
}

/// Places every jointed part under `Workspace`; see [`assemble_under`]. The host does
/// this once a step, after the simulation has moved the root parts.
pub fn assemble(model: &mut DataModel) -> usize {
    match model.service("Workspace") {
        Some(workspace) => assemble_under(model, workspace),
        None => 0,
    }
}

/// Gives each joint under `ancestor` the pose an animation has for it, as its
/// `Transform`, without events. A joint is matched by the `Name` of the part it
/// moves. A joint the pose does not name is put back to rest.
pub fn apply_pose(
    model: &mut DataModel,
    ancestor: InstanceId,
    pose: &BTreeMap<std::rc::Rc<str>, JointPose>,
) {
    for joint in joints_under(model, ancestor) {
        let name = model.name(joint.part1).unwrap_or_else(|_| "".into());
        let transform = pose
            .get(&name)
            .map_or(CFrame::IDENTITY, JointPose::to_cframe);
        if transform != joint.transform {
            let value = Value::CFrame(transform);
            // Fails only for a joint already gone, which needs nothing more.
            let _ = model.set_quietly(joint.instance, "Transform", value);
        }
    }
}
