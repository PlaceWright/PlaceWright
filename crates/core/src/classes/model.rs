//! Where a `Model`, a part or a camera is as a whole, and moving it as one: its pivot, its
//! bounding box, and the parts that go with it.
//!
//! - A part's pivot is its `CFrame` with its `PivotOffset`; a camera's is its `CFrame`.
//! - A model's is its `PrimaryPart`'s, if that is under it. Otherwise it is its
//!   `WorldPivot`, or the middle of its bounding box until that is first set.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::classes::made;
use crate::tree::datamodel::{DataModel, Error, InstanceId, Signal};
use crate::value::vector::{add, cross, dot, length, scale, sub};
use crate::value::{CFrame, Value};

/// The class of a model.
pub const CLASS: &str = "Model";

/// The property of a model's own pivot.
pub const WORLD_PIVOT: &str = "WorldPivot";

/// Every class whose instances join two parts.
pub const JOINTS: [&str; 2] = ["JointInstance", "WeldConstraint"];

fn frame_of(model: &DataModel, id: InstanceId) -> CFrame {
    model.read(id).cframe("CFrame").unwrap_or(CFrame::IDENTITY)
}

fn is_part(model: &DataModel, id: InstanceId) -> bool {
    let of = model.read(id);
    of.is("BasePart") && !of.is("Terrain")
}

/// The parts under an instance, and the instance itself if it is one. A terrain, which
/// does not move, is none.
pub fn parts(model: &DataModel, id: InstanceId) -> Vec<InstanceId> {
    let mut found = vec![id];
    found.extend(model.descendants(id).unwrap_or_default());
    found.retain(|id| is_part(model, *id));
    found
}

/// A model's `PrimaryPart`, if it names a part under the model.
pub fn primary_part(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let part = model.read(id).instance_of("PrimaryPart", "BasePart")?;
    (model.is_descendant_of(part, id) == Ok(true)).then_some(part)
}

/// A box about a frame, by its size.
type Box3 = (CFrame, [f32; 3]);

fn part_box(model: &DataModel, id: InstanceId) -> Box3 {
    let part = model.read(id);
    let size = part.vector("Size").unwrap_or([0.0; 3]);
    let middle = CFrame::IDENTITY.with_position(made::middle_of(part));
    (frame_of(model, id).times(&middle), size)
}

/// How far a box reaches from its middle along a direction of length one.
fn reach((frame, size): &Box3, along: [f32; 3]) -> f32 {
    let axes = [frame.right_vector(), frame.up_vector(), frame.back_vector()];
    let half = axes.iter().zip(size);
    half.map(|(axis, side)| (dot(*axis, along) * side).abs() / 2.0)
        .sum()
}

/// The smallest box, turned as `turned` is, that holds every one of `boxes`. `None` for
/// none.
fn around(boxes: &[Box3], turned: &CFrame) -> Option<Box3> {
    let axes = [
        turned.right_vector(),
        turned.up_vector(),
        turned.back_vector(),
    ];
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for each in boxes {
        for (at, axis) in axes.iter().enumerate() {
            let (middle, half) = (dot(each.0.position, *axis), reach(each, *axis));
            low[at] = low[at].min(middle - half);
            high[at] = high[at].max(middle + half);
        }
    }
    if boxes.is_empty() {
        return None;
    }
    let middle = scale(add(low, high), 0.5);
    let position = axes
        .iter()
        .zip(middle)
        .fold([0.0; 3], |sum, (axis, along)| add(sum, scale(*axis, along)));
    Some((turned.with_position(position), sub(high, low)))
}

/// The box that holds every part of a model, turned as its pivot is. A model with no part
/// has one of no size at its pivot.
pub fn bounding_box(model: &DataModel, id: InstanceId) -> (CFrame, [f32; 3]) {
    let boxes: Vec<Box3> = parts(model, id)
        .into_iter()
        .map(|part| part_box(model, part))
        .collect();
    let turned = set_pivot(model, id).unwrap_or(CFrame::IDENTITY);
    around(&boxes, &turned).unwrap_or((turned, [0.0; 3]))
}

/// The pivot a model was given, by its `PrimaryPart` or its `WorldPivot`.
fn set_pivot(model: &DataModel, id: InstanceId) -> Option<CFrame> {
    match primary_part(model, id) {
        Some(part) => Some(pivot(model, part)),
        None => model.read(id).cframe(WORLD_PIVOT),
    }
}

/// The pivot of a part, a model or a camera.
pub fn pivot(model: &DataModel, id: InstanceId) -> CFrame {
    let of = model.read(id);
    if of.is(CLASS) {
        return set_pivot(model, id).unwrap_or_else(|| bounding_box(model, id).0);
    }
    let offset = of.cframe("PivotOffset").unwrap_or(CFrame::IDENTITY);
    frame_of(model, id).times(&offset)
}

/// Where each part stood from the pivot when the instance was last moved, so that moving
/// it many times does not let the parts drift apart.
#[derive(Default)]
struct Placed {
    /// What the pivot came from: the primary part and its offset, or the model's own.
    basis: Option<Basis>,
    /// Each part's place from the pivot, and where that put it.
    parts: HashMap<InstanceId, (CFrame, CFrame)>,
}

type Basis = (Option<InstanceId>, CFrame);

fn basis(model: &DataModel, id: InstanceId) -> Basis {
    let part = if model.read(id).is(CLASS) {
        primary_part(model, id)
    } else {
        Some(id)
    };
    let (of, property) = match part {
        Some(part) => (part, "PivotOffset"),
        None => (id, WORLD_PIVOT),
    };
    let frame = model.read(of).cframe(property);
    (part, frame.unwrap_or(CFrame::IDENTITY))
}

/// Puts a part somewhere and tells of its `CFrame` alone, not of the views of it.
fn place(model: &mut DataModel, id: InstanceId, frame: CFrame) -> Result<(), Error> {
    let before = model.read(id).cframe("CFrame");
    if before == Some(frame) {
        return Ok(());
    }
    model.set_quietly(id, "CFrame", Value::CFrame(frame))?;
    model.fire(id, &Signal::Changed, &[Value::string("CFrame")])?;
    model.fire(id, &Signal::property_changed("CFrame"), &[])
}

/// Moves an instance, with every part and model under it, so that its pivot is at
/// `target`.
pub fn pivot_to(model: &mut DataModel, id: InstanceId, target: CFrame) -> Result<(), Error> {
    if model.read(id).is("Camera") {
        return model.set(id, "CFrame", Value::CFrame(target));
    }
    let moved = parts(model, id);
    let from = pivot(model, id).inverse();
    let kept = model.attached::<RefCell<Placed>>(id)?;
    let mut kept = kept.borrow_mut();
    let still = kept.basis == Some(basis(model, id))
        && kept.parts.len() == moved.len()
        && moved.iter().all(|part| {
            let known = kept.parts.get(part);
            known.is_some_and(|(_, at)| *at == frame_of(model, *part))
        });
    if !still {
        kept.parts.clear();
    }
    for part in moved {
        let offset = match kept.parts.get(&part) {
            Some((offset, _)) => *offset,
            None => from.times(&frame_of(model, part)),
        };
        let at = target.times(&offset);
        place(model, part, at)?;
        kept.parts.insert(part, (offset, at));
    }
    // A model that was never given a pivot of its own has one from now on. One further
    // down that was not keeps following its parts.
    for inner in model.descendants(id)? {
        if !model.read(inner).is(CLASS) {
            continue;
        }
        if let Some(own) = model.read(inner).cframe(WORLD_PIVOT) {
            let own = target.times(&from.times(&own));
            model.set(inner, WORLD_PIVOT, Value::CFrame(own))?;
        }
    }
    if model.read(id).is(CLASS) {
        model.set(id, WORLD_PIVOT, Value::CFrame(target))?;
    }
    kept.basis = Some(basis(model, id));
    Ok(())
}

/// How little two boxes may overlap and still only touch.
const TOUCHING: f32 = 1e-3;

/// How far `upper` must rise until it no longer overlaps `other`: zero if it does not now.
pub fn rise_over(upper: &Box3, other: &Box3) -> f32 {
    let axes = |(frame, _): &Box3| [frame.right_vector(), frame.up_vector(), frame.back_vector()];
    let (ours, theirs) = (axes(upper), axes(other));
    let mut directions: Vec<[f32; 3]> = ours.iter().chain(&theirs).copied().collect();
    for a in ours {
        for b in theirs {
            let between = cross(a, b);
            let long = length(between);
            if long > 1e-4 {
                directions.push(scale(between, 1.0 / long));
            }
        }
    }
    let apart = sub(upper.0.position, other.0.position);
    let mut rise = f32::INFINITY;
    for direction in directions {
        // The rises at which the two overlap along this direction lie between two values.
        let room = reach(upper, direction) + reach(other, direction) - TOUCHING;
        let now = dot(apart, direction);
        if now.abs() >= room {
            return 0.0;
        }
        let speed = direction[1];
        if speed.abs() > 1e-4 {
            rise = rise.min((room - now * speed.signum()) / speed.abs());
        }
    }
    if rise.is_finite() {
        rise + TOUCHING
    } else {
        0.0
    }
}

/// How often a model is raised over something before it is left where it is.
const MOST_RISES: usize = 256;

/// The part `Model:MoveTo` puts at its position: the primary part, or else the largest.
fn moved_part(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let volume = |part: InstanceId| {
        let size = part_box(model, part).1;
        size[0] * size[1] * size[2]
    };
    let largest = || {
        let mut best: Option<(InstanceId, f32)> = None;
        for part in parts(model, id) {
            let volume = volume(part);
            if best.is_none_or(|(_, most)| volume > most) {
                best = Some((part, volume));
            }
        }
        best.map(|(part, _)| part)
    };
    primary_part(model, id).or_else(largest)
}

/// How far a box must rise to be clear of ground that is no part, given the tree and the
/// box's frame and size.
pub type Ground<'a> = &'a dyn Fn(&DataModel, &(CFrame, [f32; 3])) -> f32;

/// Moves a model so that its primary part is at `position`, unturned, and then up until
/// nothing solid is in the way. `ground` says how far a box must rise to be clear of the
/// terrain: zero where it is.
pub fn move_to(
    model: &mut DataModel,
    id: InstanceId,
    position: [f32; 3],
    ground: Ground,
) -> Result<(), Error> {
    let now = pivot(model, id);
    let from = moved_part(model, id).map_or(now, |part| frame_of(model, part));
    let shift = CFrame::from_position(position).times(&from.inverse());
    let mut boxes: Vec<Box3> = parts(model, id)
        .into_iter()
        .map(|part| part_box(model, part))
        .map(|(frame, size)| (shift.times(&frame), size))
        .collect();

    let mut risen = 0.0;
    if let Some(workspace) = model.service("Workspace") {
        let mut others: Vec<Box3> = Vec::new();
        for other in parts(model, workspace) {
            let of = model.read(other);
            if of.flag("CanCollide", true) && model.is_descendant_of(other, id) == Ok(false) {
                others.push(part_box(model, other));
            }
        }
        for _ in 0..MOST_RISES {
            let over_parts = boxes.iter().flat_map(|own| {
                let near = others.iter().filter(move |other| {
                    let apart = sub(own.0.position, other.0.position);
                    length(apart) <= (length(own.1) + length(other.1)) / 2.0
                });
                near.map(move |other| rise_over(own, other))
            });
            let over_ground = boxes.iter().map(|own| ground(model, own));
            let rise = over_parts.chain(over_ground).fold(0.0, f32::max);
            if rise <= 0.0 {
                break;
            }
            risen += rise;
            for own in &mut boxes {
                own.0.position[1] += rise;
            }
        }
    }
    let mut target = shift.times(&now);
    target.position[1] += risen;
    pivot_to(model, id, target)
}

/// Every joint and weld that has not been destroyed, with the two parts it names.
pub fn joints(model: &DataModel) -> Vec<(InstanceId, [Option<InstanceId>; 2])> {
    let classes = model.class_db();
    let mut found = Vec::new();
    for class in classes.classes() {
        let name = class.name();
        if !JOINTS.iter().any(|joint| classes.is_a(name, joint)) {
            continue;
        }
        for id in model.instances_of(name) {
            let ends = ["Part0", "Part1"].map(|end| model.read(id).instance(end));
            found.push((id, ends));
        }
    }
    found
}

/// Destroys every joint and weld that holds a part under `id`. A `Humanoid` under it that
/// needs its neck, and had one, is left with no health.
pub fn break_joints(model: &mut DataModel, id: InstanceId) -> Result<(), Error> {
    let mut lost_neck = false;
    let within = |part: &InstanceId| *part == id || model.is_descendant_of(*part, id) == Ok(true);
    let mut held = joints(model);
    held.retain(|(_, ends)| ends.iter().flatten().any(within));
    for (joint, _) in held {
        lost_neck |= model.name(joint).is_ok_and(|name| &*name == "Neck");
        model.destroy(joint)?;
    }
    if lost_neck {
        for each in model.descendants(id)? {
            let of = model.read(each);
            if of.is(crate::humanoid::CLASS) && of.flag("RequiresNeck", true) {
                model.set(each, "Health", Value::Number(0.0))?;
            }
        }
    }
    Ok(())
}

/// Forgets each `PrimaryPart` that names no part under its model, as the engine does at the
/// next step.
pub fn forget_strays(model: &mut DataModel, models: impl IntoIterator<Item = InstanceId>) {
    for id in models {
        let named = model.read(id).instance("PrimaryPart");
        if named.is_some() && primary_part(model, id).is_none() {
            // Fails only for an instance already gone.
            let _ = model.set(id, "PrimaryPart", Value::Instance(None));
        }
    }
}
