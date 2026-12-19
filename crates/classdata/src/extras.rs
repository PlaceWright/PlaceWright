//! What scripts rely on and the database leaves out, listed by hand from observed
//! behaviour.
//!
//! - **Defaults of properties files do not store.** The database learns defaults from
//!   saved files, so it has none for these.
//! - **Older names of enum items.** The database lists each item under its current
//!   name only. An older name finds the same item; the item still reads back under
//!   its current name.

use placewright_core::value::CFrame;
use placewright_core::{ClassDbBuilder, Value};

/// The older names of enum items: the enum, the older name and the item's number.
pub(crate) const OLDER_ITEM_NAMES: [(&str, &str, u32); 1] = [("KeyCode", "Unknown", 0)];

/// Adds the defaults the database does not give.
pub(crate) fn add_defaults(builder: &mut ClassDbBuilder) {
    let service = "UserInputService";
    builder
        .add_default(
            service,
            "MouseBehavior",
            Value::enum_item("MouseBehavior", 0),
        )
        .add_default(service, "MouseIconEnabled", Value::Bool(true))
        .add_default(service, "MouseIcon", Value::Content(None))
        .add_default(service, "MouseEnabled", Value::Bool(true))
        .add_default(service, "KeyboardEnabled", Value::Bool(true))
        .add_default(service, "MouseDeltaSensitivity", Value::Number(1.0))
        .add_default("Camera", "ViewportSize", Value::Vector2([1.0, 1.0]));
    let humanoid = "Humanoid";
    builder
        .add_default(humanoid, "Health", Value::Number(100.0))
        .add_default(humanoid, "Jump", Value::Bool(false))
        .add_default(humanoid, "Sit", Value::Bool(false))
        .add_default(humanoid, "PlatformStand", Value::Bool(false))
        .add_default(humanoid, "MoveDirection", Value::Vector3([0.0; 3]))
        .add_default(humanoid, "WalkToPoint", Value::Vector3([0.0; 3]))
        // Air.
        .add_default(
            humanoid,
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
}
