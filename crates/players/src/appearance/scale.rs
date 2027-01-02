//! The size of an R15 body: the numbers in its `Humanoid` that say it, and the parts,
//! joints and accessories that take it.
//!
//! A body is sized from what it is now to what it should be, so the `Humanoid` and each
//! accessory remember what they were sized to.

use placewright_core::humanoid::{
    root_part, APPLIED_HEAD_SCALE as HEAD_NOW, APPLIED_SCALE as BODY_NOW,
};
use placewright_core::value::vector::mix;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

use super::{accessories, attachments, body, character_of};

/// The numbers, each with its value in a body of the usual size: in the order of
/// [`Sizes`].
pub(crate) const NUMBERS: [(&str, &str, f64); 6] = [
    ("BodyWidthScale", "WidthScale", 1.0),
    ("BodyHeightScale", "HeightScale", 1.0),
    ("BodyDepthScale", "DepthScale", 1.0),
    ("HeadScale", "HeadScale", 1.0),
    ("BodyTypeScale", "BodyTypeScale", 0.0),
    ("BodyProportionScale", "ProportionScale", 0.0),
];

/// How much taller a body is whose `BodyTypeScale` is 1, and how much narrower one whose
/// `BodyProportionScale` is 1 as well.
const TALLER: f32 = 1.25;
const NARROWER: f32 = 0.85;

/// The smallest and the largest a body is made.
const LIMITS: (f64, f64) = (0.05, 20.0);

/// What the six numbers say, in the order of [`NUMBERS`].
pub(crate) type Sizes = [f64; 6];

fn number(model: &DataModel, humanoid: InstanceId, name: &str) -> Option<InstanceId> {
    let found = model.find_first_child(humanoid, name).ok()??;
    (model.is_a(found, "NumberValue") == Ok(true)).then_some(found)
}

/// What the numbers in a `Humanoid` say. One that is missing says the usual.
pub(crate) fn sizes_of(model: &DataModel, humanoid: InstanceId) -> Sizes {
    NUMBERS.map(|(name, _, usual)| {
        let found = number(model, humanoid, name);
        found.map_or(usual, |id| model.read(id).wide_number("Value", usual))
    })
}

/// Sets the numbers in a `Humanoid`, and makes those it lacks.
pub(crate) fn set_sizes(
    model: &mut DataModel,
    humanoid: InstanceId,
    sizes: Sizes,
) -> Result<(), Error> {
    for ((name, _, _), size) in NUMBERS.into_iter().zip(sizes) {
        let id = match number(model, humanoid, name) {
            Some(id) => id,
            None => {
                let id = model.create("NumberValue")?;
                model.set(id, "Name", Value::string(name))?;
                model.set_parent(id, Some(humanoid))?;
                id
            }
        };
        model.set(id, "Value", Value::Number(size))?;
    }
    Ok(())
}

/// The size of the body along each axis, and of the head, against a usual one.
fn wanted(sizes: Sizes) -> ([f32; 3], f32) {
    let whole = |n: f64| {
        if n.is_finite() {
            n.clamp(LIMITS.0, LIMITS.1) as f32
        } else {
            1.0
        }
    };
    let share = |n: f64| if n > 0.0 { n.min(1.0) as f32 } else { 0.0 };
    let [width, height, depth, head, kind, proportion] = sizes;
    let kind = share(kind);
    let tall = mix(1.0, TALLER, kind);
    let narrow = mix(1.0, NARROWER, kind * share(proportion));
    (
        [
            whole(width) * narrow,
            whole(height) * tall,
            whole(depth) * narrow,
        ],
        whole(head),
    )
}

/// Whether the body came sized, as one saved from a running game did.
fn came_sized(model: &DataModel, character: InstanceId) -> bool {
    let limbs = body::LIMBS.iter();
    let mut parts = limbs.flat_map(|limb| body::parts_of(model, character, limb));
    parts.any(|part| matches!(model.find_first_child(part, "OriginalSize"), Ok(Some(_))))
}

fn scaled(v: [f32; 3], by: [f32; 3]) -> [f32; 3] {
    [v[0] * by[0], v[1] * by[1], v[2] * by[2]]
}

/// A size along the axes of a frame, along those of what the frame is in.
fn turned(frame: &CFrame, by: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|column| {
        let along = [0, 1, 2].map(|row| frame.rotation[row][column].abs());
        let total: f32 = along.iter().sum();
        (0..3).map(|row| along[row] * by[row]).sum::<f32>() / total.max(f32::EPSILON)
    })
}

/// Sizes a part with the attachments and the mesh on it.
pub(crate) fn size_part(
    model: &mut DataModel,
    part: InstanceId,
    by: [f32; 3],
) -> Result<(), Error> {
    if let Some(size) = model.read(part).vector("Size") {
        model.set(part, "Size", Value::Vector3(scaled(size, by)))?;
    }
    for child in model.children(part)? {
        if model.is_a(child, "Attachment")? {
            let at = attachments::frame(model, child);
            let at = at.with_position(scaled(at.position, by));
            model.set(child, "CFrame", Value::CFrame(at))?;
        } else if model.read(child).item_name("MeshType").as_deref() == Some("FileMesh") {
            if let Some(size) = model.read(child).vector("Scale") {
                model.set(child, "Scale", Value::Vector3(scaled(size, by)))?;
            }
        }
    }
    Ok(())
}

/// Moves the ends of the joints of a body, where they are on the parts that were sized.
fn move_joints(
    model: &mut DataModel,
    character: InstanceId,
    by: &[(InstanceId, [f32; 3])],
) -> Result<(), Error> {
    for joint in model.descendants(character)? {
        if !model.is_a(joint, "Motor6D")? && !model.is_a(joint, "Weld")? {
            continue;
        }
        for (part, frame) in [("Part0", "C0"), ("Part1", "C1")] {
            let on = model.read(joint).instance(part);
            let Some((_, by)) = by.iter().find(|(part, _)| Some(*part) == on) else {
                continue;
            };
            if let Some(at) = model.read(joint).cframe(frame) {
                let at = at.with_position(scaled(at.position, *by));
                model.set(joint, frame, Value::CFrame(at))?;
            }
        }
    }
    Ok(())
}

/// How high the middle of the root part stands over the soles.
fn standing(model: &DataModel, humanoid: InstanceId, root: InstanceId) -> f32 {
    let size = model.read(root).vector("Size").unwrap_or([0.0; 3]);
    model.read(humanoid).number("HipHeight", 0.0) + size[1] / 2.0
}

/// The head's own size along each axis: a head keeps its shape.
fn of_head(head: f32) -> [f32; 3] {
    [head; 3]
}

/// Whether a body takes the size that numbers in its `Humanoid` say, and has any.
pub(crate) fn is_sized(model: &DataModel, humanoid: InstanceId) -> bool {
    let read = model.read(humanoid);
    let has_number = |(name, _, _): (&str, _, _)| number(model, humanoid, name).is_some();
    read.item_name("RigType").as_deref() == Some("R15")
        && read.flag("AutomaticScalingEnabled", true)
        && NUMBERS.into_iter().any(has_number)
}

/// Brings a body to the size its numbers say, if it is to follow them.
pub(crate) fn refresh(model: &mut DataModel, humanoid: InstanceId) -> Result<(), Error> {
    let Some((character, root)) = root_part(model, humanoid) else {
        return Ok(());
    };
    let read = model.read(humanoid);
    if read.item_name("RigType").as_deref() != Some("R15")
        || !read.flag("AutomaticScalingEnabled", true)
    {
        return Ok(());
    }
    let (body, head) = wanted(sizes_of(model, humanoid));
    let known = matches!(model.set_value(humanoid, BODY_NOW), Ok(Some(_)));
    let body_now = model.read(humanoid).vector(BODY_NOW).unwrap_or([1.0; 3]);
    let head_now = model.read(humanoid).number(HEAD_NOW, 1.0);
    let same = body == body_now && head == head_now;
    if !same {
        model.set_unchecked(humanoid, BODY_NOW, Value::Vector3(body))?;
        model.set_unchecked(humanoid, HEAD_NOW, Value::Number(head.into()))?;
        if known || !came_sized(model, character) {
            let by = [0, 1, 2].map(|axis| body[axis] / body_now[axis]);
            size_body(model, humanoid, (character, root), by, head / head_now)?;
        }
    }
    size_worn(model, character, body, head)
}

fn size_body(
    model: &mut DataModel,
    humanoid: InstanceId,
    (character, root): (InstanceId, InstanceId),
    by: [f32; 3],
    head: f32,
) -> Result<(), Error> {
    let stood = standing(model, humanoid, root);
    let mut sized = vec![(root, by)];
    for limb in &body::LIMBS {
        let by = if limb.name == "Head" {
            of_head(head)
        } else {
            by
        };
        let parts = body::parts_of(model, character, limb).into_iter();
        sized.extend(parts.map(|part| (part, by)));
    }
    for (part, by) in &sized {
        size_part(model, *part, *by)?;
    }
    move_joints(model, character, &sized)?;
    let hip = model.read(humanoid).number("HipHeight", 0.0) * by[1];
    model.set(humanoid, "HipHeight", Value::Number(hip.into()))?;
    // The soles stay where they are.
    if let Some(at) = model.read(root).cframe("CFrame") {
        let [x, y, z] = at.position;
        let up = standing(model, humanoid, root) - stood;
        let at = at.with_position([x, y + up, z]);
        model.set(root, "CFrame", Value::CFrame(at))?;
    }
    placewright_rig::assemble_under(model, character);
    Ok(())
}

/// Brings what is worn to the size of what it hangs on.
fn size_worn(
    model: &mut DataModel,
    character: InstanceId,
    body: [f32; 3],
    head: f32,
) -> Result<(), Error> {
    for accessory in accessories::worn_by(model, character) {
        let Some(weld) = accessories::weld_of(model, accessory) else {
            continue;
        };
        let read = model.read(weld);
        let (Some(handle), Some(limb)) = (read.instance("Part0"), read.instance("Part1")) else {
            continue;
        };
        let wanted = if model.name(limb)?.as_ref() == "Head" {
            of_head(head)
        } else {
            body
        };
        let read = model.read(accessory);
        let now = read.vector(BODY_NOW).unwrap_or([1.0; 3]);
        if wanted == now {
            continue;
        }
        model.set_unchecked(accessory, BODY_NOW, Value::Vector3(wanted))?;
        let by = [0, 1, 2].map(|axis| wanted[axis] / now[axis]);
        // The handle may be turned on the limb.
        let on_handle = model.read(weld).cframe("C0").unwrap_or(CFrame::IDENTITY);
        let on_limb = model.read(weld).cframe("C1").unwrap_or(CFrame::IDENTITY);
        let by = turned(&(on_limb * on_handle.inverse()), by);
        size_part(model, handle, by)?;
        accessories::hang(model, character, accessory)?;
    }
    Ok(())
}

/// Sizes one part that has just joined a body of this `Humanoid` as the rest of it is.
pub(crate) fn size_newcomer(
    model: &mut DataModel,
    humanoid: InstanceId,
    part: InstanceId,
    head: bool,
) -> Result<(), Error> {
    if character_of(model, humanoid).is_none()
        || matches!(model.find_first_child(part, "OriginalSize"), Ok(Some(_)))
    {
        return Ok(());
    }
    let read = model.read(humanoid);
    let by = if head {
        of_head(read.number(HEAD_NOW, 1.0))
    } else {
        read.vector(BODY_NOW).unwrap_or([1.0; 3])
    };
    size_part(model, part, by)
}
