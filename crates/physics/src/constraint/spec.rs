//! What each constraint asks for, as numbers: angles in radians, axes as the
//! attachments have them.

use placewright_core::constraint;
use placewright_core::value::vector::direction;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Reader};

use crate::world::BodyId;

/// Where one end of a constraint is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct End {
    /// What it is on; `None` for the world itself.
    pub(crate) body: Option<BodyId>,
    /// Its frame as that body sees it, or in world space.
    pub(crate) local: CFrame,
}

/// One constraint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spec {
    /// Its two attachments. One that needs only the first has the world as the second.
    pub(crate) ends: [End; 2],
    pub(crate) kind: Kind,
}

/// What moves one axis of a joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Actuator {
    None,
    Motor {
        velocity: f32,
        max_force: f32,
        acceleration: f32,
    },
    Servo {
        target: f32,
        speed: f32,
        max_force: f32,
        responsiveness: f32,
    },
}

/// The one free axis of a hinge, a slider or a cylinder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Axle {
    pub(crate) actuator: Actuator,
    pub(crate) limits: Option<[f32; 2]>,
    pub(crate) restitution: f32,
}

/// Whose axes a vector is along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Relative {
    First,
    Second,
    World,
}

/// The most a mover may push with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Limit {
    None,
    /// Altogether.
    Magnitude(f32),
    /// Along each axis of a frame.
    PerAxis([f32; 3], Relative),
}

/// What an `AlignOrientation` lines up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Align {
    All,
    Parallel,
    Perpendicular,
    /// The first axis points at the second attachment, or at a place.
    LookAt(Option<[f32; 3]>),
}

/// The directions a `LinearVelocity` drives along, with the speed along each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drive {
    Vector([f32; 3]),
    Line([f32; 3], f32),
    Plane([[f32; 3]; 2], [f32; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Winch {
    pub(crate) target: f32,
    pub(crate) speed: f32,
    pub(crate) force: f32,
    pub(crate) responsiveness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    BallSocket {
        cone: Option<f32>,
        twist: Option<[f32; 2]>,
        restitution: f32,
        friction: f32,
    },
    Hinge(Axle),
    Prismatic(Axle),
    Cylindrical {
        slide: Axle,
        turn: Axle,
        inclination: f32,
    },
    Universal {
        cone: Option<f32>,
        restitution: f32,
    },
    Plane,
    Rod {
        length: f32,
        cones: Option<[f32; 2]>,
    },
    Rope {
        length: f32,
        restitution: f32,
        winch: Option<Winch>,
    },
    Spring {
        free: f32,
        stiffness: f32,
        damping: f32,
        max_force: f32,
        limits: Option<[f32; 2]>,
    },
    TorsionSpring {
        stiffness: f32,
        damping: f32,
        max_torque: f32,
        cone: Option<f32>,
        restitution: f32,
    },
    LineForce {
        magnitude: f32,
        max_force: f32,
        inverse_square: bool,
        at_centre: bool,
        reaction: bool,
    },
    VectorForce {
        force: [f32; 3],
        relative: Relative,
        at_centre: bool,
    },
    Torque {
        torque: [f32; 3],
        relative: Relative,
    },
    AlignPosition {
        /// The goal in world space; `None` for the second attachment.
        goal: Option<[f32; 3]>,
        rigid: bool,
        limit: Limit,
        max_velocity: f32,
        responsiveness: f32,
        at_centre: bool,
        reaction: bool,
    },
    AlignOrientation {
        goal: Option<CFrame>,
        align: Align,
        rigid: bool,
        max_torque: f32,
        max_velocity: f32,
        responsiveness: f32,
        reaction: bool,
    },
    LinearVelocity {
        drive: Drive,
        relative: Relative,
        limit: Limit,
        reaction: bool,
    },
    AngularVelocity {
        velocity: [f32; 3],
        relative: Relative,
        max_torque: f32,
        reaction: bool,
    },
    Animation {
        transform: CFrame,
        /// The frequency, damping ratio and most force of the pull along the axes,
        /// then about them.
        linear: [f32; 3],
        angular: [f32; 3],
    },
}

/// A force, a speed, an angle or a length, 0 where none is given. One may be infinite:
/// a force or a speed that nothing limits is.
fn amount(read: Reader<'_>, name: &str) -> f32 {
    read.number_or_infinite(name, 0.0)
}

fn relative(read: Reader<'_>, name: &str) -> Relative {
    match read.item(name, 0) {
        0 => Relative::First,
        1 => Relative::Second,
        _ => Relative::World,
    }
}

/// Two numbers, the lesser first, times `scale`, if the flag says they count.
fn limits(read: Reader<'_>, on: &str, low: &str, high: &str, scale: f32) -> Option<[f32; 2]> {
    let (low, high) = (amount(read, low) * scale, amount(read, high) * scale);
    read.flag(on, false)
        .then_some([low.min(high), low.max(high)])
}

fn cone(read: Reader<'_>, on: &str, angle: &str) -> Option<f32> {
    read.flag(on, false)
        .then(|| amount(read, angle).to_radians().max(0.0))
}

fn restitution(read: Reader<'_>, name: &str) -> f32 {
    amount(read, name).clamp(0.0, 1.0)
}

/// The axle that turns, of a hinge or a cylinder.
fn turning(read: Reader<'_>, actuator: &str, acceleration: &str, on: &str, bounce: &str) -> Axle {
    Axle {
        actuator: match read.item(actuator, 0) {
            1 => Actuator::Motor {
                velocity: amount(read, "AngularVelocity"),
                max_force: amount(read, "MotorMaxTorque"),
                acceleration: amount(read, acceleration),
            },
            2 => Actuator::Servo {
                target: amount(read, "TargetAngle").to_radians(),
                speed: amount(read, "AngularSpeed").abs(),
                max_force: amount(read, "ServoMaxTorque"),
                responsiveness: amount(read, "AngularResponsiveness"),
            },
            _ => Actuator::None,
        },
        limits: limits(read, on, "LowerAngle", "UpperAngle", 1f32.to_radians()),
        restitution: restitution(read, bounce),
    }
}

/// The axle that slides.
fn sliding(read: Reader<'_>) -> Axle {
    Axle {
        actuator: match read.item("ActuatorType", 0) {
            1 => Actuator::Motor {
                velocity: amount(read, "Velocity"),
                max_force: amount(read, "MotorMaxForce"),
                acceleration: amount(read, "MotorMaxAcceleration"),
            },
            2 => Actuator::Servo {
                target: amount(read, "TargetPosition"),
                speed: amount(read, "Speed").abs(),
                max_force: amount(read, "ServoMaxForce"),
                responsiveness: amount(read, "LinearResponsiveness"),
            },
            _ => Actuator::None,
        },
        limits: limits(read, "LimitsEnabled", "LowerLimit", "UpperLimit", 1.0),
        restitution: restitution(read, "Restitution"),
    }
}

/// The classes that are read here.
pub(crate) const CLASSES: [&str; 18] = [
    "BallSocketConstraint",
    "HingeConstraint",
    "PrismaticConstraint",
    "CylindricalConstraint",
    "UniversalConstraint",
    "PlaneConstraint",
    "RodConstraint",
    "RopeConstraint",
    "SpringConstraint",
    "TorsionSpringConstraint",
    "LineForce",
    "VectorForce",
    "Torque",
    "AlignPosition",
    "AlignOrientation",
    "LinearVelocity",
    "AngularVelocity",
    "AnimationConstraint",
];

/// What a constraint's own properties say.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    kind: Kind,
    attachments: [Option<InstanceId>; 2],
    /// Whether it needs only the first attachment.
    alone: bool,
}

/// Reads the properties of a constraint, if it is one that moves parts and is enabled.
pub(crate) fn asked(model: &DataModel, id: InstanceId, class: &str) -> Option<Asked> {
    let read = model.read(id);
    // The class first: most instances are no constraint.
    let kind = match class {
        "BallSocketConstraint" => Kind::BallSocket {
            cone: cone(read, "LimitsEnabled", "UpperAngle"),
            twist: limits(
                read,
                "TwistLimitsEnabled",
                "TwistLowerAngle",
                "TwistUpperAngle",
                1f32.to_radians(),
            )
            .filter(|_| read.flag("LimitsEnabled", false)),
            restitution: restitution(read, "Restitution"),
            friction: amount(read, "MaxFrictionTorque"),
        },
        "HingeConstraint" => Kind::Hinge(turning(
            read,
            "ActuatorType",
            "MotorMaxAcceleration",
            "LimitsEnabled",
            "Restitution",
        )),
        "PrismaticConstraint" => Kind::Prismatic(sliding(read)),
        "CylindricalConstraint" => Kind::Cylindrical {
            slide: sliding(read),
            turn: turning(
                read,
                "AngularActuatorType",
                "MotorMaxAngularAcceleration",
                "AngularLimitsEnabled",
                "AngularRestitution",
            ),
            inclination: amount(read, "InclinationAngle").to_radians(),
        },
        "UniversalConstraint" => Kind::Universal {
            cone: cone(read, "LimitsEnabled", "MaxAngle"),
            restitution: restitution(read, "Restitution"),
        },
        "PlaneConstraint" | "Plane" => Kind::Plane,
        "RodConstraint" => Kind::Rod {
            length: amount(read, "Length").max(0.0),
            cones: read.flag("LimitsEnabled", false).then(|| {
                ["LimitAngle0", "LimitAngle1"].map(|name| amount(read, name).to_radians().max(0.0))
            }),
        },
        "RopeConstraint" => Kind::Rope {
            length: amount(read, "Length").max(0.0),
            restitution: restitution(read, "Restitution"),
            winch: read.flag("WinchEnabled", false).then(|| Winch {
                target: amount(read, "WinchTarget").max(0.0),
                speed: amount(read, "WinchSpeed").abs(),
                force: amount(read, "WinchForce"),
                responsiveness: amount(read, "WinchResponsiveness"),
            }),
        },
        "SpringConstraint" => Kind::Spring {
            free: amount(read, "FreeLength"),
            stiffness: amount(read, "Stiffness").max(0.0),
            damping: amount(read, "Damping").max(0.0),
            max_force: amount(read, "MaxForce"),
            limits: limits(read, "LimitsEnabled", "MinLength", "MaxLength", 1.0),
        },
        "TorsionSpringConstraint" => Kind::TorsionSpring {
            stiffness: amount(read, "Stiffness").max(0.0),
            damping: amount(read, "Damping").max(0.0),
            max_torque: amount(read, "MaxTorque"),
            cone: cone(read, "LimitsEnabled", "MaxAngle"),
            restitution: restitution(read, "Restitution"),
        },
        "LineForce" => Kind::LineForce {
            magnitude: amount(read, "Magnitude"),
            max_force: amount(read, "MaxForce"),
            inverse_square: read.flag("InverseSquareLaw", false),
            at_centre: read.flag("ApplyAtCenterOfMass", false),
            reaction: read.flag("ReactionForceEnabled", false),
        },
        "VectorForce" => Kind::VectorForce {
            force: read.vector("Force").unwrap_or_default(),
            relative: relative(read, "RelativeTo"),
            at_centre: read.flag("ApplyAtCenterOfMass", false),
        },
        "Torque" => Kind::Torque {
            torque: read.vector("Torque").unwrap_or_default(),
            relative: relative(read, "RelativeTo"),
        },
        "AlignPosition" => Kind::AlignPosition {
            goal: (read.item("Mode", 0) == 0).then(|| read.vector("Position").unwrap_or_default()),
            rigid: read.flag("RigidityEnabled", false),
            limit: if read.item("ForceLimitMode", 0) == 1 {
                Limit::PerAxis(
                    read.vector("MaxAxesForce").unwrap_or_default(),
                    relative(read, "ForceRelativeTo"),
                )
            } else {
                Limit::Magnitude(amount(read, "MaxForce"))
            },
            max_velocity: amount(read, "MaxVelocity"),
            responsiveness: amount(read, "Responsiveness"),
            at_centre: read.flag("ApplyAtCenterOfMass", false),
            reaction: read.flag("ReactionForceEnabled", false),
        },
        "AlignOrientation" => {
            let one = read.item("Mode", 0) == 0;
            Kind::AlignOrientation {
                goal: one.then(|| read.cframe("CFrame").unwrap_or(CFrame::IDENTITY)),
                align: match read.item("AlignType", 0) {
                    0 | 2 => Align::Parallel,
                    1 | 3 => Align::Perpendicular,
                    4 => Align::LookAt(
                        one.then(|| read.vector("LookAtPosition").unwrap_or_default()),
                    ),
                    _ if read.flag("PrimaryAxisOnly", false) => Align::Parallel,
                    _ => Align::All,
                },
                rigid: read.flag("RigidityEnabled", false),
                max_torque: amount(read, "MaxTorque"),
                max_velocity: amount(read, "MaxAngularVelocity"),
                responsiveness: amount(read, "Responsiveness"),
                reaction: read.flag("ReactionTorqueEnabled", false),
            }
        }
        "LinearVelocity" => {
            let relative = relative(read, "RelativeTo");
            // Seen from an attachment, the plane is that of its own first two axes.
            let axes = match relative {
                Relative::World => {
                    let first = direction(read.vector("PrimaryTangentAxis").unwrap_or_default())
                        .unwrap_or([1.0, 0.0, 0.0]);
                    let second = read.vector("SecondaryTangentAxis").unwrap_or_default();
                    let frame = constraint::with_axes(&CFrame::IDENTITY, first, second);
                    [frame.right_vector(), frame.up_vector()]
                }
                _ => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            };
            let drive = match read.item("VelocityConstraintMode", 0) {
                0 => Drive::Line(
                    direction(read.vector("LineDirection").unwrap_or_default())?,
                    amount(read, "LineVelocity"),
                ),
                1 => Drive::Plane(axes, read.pair("PlaneVelocity").unwrap_or_default()),
                _ => Drive::Vector(read.vector("VectorVelocity").unwrap_or_default()),
            };
            Kind::LinearVelocity {
                drive,
                relative,
                limit: if !read.flag("ForceLimitsEnabled", false) {
                    Limit::None
                } else if read.item("ForceLimitMode", 0) == 1 {
                    let most = match drive {
                        Drive::Vector(_) => read.vector("MaxAxesForce").unwrap_or_default(),
                        Drive::Line(..) => [amount(read, "MaxForce"); 3],
                        Drive::Plane(..) => {
                            let [x, y] = read.pair("MaxPlanarAxesForce").unwrap_or_default();
                            [x, y, 0.0]
                        }
                    };
                    Limit::PerAxis(most, relative)
                } else {
                    Limit::Magnitude(amount(read, "MaxForce"))
                },
                reaction: read.flag("ReactionForceEnabled", false),
            }
        }
        "AngularVelocity" => Kind::AngularVelocity {
            velocity: read.vector("AngularVelocity").unwrap_or_default(),
            relative: relative(read, "RelativeTo"),
            max_torque: amount(read, "MaxTorque"),
            reaction: read.flag("ReactionTorqueEnabled", false),
        },
        // One that is kinematic is a weld.
        "AnimationConstraint" if !read.flag("IsKinematic", false) => {
            // A strength of 1 is 60 swings a second.
            let frequency = |name: &str| amount(read, name).max(0.0) * 60.0 * std::f32::consts::TAU;
            Kind::Animation {
                transform: read.cframe("Transform").unwrap_or(CFrame::IDENTITY),
                linear: [
                    frequency("LinearStrength"),
                    amount(read, "LinearDamping").max(0.0),
                    amount(read, "MaxForce"),
                ],
                angular: [
                    frequency("AngularStrength"),
                    amount(read, "AngularDamping").max(0.0),
                    amount(read, "MaxTorque"),
                ],
            }
        }
        _ => return None,
    };
    if !read.flag("Enabled", true) {
        return None;
    }
    Some(Asked {
        kind,
        attachments: [read.instance("Attachment0"), read.instance("Attachment1")],
        alone: constraint::works_alone(model, id),
    })
}

/// A constraint at work, if it has the attachments it needs. `end` says what an
/// attachment is on.
pub(crate) fn spec(asked: &Asked, end: &dyn Fn(InstanceId) -> Option<End>) -> Option<Spec> {
    let [first, second] = asked.attachments.map(|attachment| attachment.and_then(end));
    let first = first?;
    let second = match second {
        Some(second) => second,
        None if asked.alone => End {
            body: None,
            local: CFrame::IDENTITY,
        },
        None => return None,
    };
    // Two attachments of one part hold nothing to anything.
    let same = first.body.is_some() && first.body == second.body;
    (!same || asked.alone).then_some(Spec {
        ends: [first, second],
        kind: asked.kind,
    })
}
