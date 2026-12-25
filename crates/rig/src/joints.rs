//! `Motor6D` joints in the tree: placing the parts they hold, and posing them.
//!
//! A joint holds its `Part1` to its `Part0`:
//! `Part1.CFrame = Part0.CFrame * C0 * Transform * C1:Inverse()`.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::value::{vector, CFrame};
use placewright_core::{DataModel, InstanceId, Value};

use crate::pose::JointPose;

/// The class of the joints this module places.
pub const JOINT_CLASS: &str = "Motor6D";

/// The class of the instance that holds a face's controls.
const FACE: &str = "FaceControls";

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

/// The instance as a joint, if it is an enabled `Motor6D` between two parts.
pub fn joint(model: &DataModel, id: InstanceId) -> Option<Joint> {
    joined(model, id).filter(|_| model.read(id).flag("Enabled", true))
}

/// The instance as a joint, if it is a `Motor6D` between two parts, enabled or not.
fn joined(model: &DataModel, id: InstanceId) -> Option<Joint> {
    let read = model.read(id);
    if !read.is(JOINT_CLASS) {
        return None;
    }
    let (part0, part1) = (
        read.instance_of("Part0", "BasePart")?,
        read.instance_of("Part1", "BasePart")?,
    );
    (part0 != part1).then(|| Joint {
        instance: id,
        part0,
        part1,
        c0: read.cframe("C0").unwrap_or(CFrame::IDENTITY),
        c1: read.cframe("C1").unwrap_or(CFrame::IDENTITY),
        transform: read.cframe("Transform").unwrap_or(CFrame::IDENTITY),
    })
}

fn place(model: &DataModel, part: InstanceId) -> CFrame {
    model
        .read(part)
        .cframe("CFrame")
        .unwrap_or(CFrame::IDENTITY)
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
pub fn assemble_under(model: &mut DataModel, ancestor: InstanceId) -> usize {
    let joints = joints_under(model, ancestor);
    if joints.is_empty() {
        return 0;
    }
    let held: BTreeSet<InstanceId> = joints.iter().map(|joint| joint.part1).collect();
    let mut hanging: BTreeMap<InstanceId, Vec<&Joint>> = BTreeMap::new();
    for joint in &joints {
        hanging.entry(joint.part0).or_default().push(joint);
    }
    let roots = hanging.keys().filter(|part| !held.contains(part));
    let mut todo: Vec<(InstanceId, CFrame)> =
        roots.map(|root| (*root, place(model, *root))).collect();
    let mut placed: BTreeSet<InstanceId> = todo.iter().map(|(root, _)| *root).collect();
    let mut moved = 0;
    while let Some((parent, at)) = todo.pop() {
        for joint in hanging.get(&parent).map(Vec::as_slice).unwrap_or_default() {
            // A part held by two joints goes where the first to reach it puts it.
            if !placed.insert(joint.part1) {
                continue;
            }
            let child = at * joint.c0 * joint.transform * joint.c1.inverse();
            if place(model, joint.part1) != child {
                let set = model.set_quietly(joint.part1, "CFrame", Value::CFrame(child));
                moved += usize::from(set.is_ok());
            }
            todo.push((joint.part1, child));
        }
    }
    moved
}

/// Places every jointed part under `Workspace`, and under each `WorldModel` outside it,
/// such as one a `ViewportFrame` shows; see [`assemble_under`]. The host does this once a
/// step, after the simulation has moved the root parts.
pub fn assemble(model: &mut DataModel) -> usize {
    let workspace = model.service("Workspace");
    let within =
        |id: &InstanceId| workspace.is_some_and(|top| model.is_descendant_of(*id, top) == Ok(true));
    let apart = model
        .instances_of("WorldModel")
        .filter(|id| !within(id) && model.is_descendant_of(*id, model.root()) == Ok(true));
    let worlds: Vec<InstanceId> = workspace.into_iter().chain(apart).collect();
    worlds
        .into_iter()
        .map(|world| assemble_under(model, world))
        .sum()
}

/// Lets the part of a joint go on as an animation was moving it: gives `Part1` the
/// speed and the turning speed it had over `Part0`, on top of `Part0`'s own, from the
/// poses of an animation at two times `span` seconds apart. For a joint that has just
/// been turned off, which need not be in the tree. Another instance is left alone.
pub fn set_free(
    model: &mut DataModel,
    id: InstanceId,
    now: &BTreeMap<Rc<str>, JointPose>,
    next: &BTreeMap<Rc<str>, JointPose>,
    span: f64,
) {
    let Some(joint) = joined(model, id) else {
        return;
    };
    let name = model.name(joint.part1).unwrap_or_default();
    let base = place(model, joint.part0);
    let at = |pose: &BTreeMap<Rc<str>, JointPose>| {
        let transform = pose.get(&name).map_or(CFrame::IDENTITY, |p| p.to_cframe());
        base * joint.c0 * transform * joint.c1.inverse()
    };
    let (from, to) = (at(now), at(next));
    let read = |name: &str| {
        model
            .read(joint.part0)
            .finite_vector(name)
            .unwrap_or([0.0; 3])
    };
    let (carried, turning) = (
        read("AssemblyLinearVelocity"),
        read("AssemblyAngularVelocity"),
    );

    // The turn from one pose to the other, as an axis whose length is the angle.
    let [x, y, z, w] = (to * from.inverse()).to_quaternion();
    let side = if w < 0.0 { -1.0 } else { 1.0 };
    let half = (x * x + y * y + z * z).sqrt();
    let rate = if half > 1e-9 {
        side * 2.0 * half.atan2(w.abs()) / half / span
    } else {
        0.0
    };
    let turned = vector::add(turning, [x, y, z].map(|n| (n * rate) as f32));
    let moved = vector::scale(vector::sub(to.position, from.position), (1.0 / span) as f32);
    let arm = vector::sub(from.position, base.position);
    let swung = vector::add(carried, vector::cross(turning, arm));
    for (name, velocity) in [
        ("AssemblyLinearVelocity", vector::add(swung, moved)),
        ("AssemblyAngularVelocity", turned),
    ] {
        // Fails only for a part already gone, which needs nothing more.
        let _ = model.set_quietly(joint.part1, name, Value::Vector3(velocity));
    }
}

/// What an animation has to move under one rig, and what the last step moved there.
#[derive(Clone, Debug, Default)]
pub struct Posed {
    joints: BTreeSet<InstanceId>,
    numbers: BTreeSet<Rc<str>>,
}

/// The name an animation knows an instance by, if it is one that animations move, with
/// its `Transform`: a joint goes by the part it moves, and a `Bone` by its own name.
pub(crate) fn posable(model: &DataModel, id: InstanceId) -> Option<(Rc<str>, CFrame)> {
    let class = model.class_name(id).ok()?;
    let moved = match &*class {
        JOINT_CLASS => joint(model, id)?.part1,
        "Bone" => id,
        "AnimationConstraint" => {
            let seat = model.read(id).instance_of("Attachment1", "Attachment")?;
            model.parent(seat).ok()??
        }
        _ => return None,
    };
    let transform = model.read(id).cframe("Transform");
    Some((
        model.name(moved).ok()?,
        transform.unwrap_or(CFrame::IDENTITY),
    ))
}

/// Gives each joint, `AnimationConstraint` and `Bone` under `ancestor` the pose an
/// animation has for it, as its `Transform`, and each `FaceControls` its numbers,
/// without events. A joint is matched by the `Name` of the part it moves, and a bone by
/// its own.
///
/// What the pose does not name is left as it is, for a script to pose, but for what the
/// last call posed: that is put back to rest.
pub fn apply_pose(
    model: &mut DataModel,
    ancestor: InstanceId,
    pose: &BTreeMap<Rc<str>, JointPose>,
    numbers: &BTreeMap<Rc<str>, f64>,
    last: &mut Posed,
) {
    if pose.is_empty() && numbers.is_empty() && last.joints.is_empty() && last.numbers.is_empty() {
        return;
    }
    let mut joints = BTreeSet::new();
    for id in model.descendants(ancestor).unwrap_or_default() {
        if model.class_name(id).is_ok_and(|class| &*class == FACE) {
            let gone = last
                .numbers
                .iter()
                .filter(|name| !numbers.contains_key(*name));
            let rest = gone.map(|name| (name, 0.0));
            for (name, number) in numbers.iter().map(|(name, n)| (name, *n)).chain(rest) {
                // Fails only for a control faces do not have, which moves nothing.
                let _ = model.set_quietly(id, name, Value::Number(number));
            }
            continue;
        }
        let Some((name, now)) = posable(model, id) else {
            continue;
        };
        let transform = match pose.get(&name) {
            Some(pose) => {
                joints.insert(id);
                pose.to_cframe()
            }
            None if last.joints.contains(&id) => CFrame::IDENTITY,
            None => continue,
        };
        if transform != now {
            // Fails only for a joint already gone, which needs nothing more.
            let _ = model.set_quietly(id, "Transform", Value::CFrame(transform));
        }
    }
    *last = Posed {
        joints,
        numbers: numbers.keys().cloned().collect(),
    };
}
