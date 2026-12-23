//! Attachments and constraints as the tree holds them: where an attachment is in the
//! world, and what a constraint measures between its two. Physics, the script glue and
//! the scene all read them here.

use std::rc::Rc;

use crate::value::CFrame;
use crate::{DataModel, InstanceId, Value};

/// The class of the points constraints join. A `Bone` is one.
pub const ATTACHMENT: &str = "Attachment";

/// The class every constraint between two attachments derives from.
pub const CLASS: &str = "Constraint";

/// The dot product.
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The cross product.
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `a - b`.
pub fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// A vector's length.
pub fn length(v: [f32; 3]) -> f32 {
    dot(v, v).sqrt()
}

/// The direction of a vector, or `None` for one too short to have any.
pub fn direction(v: [f32; 3]) -> Option<[f32; 3]> {
    let length = length(v);
    (length > 1e-6 && length.is_finite()).then(|| v.map(|n| n / length))
}

/// The angle from `a` to `b` about `axis`, in radians, from -π to π. Only what each has
/// across the axis counts.
pub fn angle_about(axis: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let flat = |v: [f32; 3]| {
        let along = dot(v, axis);
        [0, 1, 2].map(|i| v[i] - axis[i] * along)
    };
    let (a, b) = (flat(a), flat(b));
    dot(axis, cross(a, b)).atan2(dot(a, b))
}

/// The angle between two directions, in radians, from 0 to π.
pub fn angle_between(a: [f32; 3], b: [f32; 3]) -> f32 {
    length(cross(a, b)).atan2(dot(a, b))
}

/// A frame about whose X axis a `CylindricalConstraint` turns: its first attachment's,
/// tilted from X towards Y by the inclination, in radians.
pub fn tilted(first: &CFrame, inclination: f32) -> CFrame {
    first.times(&CFrame::from_euler_xyz_radians([
        0.0,
        0.0,
        f64::from(inclination),
    ]))
}

fn frame(model: &DataModel, id: InstanceId) -> CFrame {
    match model.get(id, "CFrame") {
        Ok(Value::CFrame(frame)) => frame,
        _ => CFrame::IDENTITY,
    }
}

/// What an attachment is on, and where it is as that sees it: a part, or `None` for one
/// in the terrain, which stands at the origin. An attachment may be in another. `None`
/// for one that is on neither.
pub fn seat(model: &DataModel, attachment: InstanceId) -> Option<(Option<InstanceId>, CFrame)> {
    if !model.is_a(attachment, ATTACHMENT).ok()? {
        return None;
    }
    let mut local = frame(model, attachment);
    let mut holder = model.parent(attachment).ok()??;
    while model.is_a(holder, ATTACHMENT).ok()? {
        local = frame(model, holder).times(&local);
        holder = model.parent(holder).ok()??;
    }
    if model.is_a(holder, "Terrain").ok()? {
        return Some((None, local));
    }
    model
        .is_a(holder, "BasePart")
        .ok()?
        .then_some((Some(holder), local))
}

/// The frame an attachment's own `CFrame` is seen from: its parent's, in world space.
fn holder_frame(model: &DataModel, attachment: InstanceId) -> CFrame {
    match model.parent(attachment) {
        Ok(Some(parent)) if model.is_a(parent, ATTACHMENT) == Ok(true) => {
            world_frame(model, parent)
        }
        Ok(Some(parent))
            if model.is_a(parent, "BasePart") == Ok(true)
                && model.is_a(parent, "Terrain") == Ok(false) =>
        {
            frame(model, parent)
        }
        _ => CFrame::IDENTITY,
    }
}

/// `Attachment.WorldCFrame`. An attachment on no part is where its `CFrame` says.
pub fn world_frame(model: &DataModel, attachment: InstanceId) -> CFrame {
    holder_frame(model, attachment).times(&frame(model, attachment))
}

/// The two attachments of a constraint, if it has both.
pub fn attachments(model: &DataModel, constraint: InstanceId) -> Option<[InstanceId; 2]> {
    let one = |name: &str| match model.get(constraint, name) {
        Ok(Value::Instance(Some(id))) if model.is_a(id, ATTACHMENT) == Ok(true) => Some(id),
        _ => None,
    };
    Some([one("Attachment0")?, one("Attachment1")?])
}

fn number(model: &DataModel, id: InstanceId, name: &str) -> f32 {
    match model.get(id, name) {
        Ok(Value::Number(n)) => n as f32,
        _ => 0.0,
    }
}

/// What a script reads from a property the tree does not store because it follows from
/// others: an attachment's place in the world, or what a constraint measures. `None`
/// for any other property.
pub fn worked_out(model: &DataModel, id: InstanceId, property: &str) -> Option<Value> {
    // By name first: every read a script makes comes this way.
    let of_attachment = matches!(
        property,
        "WorldCFrame"
            | "WorldPosition"
            | "WorldOrientation"
            | "WorldRotation"
            | "WorldAxis"
            | "WorldSecondaryAxis"
            | "TransformedCFrame"
            | "TransformedWorldCFrame"
    );
    if of_attachment {
        if model.is_a(id, ATTACHMENT) != Ok(true) {
            return None;
        }
        if property.starts_with("Transformed") {
            let Ok(Value::CFrame(transform)) = model.get(id, "Transform") else {
                return None;
            };
            let from = if property == "TransformedCFrame" {
                frame(model, id)
            } else {
                world_frame(model, id)
            };
            return Some(Value::CFrame(from.times(&transform)));
        }
        let world = world_frame(model, id);
        return Some(match property {
            "WorldCFrame" => Value::CFrame(world),
            "WorldPosition" => Value::Vector3(world.position),
            "WorldOrientation" => Value::Vector3(world.to_orientation()),
            "WorldRotation" => Value::Vector3(world.to_euler_xyz()),
            "WorldAxis" => Value::Vector3(world.right_vector()),
            _ => Value::Vector3(world.up_vector()),
        });
    }
    if property == "Active" {
        for class in ["JointInstance", "WeldConstraint"] {
            if model.is_a(id, class) == Ok(true) {
                return Some(Value::Bool(joins(model, id)));
            }
        }
    }
    if !matches!(
        property,
        "CurrentAngle"
            | "CurrentPosition"
            | "CurrentDistance"
            | "CurrentLength"
            | "WorldRotationAxis"
            | "Active"
    ) || model.is_a(id, CLASS) != Ok(true)
    {
        return None;
    }
    let both = attachments(model, id);
    if property == "Active" {
        return Some(Value::Bool(is_active(model, id, both)));
    }
    let class: Rc<str> = model.class_name(id).ok()?;
    let Some([first, second]) = both else {
        return Some(match property {
            "WorldRotationAxis" => Value::Vector3([1.0, 0.0, 0.0]),
            _ => Value::Number(0.0),
        });
    };
    let (first, second) = (world_frame(model, first), world_frame(model, second));
    let apart = minus(second.position, first.position);
    let degrees = |angle: f32| Value::Number(f64::from(angle.to_degrees()));
    let turn = |from: &CFrame| {
        degrees(angle_about(
            from.right_vector(),
            from.up_vector(),
            second.up_vector(),
        ))
    };
    let inclined = || tilted(&first, number(model, id, "InclinationAngle").to_radians());
    Some(match (property, &*class) {
        ("CurrentPosition", _) => Value::Number(f64::from(dot(apart, first.right_vector()))),
        ("CurrentDistance" | "CurrentLength", _) => Value::Number(f64::from(length(apart))),
        ("CurrentAngle", "CylindricalConstraint") => turn(&inclined()),
        ("CurrentAngle", "TorsionSpringConstraint") => {
            degrees(angle_between(first.up_vector(), second.up_vector()))
        }
        ("CurrentAngle", _) => turn(&first),
        _ => Value::Vector3(inclined().right_vector()),
    })
}

/// Whether a joint between two parts is on, in `Workspace`, and has both.
fn joins(model: &DataModel, id: InstanceId) -> bool {
    let Some(workspace) = model.service("Workspace") else {
        return false;
    };
    let inside = |id| model.is_descendant_of(id, workspace) == Ok(true);
    let part = |name: &str| match model.get(id, name) {
        Ok(Value::Instance(part)) => part.filter(|part| inside(*part)),
        _ => None,
    };
    let (one, two) = (part("Part0"), part("Part1"));
    model.get(id, "Enabled") != Ok(Value::Bool(false))
        && inside(id)
        && one.is_some()
        && two.is_some()
        && one != two
}

/// Whether a constraint does anything: on, in `Workspace`, and with what it needs.
fn is_active(model: &DataModel, id: InstanceId, both: Option<[InstanceId; 2]>) -> bool {
    let Some(workspace) = model.service("Workspace") else {
        return false;
    };
    let inside = |id| model.is_descendant_of(id, workspace) == Ok(true);
    if model.get(id, "Enabled") == Ok(Value::Bool(false)) || !inside(id) {
        return false;
    }
    let ends = match both {
        Some(both) => both.to_vec(),
        // A mover may do with one.
        None => match model.get(id, "Attachment0") {
            Ok(Value::Instance(Some(first))) if works_alone(model, id) => vec![first],
            _ => return false,
        },
    };
    let parts: Vec<_> = ends.iter().map(|end| seat(model, *end)).collect();
    parts.iter().all(Option::is_some)
        && ends.iter().all(|end| inside(*end))
        && (ends.len() == 1 || parts[0].map(|(part, _)| part) != parts[1].map(|(part, _)| part))
}

/// Whether a constraint does its work with its first attachment alone.
pub fn works_alone(model: &DataModel, id: InstanceId) -> bool {
    let is_item = |name: &str, item: u32| matches!(model.get(id, name), Ok(Value::Enum(found)) if found.value == item);
    match model.class_name(id).as_deref() {
        // `OneAttachment`.
        Ok("AlignPosition" | "AlignOrientation") => is_item("Mode", 0),
        // Not relative to `Attachment1`.
        Ok("VectorForce" | "Torque" | "LinearVelocity" | "AngularVelocity") => {
            !is_item("RelativeTo", 1)
        }
        _ => false,
    }
}

/// The `CFrame` that puts an attachment where a script sets one of its world
/// properties. `None` for a property that is not one, or a value of another type.
pub fn placed(
    model: &DataModel,
    attachment: InstanceId,
    property: &str,
    value: &Value,
) -> Option<CFrame> {
    if !property.starts_with("World") || model.is_a(attachment, ATTACHMENT) != Ok(true) {
        return None;
    }
    let now = world_frame(model, attachment);
    let wanted = match (property, value) {
        ("WorldCFrame", Value::CFrame(frame)) => *frame,
        ("WorldPosition", Value::Vector3(position)) => now.with_position(*position),
        ("WorldOrientation", Value::Vector3(degrees)) => {
            now.with_rotation_of(CFrame::from_orientation(*degrees))
        }
        ("WorldAxis", Value::Vector3(axis)) => with_axes(&now, *axis, now.up_vector()),
        ("WorldSecondaryAxis", Value::Vector3(axis)) => with_secondary(&now, *axis),
        _ => return None,
    };
    Some(holder_frame(model, attachment).inverse().times(&wanted))
}

/// The frame turned so that its X axis is `axis` and its Y axis as near `secondary` as
/// that leaves it.
pub fn with_axes(frame: &CFrame, axis: [f32; 3], secondary: [f32; 3]) -> CFrame {
    let Some(x) = direction(axis) else {
        return *frame;
    };
    let across = |v: [f32; 3]| {
        let along = dot(v, x);
        direction([0, 1, 2].map(|i| v[i] - x[i] * along))
    };
    let y = across(secondary)
        .or_else(|| across(frame.back_vector()))
        .or_else(|| across([0.0, 1.0, 0.0]))
        .or_else(|| across([0.0, 0.0, 1.0]));
    match y {
        Some(y) => CFrame::from_columns(frame.position, x, y, cross(x, y)),
        None => *frame,
    }
}

/// The frame turned about its X axis so that its Y axis is as near `secondary` as it
/// can be.
pub fn with_secondary(frame: &CFrame, secondary: [f32; 3]) -> CFrame {
    with_axes(frame, frame.right_vector(), secondary)
}

/// Every constraint that names the attachment as one of its two, in tree order:
/// `Attachment:GetConstraints()`.
pub fn constraints_of(model: &DataModel, attachment: InstanceId) -> Vec<InstanceId> {
    let named =
        |id: InstanceId, name: &str| model.get(id, name) == Ok(Value::Instance(Some(attachment)));
    model
        .descendants(model.root())
        .unwrap_or_default()
        .into_iter()
        .filter(|id| {
            model.is_a(*id, CLASS) == Ok(true)
                && (named(*id, "Attachment0") || named(*id, "Attachment1"))
        })
        .collect()
}
