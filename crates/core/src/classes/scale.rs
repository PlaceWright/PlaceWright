//! `Model:ScaleTo`: makes everything in a model larger or smaller about its pivot.
//!
//! A model keeps how large it is against how it was made, in `Scale`, which starts at 1.
//! Scaling multiplies each length under it by the change of that, and what follows from
//! lengths by a power of it, given the masses: a mass grows with the third power, so a
//! force that moves it alike with the fourth and a torque with the fifth.
//!
//! What each property was at scale 1 is remembered for as long as nothing else sets it, so
//! that a model scaled back is exactly as it was.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::classes::model::{parts, pivot, CLASS};
use crate::tree::datamodel::{DataModel, Error, InstanceId};
use crate::value::vector::{add, scale as times, sub};
use crate::value::{CFrame, NumberRange, UDim, UDim2, Value};

/// The property a model's scale is kept in.
pub const SCALE: &str = "Scale";

const FORCE: i32 = 4;
const TORQUE: i32 = 5;

/// The properties that scale, by the class that has them, each with the power of the scale
/// it goes by. A frame scales where it is and not how it is turned. A part's own place is
/// not here: it scales about the pivot.
const GEOMETRY: &[(&str, &[(&str, i32)])] = &[
    (
        "BasePart",
        &[
            ("Size", 1),
            ("PivotOffset", 1),
            ("AssemblyLinearVelocity", 1),
        ],
    ),
    ("Attachment", &[("CFrame", 1)]),
    ("Bone", &[("Transform", 1)]),
    ("JointInstance", &[("C0", 1), ("C1", 1)]),
    ("Motor6D", &[("Transform", 1)]),
    ("WeldConstraint", &[("CFrame0", 1), ("CFrame1", 1)]),
    ("DataModelMesh", &[("Offset", 1)]),
    ("FileMesh", &[("Scale", 1)]),
    (
        "ParticleEmitter",
        &[("Size", 1), ("Speed", 1), ("Acceleration", 1)],
    ),
    (
        "Beam",
        &[
            ("Width0", 1),
            ("Width1", 1),
            ("CurveSize0", 1),
            ("CurveSize1", 1),
            ("TextureLength", 1),
            ("ZOffset", 1),
        ],
    ),
    (
        "Trail",
        &[("MinLength", 1), ("MaxLength", 1), ("TextureLength", 1)],
    ),
    ("Fire", &[("Size", 1), ("Heat", 1)]),
    ("Smoke", &[("Size", 1), ("RiseVelocity", 1)]),
    ("PointLight", &[("Range", 1)]),
    ("SpotLight", &[("Range", 1)]),
    ("SurfaceLight", &[("Range", 1)]),
    (
        "Sound",
        &[("RollOffMinDistance", 1), ("RollOffMaxDistance", 1)],
    ),
    (
        "Texture",
        &[
            ("StudsPerTileU", 1),
            ("StudsPerTileV", 1),
            ("OffsetStudsU", 1),
            ("OffsetStudsV", 1),
        ],
    ),
    (
        "BillboardGui",
        &[
            ("Size", 1),
            ("StudsOffset", 1),
            ("StudsOffsetWorldSpace", 1),
            ("MaxDistance", 1),
            ("DistanceLowerLimit", 1),
            ("DistanceUpperLimit", 1),
        ],
    ),
    ("SurfaceGui", &[("PixelsPerStud", -1), ("MaxDistance", 1)]),
    ("ClickDetector", &[("MaxActivationDistance", 1)]),
    ("ProximityPrompt", &[("MaxActivationDistance", 1)]),
    ("Humanoid", &[("HipHeight", 1)]),
    (
        "RopeConstraint",
        &[
            ("Length", 1),
            ("Thickness", 1),
            ("WinchSpeed", 1),
            ("WinchTarget", 1),
            ("WinchForce", FORCE),
        ],
    ),
    ("RodConstraint", &[("Length", 1), ("Thickness", 1)]),
    (
        "SpringConstraint",
        &[
            ("FreeLength", 1),
            ("MinLength", 1),
            ("MaxLength", 1),
            ("Radius", 1),
            ("Thickness", 1),
            ("Stiffness", FORCE - 1),
            ("Damping", FORCE - 1),
            ("MaxForce", FORCE),
        ],
    ),
    (
        "SlidingBallConstraint",
        &[
            ("LowerLimit", 1),
            ("UpperLimit", 1),
            ("Velocity", 1),
            ("Speed", 1),
            ("TargetPosition", 1),
            ("Size", 1),
            ("MotorMaxForce", FORCE),
            ("ServoMaxForce", FORCE),
        ],
    ),
    (
        "CylindricalConstraint",
        &[("MotorMaxTorque", TORQUE), ("ServoMaxTorque", TORQUE)],
    ),
    (
        "HingeConstraint",
        &[
            ("Radius", 1),
            ("MotorMaxTorque", TORQUE),
            ("ServoMaxTorque", TORQUE),
        ],
    ),
    (
        "BallSocketConstraint",
        &[("Radius", 1), ("MaxFrictionTorque", TORQUE)],
    ),
    ("UniversalConstraint", &[("Radius", 1)]),
    (
        "TorsionSpringConstraint",
        &[
            ("Radius", 1),
            ("Stiffness", TORQUE),
            ("Damping", TORQUE),
            ("MaxTorque", TORQUE),
        ],
    ),
    ("VectorForce", &[("Force", FORCE)]),
    ("LineForce", &[("Magnitude", FORCE), ("MaxForce", FORCE)]),
    ("Torque", &[("Torque", TORQUE)]),
    (
        "LinearVelocity",
        &[
            ("VectorVelocity", 1),
            ("LineVelocity", 1),
            ("PlaneVelocity", 1),
            ("MaxForce", FORCE),
            ("MaxAxesForce", FORCE),
            ("MaxPlanarAxesForce", FORCE),
        ],
    ),
    ("AngularVelocity", &[("MaxTorque", TORQUE)]),
    (
        "AlignPosition",
        &[
            ("MaxForce", FORCE),
            ("MaxAxesForce", FORCE),
            ("MaxVelocity", 1),
        ],
    ),
    ("AlignOrientation", &[("MaxTorque", TORQUE)]),
];

/// What the last scaling did to something.
#[derive(Clone)]
struct Kept<T> {
    /// What it was at scale 1.
    made: T,
    /// What it became, and at which scale.
    last: T,
    scale: f32,
}

/// What each property was and became.
#[derive(Default)]
struct Remembered(HashMap<&'static str, Kept<Value>>);

fn scaled(value: &Value, by: f32) -> Option<Value> {
    let udim = |u: UDim| UDim {
        scale: u.scale * by,
        offset: u.offset,
    };
    Some(match value {
        Value::Number(n) => Value::Number(f64::from((*n * f64::from(by)) as f32)),
        Value::Vector2([x, y]) => Value::Vector2([x * by, y * by]),
        Value::Vector3(v) => Value::Vector3(times(*v, by)),
        Value::CFrame(frame) => Value::CFrame(frame.with_position(times(frame.position, by))),
        Value::NumberRange(range) => Value::NumberRange(NumberRange {
            min: range.min * by,
            max: range.max * by,
        }),
        Value::NumberSequence(points) => {
            let mut points = points.to_vec();
            for point in &mut points {
                point.value *= by;
                point.envelope *= by;
            }
            Value::NumberSequence(points.into())
        }
        // The part of a billboard's size that is in studs.
        Value::UDim2(size) => Value::UDim2(UDim2 {
            x: udim(size.x),
            y: udim(size.y),
        }),
        _ => return None,
    })
}

/// Scales one property from the scale `from` to the scale `to`.
fn scale_property(
    model: &mut DataModel,
    id: InstanceId,
    name: &'static str,
    power: i32,
    [from, to]: [f32; 2],
) -> Result<(), Error> {
    let now = match model
        .read(id)
        .stored(name)
        .or_else(|| model.read(id).value(name))
    {
        Some(now) if scaled(&now, 1.0).is_some() => now,
        _ => return Ok(()),
    };
    let kept = model.attached::<RefCell<Remembered>>(id)?;
    let known = kept.borrow().0.get(name).cloned();
    let made = match known {
        Some(kept) if kept.last == now && kept.scale == from => kept.made,
        _ => match scaled(&now, from.powi(power).recip()) {
            Some(made) => made,
            None => return Ok(()),
        },
    };
    let Some(then) = scaled(&made, to.powi(power)) else {
        return Ok(());
    };
    model.set_unchecked(id, name, then.clone())?;
    let done = Kept {
        made,
        last: then,
        scale: to,
    };
    kept.borrow_mut().0.insert(name, done);
    Ok(())
}

/// How large the model is against how it was made.
pub fn scale(model: &DataModel, id: InstanceId) -> f32 {
    model.read(id).number(SCALE, 1.0)
}

/// Where a part or a model's own pivot is, from the pivot it scales about.
#[derive(Default)]
struct Offset(Option<Kept<[f32; 3]>>);

/// Moves a frame away from `about` or towards it, as the scale goes from one to another.
fn scale_place(
    model: &mut DataModel,
    id: InstanceId,
    property: &str,
    about: &CFrame,
    [from, to]: [f32; 2],
) -> Result<(), Error> {
    let Some(frame) = model.read(id).cframe(property) else {
        return Ok(());
    };
    let offset = about.vector_to_object(sub(frame.position, about.position));
    let kept = model.attached::<RefCell<Offset>>(id)?;
    let near = |a: [f32; 3], b: [f32; 3]| {
        let far = 1e-4 * (1.0 + b.iter().fold(0.0f32, |most, n| most.max(n.abs())));
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= far)
    };
    let made = match &kept.borrow().0 {
        Some(kept) if near(offset, kept.last) && kept.scale == from => kept.made,
        _ => times(offset, from.recip()),
    };
    let then = times(made, to);
    kept.replace(Offset(Some(Kept {
        made,
        last: then,
        scale: to,
    })));
    let position = add(about.position, about.vector_to_world(then));
    model.set(id, property, Value::CFrame(frame.with_position(position)))
}

/// Makes the model `to` times as large as it was made, about its pivot.
pub fn scale_to(model: &mut DataModel, id: InstanceId, to: f32) -> Result<(), Error> {
    let from = scale(model, id);
    let about = pivot(model, id);
    let change = [from, to];
    for part in parts(model, id) {
        scale_place(model, part, "CFrame", &about, change)?;
    }
    for each in model.descendants(id)? {
        for (class, properties) in GEOMETRY {
            if model.is_a(each, class)? {
                for (name, power) in *properties {
                    scale_property(model, each, name, *power, change)?;
                }
            }
        }
        // A model inside this one is as much larger as this one is.
        if model.is_a(each, CLASS)? {
            scale_place(model, each, "WorldPivot", &about, change)?;
            let inner = scale(model, each) * to / from;
            model.set_unchecked(each, SCALE, Value::Number(f64::from(inner)))?;
        }
    }
    model.set_unchecked(id, SCALE, Value::Number(f64::from(to)))
}
