//! The properties of characters, players and tools that are views of one another, and
//! the defaults the database lacks for them. From the public docs.

use placewright_core::humanoid;
use placewright_core::value::CFrame;
use placewright_core::{
    ClassDbBuilder, PropertyInfo, PropertyLink, PropertyTags, Value, ValueType,
};

use crate::links::{brick_color, set_brick_color};

/// The parts of a body that have a colour of their own.
const LIMBS: [&str; 6] = [
    "Head", "LeftArm", "LeftLeg", "RightArm", "RightLeg", "Torso",
];

/// Adds the links between them.
pub(crate) fn add_links(builder: &mut ClassDbBuilder) {
    for (class, stored, names) in [
        (
            "Tool",
            "Grip",
            ["GripPos", "GripForward", "GripRight", "GripUp"],
        ),
        (
            "Accoutrement",
            "AttachmentPoint",
            [
                "AttachmentPos",
                "AttachmentForward",
                "AttachmentRight",
                "AttachmentUp",
            ],
        ),
    ] {
        let [position, forward, right, up] = names;
        builder.add_link(
            class,
            PropertyLink::new(stored)
                .with_view(position, position_of, set_position)
                .with_view(forward, forward_of, set_forward)
                .with_view(right, right_of, set_right)
                .with_view(up, up_of, set_up)
                .with_fires([stored, position, forward, right, up]),
        );
    }
    for limb in LIMBS {
        let (stored, view) = (format!("{limb}Color3"), format!("{limb}Color"));
        builder.add_link(
            "BodyColors",
            PropertyLink::new(stored.as_str())
                .with_view(view.as_str(), brick_color, set_brick_color)
                .with_fires([stored.as_str(), view.as_str()]),
        );
    }
    for (stored, view) in [("ThrottleFloat", "Throttle"), ("SteerFloat", "Steer")] {
        builder.add_link(
            "VehicleSeat",
            PropertyLink::new(stored)
                .with_view(view, whole, set_whole)
                .with_fires([stored, view]),
        );
    }
    for (class, stored, view) in [
        (humanoid::CLASS, "MaxHealth", "maxHealth"),
        ("Player", "UserId", "userId"),
    ] {
        builder.add_link(
            class,
            PropertyLink::new(stored)
                .with_view(view, same, set_same)
                .with_fires([stored, view]),
        );
    }
    // The name files store it under.
    builder.add_link(
        humanoid::CLASS,
        PropertyLink::new("Health")
            .with_view("Health_XML", same, set_same)
            .with_fires(["Health"]),
    );
}

/// Adds the defaults, and the properties that are our own.
pub(crate) fn add_defaults(builder: &mut ClassDbBuilder) {
    // Our own, hidden from scripts.
    let hidden = PropertyTags {
        hidden: true,
        not_scriptable: true,
        does_not_serialize: true,
        ..PropertyTags::default()
    };
    let one = || Value::Vector3([1.0; 3]);
    let applied = humanoid::APPLIED_SCALE;
    for (class, name, value_type, value) in [
        // How often `Humanoid:MoveTo` was called.
        (
            humanoid::CLASS,
            humanoid::WALK_REQUEST,
            ValueType::Int,
            Value::Int(0),
        ),
        (humanoid::CLASS, applied, ValueType::Vector3, one()),
        (
            humanoid::CLASS,
            humanoid::APPLIED_HEAD_SCALE,
            ValueType::Number,
            Value::Number(1.0),
        ),
        ("Accoutrement", applied, ValueType::Vector3, one()),
        (
            "HumanoidDescription",
            "EmoteList",
            ValueType::String,
            Value::string(""),
        ),
        (
            "HumanoidDescription",
            "EquippedEmoteList",
            ValueType::String,
            Value::string(""),
        ),
        (
            "AccessoryDescription",
            "AppliedInstance",
            ValueType::Instance,
            Value::Instance(None),
        ),
    ] {
        let info = PropertyInfo::new(name, value_type).with_tags(hidden);
        builder.add_property(class, info.with_default(value));
    }
    describe(builder);
    let white = || Value::Color3([1.0; 3]);
    for (name, value) in [
        ("CameraOffset", Value::Vector3([0.0; 3])),
        ("TargetPoint", Value::Vector3([0.0; 3])),
        ("SeatPart", Value::Instance(None)),
        ("WalkToPart", Value::Instance(None)),
    ] {
        builder.add_default(humanoid::CLASS, name, value);
    }
    for class in ["Seat", "VehicleSeat"] {
        builder.add_default(class, "Occupant", Value::Instance(None));
    }
    builder
        .add_default("VehicleSeat", "AreHingesDetected", Value::Int(0))
        .add_default("StarterGear", "Loaded", Value::Bool(true));
    let text = || Value::string("");
    let item = |name: &str, number| Value::enum_item(name, number);
    for (name, value) in [
        ("AccountAge", Value::Int(0)),
        ("AutoJumpEnabled", Value::Bool(true)),
        ("CameraMaxZoomDistance", Value::Number(400.0)),
        ("CameraMinZoomDistance", Value::Number(0.5)),
        ("CameraMode", item("CameraMode", 0)),
        ("CanLoadCharacterAppearance", Value::Bool(true)),
        ("Character", Value::Instance(None)),
        ("CharacterAppearanceId", Value::Int(0)),
        ("DataComplexity", Value::Int(0)),
        ("DataReady", Value::Bool(true)),
        ("DevCameraOcclusionMode", item("DevCameraOcclusionMode", 0)),
        (
            "DevComputerCameraMode",
            item("DevComputerCameraMovementMode", 0),
        ),
        (
            "DevComputerMovementMode",
            item("DevComputerMovementMode", 0),
        ),
        ("DevEnableMouseLock", Value::Bool(true)),
        ("DevTouchCameraMode", item("DevTouchCameraMovementMode", 0)),
        ("DevTouchMovementMode", item("DevTouchMovementMode", 0)),
        ("DisplayName", text()),
        ("FollowUserId", Value::Int(0)),
        ("GameplayPaused", Value::Bool(false)),
        ("HasVerifiedBadge", Value::Bool(false)),
        ("HealthDisplayDistance", Value::Number(100.0)),
        ("LocaleId", Value::string("en-us")),
        ("MembershipType", item("MembershipType", 0)),
        ("NameDisplayDistance", Value::Number(100.0)),
        ("Neutral", Value::Bool(true)),
        ("PartyId", text()),
        ("ReplicationFocus", Value::Instance(None)),
        ("RespawnLocation", Value::Instance(None)),
        ("Team", Value::Instance(None)),
        ("UserId", Value::Int(0)),
    ] {
        builder.add_default("Player", name, value);
    }
    builder
        .add_default("Player", "CharacterAppearance", text())
        .add_default("Team", "AutoColorCharacters", Value::Bool(true))
        .add_default("Team", "Score", Value::Int(0));
    builder.add_default("Player", "TeamColor", brick_color(&white()));
    // Newer than the database.
    for (name, of, items, now) in [
        ("Presence", "PlayerPresence", ["Loading", "Connected"], 1),
        ("AgeChecked", "AgeCheckStatus", ["Unchecked", "Checked"], 0),
    ] {
        let items = items.into_iter().zip(0..);
        builder.add_enum(of, items);
        let info = PropertyInfo::new(name, ValueType::Enum(of.into()));
        builder.add_property("Player", info.read_only().with_default(item(of, now)));
    }
}

/// The defaults of a `HumanoidDescription` and of what is in one.
fn describe(builder: &mut ClassDbBuilder) {
    let class = "HumanoidDescription";
    for limb in LIMBS {
        builder.add_default(class, limb, Value::Int(0)).add_default(
            class,
            format!("{limb}Color"),
            Value::Color3([0.0; 3]),
        );
    }
    for name in [
        "Back",
        "Face",
        "Front",
        "Hair",
        "Hat",
        "Neck",
        "Shoulders",
        "Waist",
    ] {
        builder.add_default(class, format!("{name}Accessory"), Value::string(""));
    }
    for (name, value) in [
        ("AccessoryBlob", Value::string("")),
        ("MoodAnimation", Value::Int(0)),
        ("StaticFacialAnimation", Value::Bool(false)),
        ("UseAvatarSettings", Value::Bool(false)),
        ("HeightScale", Value::Number(1.0)),
        ("WidthScale", Value::Number(1.0)),
        ("DepthScale", Value::Number(1.0)),
        ("HeadScale", Value::Number(1.0)),
        ("BodyTypeScale", Value::Number(0.0)),
        ("ProportionScale", Value::Number(0.0)),
    ] {
        builder.add_default(class, name, value);
    }
    let class = "AccessoryDescription";
    for (name, value) in [
        ("AccessoryType", Value::enum_item("AccessoryType", 0)),
        ("AssetId", Value::Int(0)),
        ("Instance", Value::Instance(None)),
        ("IsLayered", Value::Bool(false)),
        ("Order", Value::Int(0)),
        ("Position", Value::Vector3([0.0; 3])),
        ("Puffiness", Value::Number(1.0)),
        ("Rotation", Value::Vector3([0.0; 3])),
        ("Scale", Value::Vector3([1.0; 3])),
    ] {
        builder.add_default(class, name, value);
    }
    let class = "BodyPartDescription";
    for (name, value) in [
        ("AssetId", Value::Int(0)),
        ("BodyPart", Value::enum_item("BodyPart", 0)),
        ("Color", Value::Color3([0.0; 3])),
        ("HeadShape", Value::string("")),
        ("Instance", Value::Instance(None)),
    ] {
        builder.add_default(class, name, value);
    }
}

fn same(value: &Value) -> Value {
    value.clone()
}

fn set_same(old: &Value, value: Value) -> Option<Value> {
    (std::mem::discriminant(old) == std::mem::discriminant(&value)).then_some(value)
}

/// A pedal as an older script reads it: full ahead, full back, or neither.
fn whole(value: &Value) -> Value {
    match value {
        Value::Number(n) => Value::Int(n.round().clamp(-1.0, 1.0) as i64),
        _ => Value::Int(0),
    }
}

fn set_whole(_: &Value, value: Value) -> Option<Value> {
    match value {
        Value::Int(n) => Some(Value::Number(n.clamp(-1, 1) as f64)),
        _ => None,
    }
}

fn frame(value: &Value) -> CFrame {
    match value {
        Value::CFrame(frame) => *frame,
        _ => CFrame::IDENTITY,
    }
}

fn position_of(value: &Value) -> Value {
    Value::Vector3(frame(value).position)
}

fn set_position(old: &Value, value: Value) -> Option<Value> {
    match value {
        Value::Vector3(at) => Some(Value::CFrame(frame(old).with_position(at))),
        _ => None,
    }
}

fn forward_of(value: &Value) -> Value {
    Value::Vector3(frame(value).look_vector())
}

fn right_of(value: &Value) -> Value {
    Value::Vector3(frame(value).right_vector())
}

fn up_of(value: &Value) -> Value {
    Value::Vector3(frame(value).up_vector())
}

/// The frame with one of its columns replaced, whatever the others are: a script sets
/// the three one after another, and only then is it a turn.
fn with_column(old: &Value, column: usize, value: Value, by: f32) -> Option<Value> {
    let Value::Vector3(axis) = value else {
        return None;
    };
    let mut frame = frame(old);
    for (row, n) in frame.rotation.iter_mut().zip(axis) {
        row[column] = n * by;
    }
    Some(Value::CFrame(frame))
}

fn set_right(old: &Value, value: Value) -> Option<Value> {
    with_column(old, 0, value, 1.0)
}

fn set_up(old: &Value, value: Value) -> Option<Value> {
    with_column(old, 1, value, 1.0)
}

fn set_forward(old: &Value, value: Value) -> Option<Value> {
    with_column(old, 2, value, -1.0)
}
