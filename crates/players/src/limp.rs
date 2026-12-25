//! Letting a dead character go limp: each joint an animation moved is switched off, and
//! a ball socket that turns about as far as a body's does holds its part instead.

use std::collections::BTreeMap;

use placewright_core::humanoid::{ROOT_PART_NAME, ROOT_VELOCITY};
use placewright_core::value::vector::{direction, scale};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

const PART_CLASS: &str = "BasePart";
const MOTOR_CLASS: &str = "Motor6D";

/// The torque with which a joint resists turning, so that limbs come to rest.
const FRICTION: f64 = 12.0;

/// How far a joint turns, in degrees.
struct Reach {
    /// How far from the middle of its reach the part may swing.
    cone: f64,
    /// Where that middle is from the rest pose: turned about the X and the Z axis. A
    /// knee bends one way only, so its middle is half bent.
    middle: [f64; 2],
    /// How far it may turn about its own length, each way.
    twist: f64,
}

/// The reach of the joint that holds the part of this name.
fn reach(part: &str) -> Reach {
    let (part, out) = match (part.strip_prefix("Left"), part.strip_prefix("Right")) {
        (Some(part), _) => (part, -1.0),
        (_, Some(part)) => (part, 1.0),
        _ => (part, 0.0),
    };
    let (cone, middle, twist) = match part {
        "Head" => (45.0, [0.0, 0.0], 40.0),
        "UpperTorso" => (30.0, [0.0, 0.0], 20.0),
        "UpperArm" => (75.0, [20.0, 60.0 * out], 45.0),
        "LowerArm" => (65.0, [60.0, 0.0], 30.0),
        "UpperLeg" => (55.0, [30.0, 5.0 * out], 20.0),
        "LowerLeg" => (65.0, [-60.0, 0.0], 10.0),
        _ => (35.0, [0.0, 0.0], 15.0),
    };
    Reach {
        cone,
        middle,
        twist,
    }
}

/// An enabled motor between two parts.
struct Motor {
    id: InstanceId,
    parts: [InstanceId; 2],
}

fn motors(model: &DataModel, character: InstanceId) -> Vec<Motor> {
    let all = model.descendants(character).unwrap_or_default();
    all.into_iter()
        .filter_map(|id| {
            let read = model.read(id);
            if !read.is(MOTOR_CLASS) || !read.flag("Enabled", true) {
                return None;
            }
            let part = |name| read.instance_of(name, PART_CLASS);
            let parts = [part("Part0")?, part("Part1")?];
            (parts[0] != parts[1]).then_some(Motor { id, parts })
        })
        .collect()
}

/// Whether a dead character goes limp: a player's R15 one that is not the place's own
/// `StarterCharacter`. Any other with `Motor6D`s stays whole, as such a body does on
/// Roblox, where only the joints of its own avatars let go; a game may be playing an
/// animation of its own of the death.
pub(crate) fn goes_limp(model: &DataModel, character: InstanceId, humanoid: InstanceId) -> bool {
    let r15 = (model.class_db().enum_item("HumanoidRigType", "R15"))
        .map(|item| Value::enum_item("HumanoidRigType", item.value));
    if model.get(humanoid, "RigType").ok() != r15 {
        return false;
    }
    let own = model
        .service("StarterPlayer")
        .and_then(|starter| model.find_first_child(starter, "StarterCharacter").ok()?);
    let players = model.service("Players");
    let players = players.and_then(|players| model.children(players).ok());
    own.is_none()
        && (players.unwrap_or_default().into_iter())
            .any(|player| model.read(player).instance("Character") == Some(character))
}

/// Lets a character go limp. Its motors stay in the tree, switched off.
pub(crate) fn go_limp(
    model: &mut DataModel,
    character: InstanceId,
    root: InstanceId,
) -> Result<(), Error> {
    let motors = motors(model, character);
    let velocity = model.read(root).finite_vector(ROOT_VELOCITY);
    let velocity = Value::Vector3(velocity.unwrap_or_default());
    for motor in &motors {
        loosen(model, motor)?;
        let part = motor.parts[1];
        // What moved as one goes on as it was going.
        model.set_quietly(part, ROOT_VELOCITY, velocity.clone())?;
        model.set(part, "CanCollide", Value::Bool(true))?;
    }
    for [one, two] in near(&motors) {
        let apart = model.create("NoCollisionConstraint")?;
        model.set(apart, "Part0", Value::Instance(Some(one)))?;
        model.set(apart, "Part1", Value::Instance(Some(two)))?;
        model.set_parent(apart, Some(one))?;
    }
    Ok(())
}

/// Puts a ball socket in a motor's place, or a rigid joint if it holds the body to its
/// root part.
fn loosen(model: &mut DataModel, motor: &Motor) -> Result<(), Error> {
    let [parent, child] = motor.parts;
    let read = model.read(motor.id);
    let frame = |name| read.cframe(name).unwrap_or(CFrame::IDENTITY);
    let [c0, c1, posed] = ["C0", "C1", "Transform"].map(frame);
    let whole = model.name(parent)?.as_ref() == ROOT_PART_NAME;
    let name = model.name(motor.id)?;
    let reach = reach(&model.name(child)?);

    let class = if whole {
        "RigidConstraint"
    } else {
        "BallSocketConstraint"
    };
    let joint = model.create(class)?;
    model.set(joint, "Name", Value::string(&*name))?;
    let seats = if whole {
        [c0.times(&posed), c1]
    } else {
        // Its cone is about the X axis of its attachments: the way the part points.
        let along = direction(scale(c1.position, -1.0)).unwrap_or([0.0, -1.0, 0.0]);
        let along = CFrame::between_directions([1.0, 0.0, 0.0], c1.vector_to_object(along));
        let [x, z] = reach.middle.map(f64::to_radians);
        let middle = CFrame::from_euler_xyz_radians([x, 0.0, z]);
        for (name, value) in [
            ("UpperAngle", reach.cone),
            ("TwistLowerAngle", -reach.twist),
            ("TwistUpperAngle", reach.twist),
            ("MaxFrictionTorque", FRICTION),
        ] {
            model.set(joint, name, Value::Number(value))?;
        }
        for name in ["LimitsEnabled", "TwistLimitsEnabled"] {
            model.set(joint, name, Value::Bool(true))?;
        }
        [c0.times(&middle).times(&along), c1.times(&along)]
    };
    let ends = [("Attachment0", parent), ("Attachment1", child)];
    for ((end, part), seat) in ends.into_iter().zip(seats) {
        let attachment = model.create("Attachment")?;
        model.set(attachment, "Name", Value::string(&*name))?;
        model.set(attachment, "CFrame", Value::CFrame(seat))?;
        model.set_parent(attachment, Some(part))?;
        model.set(joint, end, Value::Instance(Some(attachment)))?;
    }
    model.set(motor.id, "Enabled", Value::Bool(false))?;
    model.set_parent(joint, Some(child))
}

/// The pairs of parts at most two joints apart. They overlap where they meet, so they
/// would push each other away.
fn near(motors: &[Motor]) -> Vec<[InstanceId; 2]> {
    let mut beside: BTreeMap<InstanceId, Vec<InstanceId>> = BTreeMap::new();
    for Motor {
        parts: [one, two], ..
    } in motors
    {
        beside.entry(*one).or_default().push(*two);
        beside.entry(*two).or_default().push(*one);
    }
    let mut pairs: Vec<[InstanceId; 2]> = motors.iter().map(|motor| motor.parts).collect();
    for around in beside.values() {
        for (at, one) in around.iter().enumerate() {
            pairs.extend(around[at + 1..].iter().map(|two| [*one, *two]));
        }
    }
    pairs
}
