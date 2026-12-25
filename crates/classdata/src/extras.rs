//! What scripts rely on and the database leaves out, listed by hand from observed
//! behaviour.
//!
//! - **Defaults of properties files do not store.** The database learns defaults from
//!   saved files, so it has none for these.
//! - **Defaults the database has a little off.** A new terrain's colours, as Studio
//!   gives them.
//! - **Properties the database does not have.** `Tween.TweenInfo`, and whether a
//!   `RocketPropulsion` was fired.
//! - **Older names of enum items.** The database lists each item under its current
//!   name only. An older name finds the same item; the item still reads back under
//!   its current name.

use std::rc::Rc;

use placewright_core::humanoid;
use placewright_core::value::CFrame;
use placewright_core::{ClassDbBuilder, ClassTags, PropertyInfo, PropertyTags, Value, ValueType};
use placewright_terrain::{Material, NEW_PLACE_COLORS};
use rbx_reflection::PropertyKind;
use rbx_types::{Color3uint8, MaterialColors, SecurityCapabilities, TerrainMaterials, Variant};

/// The older names of enum items, as the public API dump lists them: the enum, the older name and the item's number.
pub(crate) const OLDER_ITEM_NAMES: [(&str, &str, u32); 37] = [
    ("AccessoryType", "TeeShirt", 9),
    ("Axis", "Left", 0),
    ("Axis", "Right", 0),
    ("Axis", "Bottom", 1),
    ("Axis", "Top", 1),
    ("Axis", "Back", 2),
    ("Axis", "Front", 2),
    ("ContextActionPriority", "Default", 2000),
    ("ControlMode", "Mouse Lock Switch", 1),
    ("ExplosionType", "CratersAndDebris", 1),
    ("FluidForces", "Enabled", 1),
    ("Font", "Montserrat", 17),
    ("Font", "GothamSemibold", 18),
    ("Font", "MontserratMedium", 18),
    ("Font", "MontserratBold", 19),
    ("Font", "MontserratBlack", 20),
    ("FormFactor", "Block", 1),
    ("InputType", "Action1", 0),
    ("InputType", "Action2", 0),
    ("InputType", "Action3", 0),
    ("InputType", "Action4", 0),
    ("InputType", "Action5", 0),
    ("InputType", "LeftTread", 0),
    ("InputType", "RightTread", 0),
    ("InputType", "Steer", 0),
    ("InputType", "Throtle", 0),
    ("InputType", "Throttle", 0),
    ("InputType", "UpDown", 0),
    ("KeyCode", "Unknown", 0),
    ("KeyCode", "Touch", 1034),
    ("Material", "Corroded Metal", 1040),
    ("Material", "Aluminum", 1072),
    ("RaycastFilterType", "Blacklist", 0),
    ("RaycastFilterType", "Whitelist", 1),
    ("SurfaceType", "Spawn", 0),
    ("SurfaceType", "Unjoinable", 0),
    ("SurfaceType", "Bumps", 1),
];

/// Adds what a player's settings are until something changes them.
fn add_user_settings(builder: &mut ClassDbBuilder) {
    let settings = "UserGameSettings";
    for (property, enum_name) in [
        ("ComputerCameraMovementMode", "ComputerCameraMovementMode"),
        ("ComputerMovementMode", "ComputerMovementMode"),
        ("ControlMode", "ControlMode"),
        ("RotationType", "RotationType"),
        ("SavedQualityLevel", "SavedQualitySetting"),
        ("TouchCameraMovementMode", "TouchCameraMovementMode"),
        ("TouchMovementMode", "TouchMovementMode"),
    ] {
        builder.add_default(settings, property, Value::enum_item(enum_name, 0));
    }
    builder
        .add_default(settings, "MouseSensitivity", Value::Number(1.0))
        .add_default(settings, "GamepadCameraSensitivity", Value::Number(1.0))
        .add_default(settings, "RCCProfilerRecordFrameRate", Value::Int(0))
        .add_default(settings, "RCCProfilerRecordTimeFrame", Value::Int(0))
        .add_default(settings, "VRSmoothRotationEnabled", Value::Bool(true))
        .add_default(settings, "VignetteEnabled", Value::Bool(true));
}

/// Adds what the root says of a game that no website hosts: the ids are zero and the names
/// empty, as in a place that was never published.
fn add_game(builder: &mut ClassDbBuilder) {
    let game = "DataModel";
    for id in [
        "CreatorId",
        "GameId",
        "PlaceId",
        "PlaceVersion",
        "PrivateServerOwnerId",
        "VIPServerOwnerId",
    ] {
        builder.add_default(game, id, Value::Int(0));
    }
    for name in ["JobId", "PrivateServerId", "ServerRegion", "VIPServerId"] {
        builder.add_default(game, name, Value::string(""));
    }
    for name in ["PrivateServerId", "ReservedServerAccessCode"] {
        builder.add_default("TeleportAsyncResult", name, Value::string(""));
    }
    builder
        .add_default(
            "TeleportService",
            "CustomizedTeleportUI",
            Value::Bool(false),
        )
        .add_default("Player", "PartyId", Value::string(""));
    for (property, enum_name, item) in [
        ("CreatorType", "CreatorType", 0),
        ("Genre", "Genre", 0),
        ("GearGenreSetting", "GearGenreSetting", 0),
        ("MatchmakingType", "MatchmakingType", 1),
    ] {
        builder.add_default(game, property, Value::enum_item(enum_name, item));
    }
}

/// Adds that a face is at rest and that nothing said how an instance is foreseen.
fn add_faces(builder: &mut ClassDbBuilder) {
    let face = "FaceControls";
    let class = crate::names::database().classes.get(face);
    for property in class.iter().flat_map(|class| class.properties.values()) {
        if matches!(property.kind, PropertyKind::Canonical { .. }) {
            builder.add_default(face, property.name, Value::Number(0.0));
        }
    }
    // The database lacks the property.
    let mode = "PredictionMode";
    let mut prediction = PropertyInfo::new(mode, ValueType::Enum(mode.into()));
    prediction.default = Some(Value::enum_item(mode, 0));
    prediction.tags = PropertyTags {
        read_only: true,
        does_not_serialize: true,
        ..PropertyTags::default()
    };
    builder.add_property("Instance", prediction);
}

/// Adds what a new controller, sensor and vehicle seat say.
fn add_controllers(builder: &mut ClassDbBuilder) {
    let nothing = Value::Vector3([0.0; 3]);
    builder
        .add_default("ControllerBase", "Active", Value::Bool(false))
        .add_default(
            "ControllerBase",
            "BalanceRigidityEnabled",
            Value::Bool(false),
        )
        .add_default("ControllerBase", "MoveSpeedFactor", Value::Number(1.0))
        .add_default(
            "SensorBase",
            "UpdateType",
            Value::enum_item("SensorUpdateType", 0),
        )
        .add_default("AtmosphereSensor", "AirDensity", Value::Number(0.0))
        .add_default("AtmosphereSensor", "RelativeWindVelocity", nothing.clone())
        .add_default("VehicleSeat", "AreHingesDetected", Value::Int(0));
    for name in ["CenterOfPressure", "Force", "Torque"] {
        builder.add_default("FluidForceSensor", name, nothing.clone());
    }
}

/// The cages of a wrap that has none yet, which the reflection data says nothing of.
fn add_wraps(builder: &mut ClassDbBuilder) {
    let wrap = "BaseWrap";
    builder.add_default(wrap, "CageMeshContent", Value::Content(None));
    for origin in ["CageOrigin", "ImportOrigin"] {
        builder.add_default(wrap, origin, Value::CFrame(CFrame::IDENTITY));
    }
}

/// Adds what new effects and a new `AdGui` say.
fn add_shown(builder: &mut ClassDbBuilder) {
    for class in [
        "ParticleEmitter",
        "Beam",
        "Trail",
        "Fire",
        "Smoke",
        "Sparkles",
        "Explosion",
    ] {
        builder.add_default(class, "LocalTransparencyModifier", Value::Number(0.0));
    }
    let ad = "AdGui";
    builder
        .add_default(ad, "AdShape", Value::enum_item("AdShape", 1))
        .add_default(ad, "EnableVideoAds", Value::Bool(true))
        .add_default(ad, "Status", Value::enum_item("AdUnitStatus", 0));
}

/// Adds what a new part says that no file states: how closely it collides and meets the
/// air, and that nothing hides it from one client alone.
fn add_parts(builder: &mut ClassDbBuilder) {
    let mesh = "TriangleMeshPart";
    for (class, name, of) in [
        (mesh, "CollisionFidelity", "CollisionFidelity"),
        (mesh, "FluidFidelity", "FluidFidelity"),
        ("TrussPart", "Style", "Style"),
    ] {
        builder.add_default(class, name, Value::enum_item(of, 0));
    }
    for class in ["BasePart", "Decal"] {
        builder.add_default(class, "LocalTransparencyModifier", Value::Number(0.0));
    }
}

/// Adds the defaults the database does not give.
pub(crate) fn add_defaults(builder: &mut ClassDbBuilder) {
    add_faces(builder);
    crate::sounds::add(builder);
    crate::services::add(builder);
    add_user_settings(builder);
    add_game(builder);
    add_controllers(builder);
    add_wraps(builder);
    add_shown(builder);
    add_parts(builder);
    crate::people::add_defaults(builder);
    let service = "UserInputService";
    builder
        .add_default(
            service,
            "MouseBehavior",
            Value::enum_item("MouseBehavior", 0),
        )
        .add_default(service, "MouseIconEnabled", Value::Bool(true))
        .add_default("GuiBase2d", "AbsolutePosition", Value::Vector2([0.0; 2]))
        .add_default("GuiBase2d", "AbsoluteSize", Value::Vector2([0.0; 2]))
        .add_default("GuiBase2d", "AbsoluteRotation", Value::Number(0.0))
        .add_default("GuiObject", "GuiState", Value::enum_item("GuiState", 0))
        .add_default("ImageLabel", "IsLoaded", Value::Bool(false))
        .add_default("ImageButton", "IsLoaded", Value::Bool(false))
        .add_default("VideoFrame", "IsLoaded", Value::Bool(false))
        .add_default("VideoFrame", "TimeLength", Value::Number(0.0))
        .add_default("VideoFrame", "Resolution", Value::Vector2([0.0; 2]))
        .add_default("StyleRule", "SelectorError", Value::string(""))
        .add_default("StyleQuery", "IsActive", Value::Bool(false))
        .add_default("BillboardGui", "CurrentDistance", Value::Number(0.0))
        .add_default("TextLabel", "OpenTypeFeaturesError", Value::string(""))
        .add_default("TextButton", "OpenTypeFeaturesError", Value::string(""))
        .add_default("TextBox", "OpenTypeFeaturesError", Value::string(""))
        .add_default(
            "UIGridStyleLayout",
            "AbsoluteContentSize",
            Value::Vector2([0.0; 2]),
        )
        .add_default("TextBox", "CursorPosition", Value::Int(-1))
        // A new place has the newer chat; the database gives the older.
        .add_default(
            "TextChatService",
            "ChatVersion",
            Value::enum_item("ChatVersion", 1),
        )
        .add_default("TextBox", "SelectionStart", Value::Int(-1))
        .add_default(service, "MouseIconContent", Value::Content(None))
        .add_default(service, "ModalEnabled", Value::Bool(false))
        .add_default("Mouse", "Icon", Value::string(""))
        .add_default("GamepadService", "GamepadCursorEnabled", Value::Bool(false))
        .add_default("GuiService", "AutoSelectGuiEnabled", Value::Bool(true))
        .add_default("GuiService", "CoreGuiNavigationEnabled", Value::Bool(true))
        .add_default("GuiService", "GuiNavigationEnabled", Value::Bool(true))
        .add_default("GuiService", "TouchControlsEnabled", Value::Bool(true))
        .add_default(service, "MouseEnabled", Value::Bool(true))
        .add_default(service, "KeyboardEnabled", Value::Bool(true))
        .add_default(service, "MouseDeltaSensitivity", Value::Number(1.0))
        .add_default("Camera", "ViewportSize", Value::Vector2([1.0, 1.0]));
    builder
        .add_default(humanoid::CLASS, "Health", Value::Number(100.0))
        .add_default(humanoid::CLASS, "Jump", Value::Bool(false))
        .add_default(humanoid::CLASS, "Sit", Value::Bool(false))
        .add_default(humanoid::CLASS, "PlatformStand", Value::Bool(false))
        .add_default(humanoid::CLASS, "MoveDirection", Value::Vector3([0.0; 3]))
        .add_default(humanoid::CLASS, "WalkToPoint", Value::Vector3([0.0; 3]))
        // Air.
        .add_default(
            humanoid::CLASS,
            "FloorMaterial",
            Value::enum_item("Material", 1792),
        );
    // A part that has never moved.
    builder
        .add_default(
            "BasePart",
            "AssemblyLinearVelocity",
            Value::Vector3([0.0; 3]),
        )
        .add_default(
            "BasePart",
            "AssemblyAngularVelocity",
            Value::Vector3([0.0; 3]),
        );
    // A joint no animation has posed, and an animation that names no clip.
    builder
        .add_default("Motor6D", "Transform", Value::CFrame(CFrame::IDENTITY))
        .add_default("Animation", "AnimationId", Value::string(""));
    let weld = "WeldConstraint";
    builder
        .add_default(weld, "Enabled", Value::Bool(true))
        .add_default(weld, "Part0", Value::Instance(None))
        .add_default(weld, "Part1", Value::Instance(None))
        .add_default(
            "BallSocketConstraint",
            "MaxFrictionTorque",
            Value::Number(0.0),
        )
        .add_default(
            "AlignOrientation",
            "LookAtPosition",
            Value::Vector3([0.0; 3]),
        )
        .add_default(
            "AnimationConstraint",
            "Transform",
            Value::CFrame(CFrame::IDENTITY),
        )
        .add_default("Bone", "Transform", Value::CFrame(CFrame::IDENTITY));
    // The database lacks the property, and does not say that only `TweenService:Create`
    // makes a tween.
    // The database holds it as closed to scripts, which the public API is not.
    let kept = "SecurityCapabilities";
    let mut capabilities = PropertyInfo::new("Capabilities", ValueType::Other(kept.into()));
    capabilities.default = Some(crate::convert::opaque(&Variant::SecurityCapabilities(
        SecurityCapabilities::default(),
    )));
    builder.add_property("Instance", capabilities);
    let mut tween_info = PropertyInfo::new("TweenInfo", ValueType::Other("TweenInfo".into()));
    tween_info.tags = PropertyTags {
        read_only: true,
        does_not_serialize: true,
        ..PropertyTags::default()
    };
    // The database lacks this one too.
    let mut stamp = PropertyInfo::new("Timestamp", ValueType::Other("DateTime".into()));
    stamp.tags = tween_info.tags;
    builder.add_property("TextChatMessage", stamp);
    let made_by_its_service = ClassTags {
        not_creatable: true,
        ..ClassTags::default()
    };
    builder
        .add_class("Tween", Some("TweenBase"), made_by_its_service)
        .add_property("Tween", tween_info)
        .add_default(
            "TweenBase",
            "PlaybackState",
            Value::enum_item("PlaybackState", 0),
        );
    // What `RocketPropulsion:Fire` and `Abort` leave, which no script sees.
    let mut fired = PropertyInfo::new(placewright_core::mover::FIRED, ValueType::Bool);
    fired.tags = PropertyTags {
        not_scriptable: true,
        hidden: true,
        does_not_serialize: true,
        ..PropertyTags::default()
    };
    builder.add_property("RocketPropulsion", fired.with_default(Value::Bool(false)));
    // The reference pages give this as true, and every saved place has it so.
    builder.add_default("SoundService", "RespectFilteringEnabled", Value::Bool(true));
    // A new terrain's colours are Studio's. The database's default colours are a
    // little off them: grass 106, 127, 63 where Studio gives 111, 126, 62. Its material
    // slots are none stored, which are the defaults in `MaterialColors`' colours, so a
    // place saved before slots, which stores none, keeps its colours.
    let mut colours = MaterialColors::new();
    for (material, rgb) in Material::solids().zip(NEW_PLACE_COLORS) {
        if let Ok(key) = material.name().parse::<TerrainMaterials>() {
            colours.set_color(key, Color3uint8::new(rgb[0], rgb[1], rgb[2]));
        }
    }
    builder
        .add_default(
            "Terrain",
            "MaterialColors",
            crate::opaque(&Variant::MaterialColors(colours)),
        )
        .add_default("Terrain", "Materials", Value::Bytes(Rc::from(&[][..])))
        // Every terrain is of voxels with occupancy; the older kind no longer loads.
        .add_default("Terrain", "IsSmooth", Value::Bool(true));
}
