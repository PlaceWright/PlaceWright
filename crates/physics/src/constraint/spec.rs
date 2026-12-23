//! What each constraint asks for, as numbers: angles in radians, axes as the
//! attachments have them.

use placewright_core::constraint;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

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

/// Reads one instance's properties.
struct Read<'a> {
    model: &'a DataModel,
    id: InstanceId,
}

impl Read<'_> {
    fn number(&self, name: &str) -> f32 {
        match self.model.get(self.id, name) {
            Ok(Value::Number(n)) if !n.is_nan() => n as f32,
            _ => 0.0,
        }
    }

    fn flag(&self, name: &str) -> bool {
        self.model.get(self.id, name) == Ok(Value::Bool(true))
    }

    fn item(&self, name: &str) -> u32 {
        match self.model.get(self.id, name) {
            Ok(Value::Enum(item)) => item.value,
            _ => 0,
        }
    }

    fn vector(&self, name: &str) -> [f32; 3] {
        match self.model.get(self.id, name) {
            Ok(Value::Vector3(v)) => v,
            _ => [0.0; 3],
        }
    }

    fn pair(&self, name: &str) -> [f32; 2] {
        match self.model.get(self.id, name) {
            Ok(Value::Vector2(v)) => v,
            _ => [0.0; 2],
        }
    }

    fn frame(&self, name: &str) -> CFrame {
        match self.model.get(self.id, name) {
            Ok(Value::CFrame(frame)) => frame,
            _ => CFrame::IDENTITY,
        }
    }

    fn relative(&self, name: &str) -> Relative {
        match self.item(name) {
            0 => Relative::First,
            1 => Relative::Second,
            _ => Relative::World,
        }
    }

    /// Two numbers, the lesser first, times `scale`, if the flag says they count.
    fn limits(&self, on: &str, low: &str, high: &str, scale: f32) -> Option<[f32; 2]> {
        let (low, high) = (self.number(low) * scale, self.number(high) * scale);
        self.flag(on).then_some([low.min(high), low.max(high)])
    }

    fn cone(&self, on: &str, angle: &str) -> Option<f32> {
        self.flag(on)
            .then(|| self.number(angle).to_radians().max(0.0))
    }

    fn restitution(&self, name: &str) -> f32 {
        self.number(name).clamp(0.0, 1.0)
    }

    /// The axle that turns, of a hinge or a cylinder.
    fn turning(&self, actuator: &str, acceleration: &str, on: &str, restitution: &str) -> Axle {
        Axle {
            actuator: match self.item(actuator) {
                1 => Actuator::Motor {
                    velocity: self.number("AngularVelocity"),
                    max_force: self.number("MotorMaxTorque"),
                    acceleration: self.number(acceleration),
                },
                2 => Actuator::Servo {
                    target: self.number("TargetAngle").to_radians(),
                    speed: self.number("AngularSpeed").abs(),
                    max_force: self.number("ServoMaxTorque"),
                    responsiveness: self.number("AngularResponsiveness"),
                },
                _ => Actuator::None,
            },
            limits: self.limits(on, "LowerAngle", "UpperAngle", 1f32.to_radians()),
            restitution: self.restitution(restitution),
        }
    }

    /// The axle that slides.
    fn sliding(&self) -> Axle {
        Axle {
            actuator: match self.item("ActuatorType") {
                1 => Actuator::Motor {
                    velocity: self.number("Velocity"),
                    max_force: self.number("MotorMaxForce"),
                    acceleration: self.number("MotorMaxAcceleration"),
                },
                2 => Actuator::Servo {
                    target: self.number("TargetPosition"),
                    speed: self.number("Speed").abs(),
                    max_force: self.number("ServoMaxForce"),
                    responsiveness: self.number("LinearResponsiveness"),
                },
                _ => Actuator::None,
            },
            limits: self.limits("LimitsEnabled", "LowerLimit", "UpperLimit", 1.0),
            restitution: self.restitution("Restitution"),
        }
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
    let read = Read { model, id };
    // The class first: most instances are no constraint.
    let kind = match class {
        "BallSocketConstraint" => Kind::BallSocket {
            cone: read.cone("LimitsEnabled", "UpperAngle"),
            twist: read
                .limits(
                    "TwistLimitsEnabled",
                    "TwistLowerAngle",
                    "TwistUpperAngle",
                    1f32.to_radians(),
                )
                .filter(|_| read.flag("LimitsEnabled")),
            restitution: read.restitution("Restitution"),
            friction: read.number("MaxFrictionTorque"),
        },
        "HingeConstraint" => Kind::Hinge(read.turning(
            "ActuatorType",
            "MotorMaxAcceleration",
            "LimitsEnabled",
            "Restitution",
        )),
        "PrismaticConstraint" => Kind::Prismatic(read.sliding()),
        "CylindricalConstraint" => Kind::Cylindrical {
            slide: read.sliding(),
            turn: read.turning(
                "AngularActuatorType",
                "MotorMaxAngularAcceleration",
                "AngularLimitsEnabled",
                "AngularRestitution",
            ),
            inclination: read.number("InclinationAngle").to_radians(),
        },
        "UniversalConstraint" => Kind::Universal {
            cone: read.cone("LimitsEnabled", "MaxAngle"),
            restitution: read.restitution("Restitution"),
        },
        "PlaneConstraint" | "Plane" => Kind::Plane,
        "RodConstraint" => Kind::Rod {
            length: read.number("Length").max(0.0),
            cones: read.flag("LimitsEnabled").then(|| {
                ["LimitAngle0", "LimitAngle1"].map(|name| read.number(name).to_radians().max(0.0))
            }),
        },
        "RopeConstraint" => Kind::Rope {
            length: read.number("Length").max(0.0),
            restitution: read.restitution("Restitution"),
            winch: read.flag("WinchEnabled").then(|| Winch {
                target: read.number("WinchTarget").max(0.0),
                speed: read.number("WinchSpeed").abs(),
                force: read.number("WinchForce"),
                responsiveness: read.number("WinchResponsiveness"),
            }),
        },
        "SpringConstraint" => Kind::Spring {
            free: read.number("FreeLength"),
            stiffness: read.number("Stiffness").max(0.0),
            damping: read.number("Damping").max(0.0),
            max_force: read.number("MaxForce"),
            limits: read.limits("LimitsEnabled", "MinLength", "MaxLength", 1.0),
        },
        "TorsionSpringConstraint" => Kind::TorsionSpring {
            stiffness: read.number("Stiffness").max(0.0),
            damping: read.number("Damping").max(0.0),
            max_torque: read.number("MaxTorque"),
            cone: read.cone("LimitsEnabled", "MaxAngle"),
            restitution: read.restitution("Restitution"),
        },
        "LineForce" => Kind::LineForce {
            magnitude: read.number("Magnitude"),
            max_force: read.number("MaxForce"),
            inverse_square: read.flag("InverseSquareLaw"),
            at_centre: read.flag("ApplyAtCenterOfMass"),
            reaction: read.flag("ReactionForceEnabled"),
        },
        "VectorForce" => Kind::VectorForce {
            force: read.vector("Force"),
            relative: read.relative("RelativeTo"),
            at_centre: read.flag("ApplyAtCenterOfMass"),
        },
        "Torque" => Kind::Torque {
            torque: read.vector("Torque"),
            relative: read.relative("RelativeTo"),
        },
        "AlignPosition" => Kind::AlignPosition {
            goal: (read.item("Mode") == 0).then(|| read.vector("Position")),
            rigid: read.flag("RigidityEnabled"),
            limit: if read.item("ForceLimitMode") == 1 {
                Limit::PerAxis(
                    read.vector("MaxAxesForce"),
                    read.relative("ForceRelativeTo"),
                )
            } else {
                Limit::Magnitude(read.number("MaxForce"))
            },
            max_velocity: read.number("MaxVelocity"),
            responsiveness: read.number("Responsiveness"),
            at_centre: read.flag("ApplyAtCenterOfMass"),
            reaction: read.flag("ReactionForceEnabled"),
        },
        "AlignOrientation" => {
            let one = read.item("Mode") == 0;
            Kind::AlignOrientation {
                goal: one.then(|| read.frame("CFrame")),
                align: match read.item("AlignType") {
                    0 | 2 => Align::Parallel,
                    1 | 3 => Align::Perpendicular,
                    4 => Align::LookAt(one.then(|| read.vector("LookAtPosition"))),
                    _ if read.flag("PrimaryAxisOnly") => Align::Parallel,
                    _ => Align::All,
                },
                rigid: read.flag("RigidityEnabled"),
                max_torque: read.number("MaxTorque"),
                max_velocity: read.number("MaxAngularVelocity"),
                responsiveness: read.number("Responsiveness"),
                reaction: read.flag("ReactionTorqueEnabled"),
            }
        }
        "LinearVelocity" => {
            let relative = read.relative("RelativeTo");
            // Seen from an attachment, the plane is that of its own first two axes.
            let axes = match relative {
                Relative::World => {
                    let first = constraint::direction(read.vector("PrimaryTangentAxis"))
                        .unwrap_or([1.0, 0.0, 0.0]);
                    let second = read.vector("SecondaryTangentAxis");
                    let frame = constraint::with_axes(&CFrame::IDENTITY, first, second);
                    [frame.right_vector(), frame.up_vector()]
                }
                _ => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            };
            let drive = match read.item("VelocityConstraintMode") {
                0 => Drive::Line(
                    constraint::direction(read.vector("LineDirection"))?,
                    read.number("LineVelocity"),
                ),
                1 => Drive::Plane(axes, read.pair("PlaneVelocity")),
                _ => Drive::Vector(read.vector("VectorVelocity")),
            };
            Kind::LinearVelocity {
                drive,
                relative,
                limit: if !read.flag("ForceLimitsEnabled") {
                    Limit::None
                } else if read.item("ForceLimitMode") == 1 {
                    let most = match drive {
                        Drive::Vector(_) => read.vector("MaxAxesForce"),
                        Drive::Line(..) => [read.number("MaxForce"); 3],
                        Drive::Plane(..) => {
                            let [x, y] = read.pair("MaxPlanarAxesForce");
                            [x, y, 0.0]
                        }
                    };
                    Limit::PerAxis(most, relative)
                } else {
                    Limit::Magnitude(read.number("MaxForce"))
                },
                reaction: read.flag("ReactionForceEnabled"),
            }
        }
        "AngularVelocity" => Kind::AngularVelocity {
            velocity: read.vector("AngularVelocity"),
            relative: read.relative("RelativeTo"),
            max_torque: read.number("MaxTorque"),
            reaction: read.flag("ReactionTorqueEnabled"),
        },
        // One that is kinematic is a weld.
        "AnimationConstraint" if !read.flag("IsKinematic") => {
            // A strength of 1 is 60 swings a second.
            let frequency = |name: &str| read.number(name).max(0.0) * 60.0 * std::f32::consts::TAU;
            Kind::Animation {
                transform: read.frame("Transform"),
                linear: [
                    frequency("LinearStrength"),
                    read.number("LinearDamping").max(0.0),
                    read.number("MaxForce"),
                ],
                angular: [
                    frequency("AngularStrength"),
                    read.number("AngularDamping").max(0.0),
                    read.number("MaxTorque"),
                ],
            }
        }
        _ => return None,
    };
    if model.get(id, "Enabled") == Ok(Value::Bool(false)) {
        return None;
    }
    let named = |name: &str| match model.get(id, name) {
        Ok(Value::Instance(attachment)) => attachment,
        _ => None,
    };
    Some(Asked {
        kind,
        attachments: [named("Attachment0"), named("Attachment1")],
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
