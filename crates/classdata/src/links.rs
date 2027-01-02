//! The properties that are views of another property, registered as the core's links.
//!
//! - **Content ids.** An older content-id property (`Texture`, `SkyboxBk`) is a view of
//!   the `Content` property files store in its place. These come from the database's
//!   migrations.
//! - **Part placement.** `Position`, `Orientation` and `Rotation` are views of `CFrame`.
//! - **Attachments.** The same three of an attachment, with `Axis` and `SecondaryAxis`,
//!   and an `AlignOrientation`'s `PrimaryAxis` and `SecondaryAxis`.
//! - **Friction.** A ball socket's `MaxFrictionTorque` is stored under another name.
//! - **Fluid fidelity and trusses.** So are a mesh's `FluidFidelity` and a truss's `Style`.
//! - **Velocities.** `Velocity` and `RotVelocity`, the names files store, are views of
//!   `AssemblyLinearVelocity` and `AssemblyAngularVelocity`.
//! - **Meshes.** `MeshSize` is a view of `InitialSize`, the one files store.
//! - **Time of day.** `ClockTime` is a view of `TimeOfDay`, the one files store.
//! - **Brick colours.** A part's `BrickColor` is the palette colour nearest its `Color`.
//! - **Fonts.** `Font`, the older enum, is a view of `FontFace`.
//! - **Text sizes and wrapping.** `FontSize` and `TextWrap` are the older names of
//!   `TextSize` and `TextWrapped`. Scaled text wraps: `TextScaled` set pulls
//!   `TextWrapped` along, and `TextWrapped` cleared clears `TextScaled`.
//! - **Screen insets.** `IgnoreGuiInset` is a view of `ScreenInsets`.
//! - **Input sinks.** `InputSink` is a view of `Sink`, the one files store.
//! - **Pivots.** A model's `WorldPivot` is a view of `WorldPivotData`, which files store
//!   and which may say that none was set.
//! - **Constrained values.** `Value` and `ConstrainedValue` of the two older value objects
//!   are views of `value`.
//! - **Characters, players and tools.** Theirs are in `people`.
//! - **Corners.** `CornerRadius` is spread over the radii of the four corners.
//!
//! The database does not describe the ones after the content ids, nor the order change
//! signals fire in. Both are listed here, from observed behaviour and the public docs.

use std::collections::BTreeSet;

use placewright_core::made::SCHEME;
use placewright_core::value::CFrame;
use placewright_core::{constraint, model, value_objects};
use placewright_core::{ClassDbBuilder, PropertyLink, Value};
use rbx_reflection::{PropertyKind, PropertySerialization};
use rbx_types::{BrickColor, Matrix3, Variant, Vector3};

use crate::bricks::{brick_color_rgb, nearest_brick_color};
use crate::convert::{convert, opaque, other_variant};
use crate::fonts::{font_of_item, item_of_font, UNKNOWN_FONT};
use crate::names;

/// Adds every link to the class data being built.
pub(crate) fn add_links(builder: &mut ClassDbBuilder) {
    add_content_links(builder);
    crate::people::add_links(builder);
    builder.add_link(
        "BasePart",
        PropertyLink::new("CFrame")
            .with_view("Position", position, set_position)
            .with_view("Orientation", orientation, set_orientation)
            .with_view("Rotation", rotation, set_rotation)
            .with_fires(["CFrame", "Position", "Orientation", "Rotation"]),
    );
    builder.add_link(
        constraint::ATTACHMENT,
        PropertyLink::new("CFrame")
            .with_view("Position", position, set_position)
            .with_view("Orientation", orientation, set_orientation)
            .with_view("Rotation", rotation, set_rotation)
            .with_view("Axis", axis, set_axis)
            .with_view("SecondaryAxis", secondary_axis, set_secondary_axis)
            .with_fires([
                "CFrame",
                "Position",
                "Orientation",
                "Rotation",
                "Axis",
                "SecondaryAxis",
            ]),
    );
    builder.add_link(
        "AlignOrientation",
        PropertyLink::new("CFrame")
            .with_view("PrimaryAxis", axis, set_axis)
            .with_view("SecondaryAxis", secondary_axis, set_secondary_axis)
            .with_fires(["CFrame", "PrimaryAxis", "SecondaryAxis"]),
    );
    builder.add_link(
        "DragDetector",
        PropertyLink::new("Orientation")
            .with_view("Axis", turned_axis, set_turned_axis)
            .with_view("SecondaryAxis", turned_secondary, set_turned_secondary)
            .with_fires(["Orientation", "Axis", "SecondaryAxis"]),
    );
    builder.add_link(
        "BallSocketConstraint",
        PropertyLink::new("MaxFrictionTorque")
            .with_view("MaxFrictionTorqueXml", same, set_same_number)
            .with_fires(["MaxFrictionTorque"]),
    );
    for (class, name, stored) in [
        ("TriangleMeshPart", "FluidFidelity", "FluidFidelityInternal"),
        ("TrussPart", "Style", "style"),
    ] {
        builder.add_link(
            class,
            PropertyLink::new(name)
                .with_view(stored, same, set_same_item)
                .with_fires([name]),
        );
    }
    // A file stores a part's velocities under their older names.
    builder.add_link(
        "BasePart",
        PropertyLink::new("AssemblyLinearVelocity")
            .with_view("Velocity", same, set_same)
            .with_fires(["AssemblyLinearVelocity", "Velocity"]),
    );
    builder.add_link(
        "BasePart",
        PropertyLink::new("AssemblyAngularVelocity")
            .with_view("RotVelocity", same, set_same)
            .with_fires(["AssemblyAngularVelocity", "RotVelocity"]),
    );
    builder.add_link(
        "TriangleMeshPart",
        PropertyLink::new("InitialSize")
            .with_view("MeshSize", same, set_same)
            .with_fires(["MeshSize"]),
    );
    builder.add_link(
        "Sound",
        PropertyLink::new("PlaybackSpeed")
            .with_view("Pitch", same, set_same_number)
            .with_fires(["PlaybackSpeed", "Pitch"]),
    );
    // A file stores whether a script is off; scripts ask whether it is on.
    builder.add_link(
        "BaseScript",
        PropertyLink::new("Disabled")
            .with_view("Enabled", opposite, set_opposite)
            .with_fires(["Disabled", "Enabled"]),
    );
    builder.add_link(
        model::CLASS,
        PropertyLink::new("WorldPivotData")
            .with_view(model::WORLD_PIVOT, world_pivot, set_world_pivot)
            .with_fires([model::WORLD_PIVOT]),
    );
    for class in value_objects::CONSTRAINED {
        builder.add_link(
            class,
            PropertyLink::new("value")
                .with_view(value_objects::VALUE, same, set_number)
                .with_view("ConstrainedValue", same, set_number)
                .with_fires([value_objects::VALUE, "ConstrainedValue"]),
        );
    }
    builder.add_link(
        "Lighting",
        PropertyLink::new("TimeOfDay")
            .with_view("ClockTime", clock_time, set_clock_time)
            .with_fires(["TimeOfDay", "ClockTime"])
            .with_normalize(normalize_time_of_day),
    );
    builder.add_link(
        "BasePart",
        PropertyLink::new("Color")
            .with_view("BrickColor", brick_color, set_brick_color)
            .with_fires(["Color", "BrickColor"]),
    );
    for class in ["TextLabel", "TextButton", "TextBox"] {
        builder.add_link(
            class,
            PropertyLink::new("FontFace")
                .with_view("Font", font_item, set_font_item)
                .with_fires(["FontFace", "Font"]),
        );
        builder.add_link(
            class,
            PropertyLink::new("TextSize")
                .with_view("FontSize", font_size, set_font_size)
                .with_fires(["TextSize", "FontSize"]),
        );
        builder.add_link(
            class,
            PropertyLink::new("TextWrapped")
                .with_view("TextWrap", same, set_flag)
                .with_pull(Value::Bool(false), "TextScaled", Value::Bool(false)),
        );
        builder.add_link(
            class,
            PropertyLink::new("TextScaled").with_pull(
                Value::Bool(true),
                "TextWrapped",
                Value::Bool(true),
            ),
        );
    }
    builder.add_link(
        "ScreenGui",
        PropertyLink::new("ScreenInsets")
            .with_view("IgnoreGuiInset", ignores_inset, set_ignores_inset)
            .with_fires(["ScreenInsets", "IgnoreGuiInset"]),
    );
    builder.add_link(
        "GuiObject",
        PropertyLink::new("Sink")
            .with_view("InputSink", same, set_same_item)
            .with_fires(["InputSink"]),
    );
    builder.add_spread(
        "UICorner",
        "CornerRadius",
        [
            "TopLeftRadius",
            "TopRightRadius",
            "BottomRightRadius",
            "BottomLeftRadius",
        ],
    );
}

/// Links each `Content` property to the older content-id properties it replaced. The
/// `Content` property fires first, then the older ones by name.
fn add_content_links(builder: &mut ClassDbBuilder) {
    let db = names::database();
    let mut classes: Vec<_> = db.classes.values().collect();
    classes.sort_unstable_by_key(|class| class.name);
    for class in classes {
        // The `Content` properties that an older property of this class migrates to.
        let newer: BTreeSet<&str> = class
            .properties
            .values()
            .filter_map(|property| match &property.kind {
                PropertyKind::Canonical {
                    serialization: PropertySerialization::Migrate(migration),
                } => Some(migration.new_property_names()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        for stored in newer {
            let older = names::content_ids(class.name, stored);
            if older.is_empty() {
                continue;
            }
            let mut link = PropertyLink::new(stored);
            link.fires.extend(older.iter().map(|name| (*name).into()));
            for name in older {
                link = link.with_view(name, content_id, set_content_id);
            }
            builder.add_link(class.name, link);
        }
    }
    // The database does not say that the older of the two is a view of the newer.
    builder.add_link(
        "UserInputService",
        PropertyLink::new("MouseIconContent")
            .with_view("MouseIcon", content_id, set_content_id)
            .with_fires(["MouseIconContent", "MouseIcon"]),
    );
}

// ----- Content ids -----

/// The content's URI as a string; empty for no content, and for what the running game
/// made, which has none.
fn content_id(content: &Value) -> Value {
    match content {
        Value::Content(Some(uri)) if !uri.starts_with(SCHEME) => Value::String(uri.clone()),
        _ => Value::string(""),
    }
}

fn set_content_id(_: &Value, id: Value) -> Option<Value> {
    match id {
        Value::String(uri) if uri.is_empty() => Some(Value::Content(None)),
        Value::String(uri) => Some(Value::Content(Some(uri))),
        _ => None,
    }
}

// ----- Part placement -----

/// The frame a value holds. A part whose class data gives no frame is at the origin.
pub(crate) fn frame(value: &Value) -> CFrame {
    match value {
        Value::CFrame(frame) => *frame,
        _ => CFrame::IDENTITY,
    }
}

pub(crate) fn position(cframe: &Value) -> Value {
    Value::Vector3(frame(cframe).position)
}

pub(crate) fn set_position(cframe: &Value, position: Value) -> Option<Value> {
    let Value::Vector3(position) = position else {
        return None;
    };
    Some(Value::CFrame(frame(cframe).with_position(position)))
}

fn orientation(cframe: &Value) -> Value {
    Value::Vector3(frame(cframe).to_orientation())
}

fn set_orientation(cframe: &Value, degrees: Value) -> Option<Value> {
    set_turn(cframe, degrees, CFrame::from_orientation)
}

/// The frame turned as three numbers of degrees say, by what makes a turn of them.
fn set_turn(cframe: &Value, degrees: Value, turn: fn([f32; 3]) -> CFrame) -> Option<Value> {
    let Value::Vector3(degrees) = degrees else {
        return None;
    };
    let turned = turn(degrees);
    Some(Value::CFrame(frame(cframe).with_rotation_of(turned)))
}

fn rotation(cframe: &Value) -> Value {
    Value::Vector3(frame(cframe).to_euler_xyz())
}

fn set_rotation(cframe: &Value, degrees: Value) -> Option<Value> {
    set_turn(cframe, degrees, CFrame::from_euler_xyz)
}

fn axis(cframe: &Value) -> Value {
    Value::Vector3(frame(cframe).right_vector())
}

fn set_axis(cframe: &Value, axis: Value) -> Option<Value> {
    let Value::Vector3(axis) = axis else {
        return None;
    };
    let now = frame(cframe);
    let up = now.up_vector();
    Some(Value::CFrame(constraint::with_axes(&now, axis, up)))
}

/// The frame an orientation in degrees turns to.
fn turned(degrees: &Value) -> Value {
    Value::CFrame(match degrees {
        Value::Vector3(degrees) => CFrame::from_orientation(*degrees),
        _ => CFrame::IDENTITY,
    })
}

fn turned_axis(degrees: &Value) -> Value {
    axis(&turned(degrees))
}

fn set_turned_axis(degrees: &Value, wanted: Value) -> Option<Value> {
    set_axis(&turned(degrees), wanted).map(|frame| orientation(&frame))
}

fn turned_secondary(degrees: &Value) -> Value {
    secondary_axis(&turned(degrees))
}

fn set_turned_secondary(degrees: &Value, wanted: Value) -> Option<Value> {
    set_secondary_axis(&turned(degrees), wanted).map(|frame| orientation(&frame))
}

fn secondary_axis(cframe: &Value) -> Value {
    Value::Vector3(frame(cframe).up_vector())
}

fn set_secondary_axis(cframe: &Value, axis: Value) -> Option<Value> {
    let Value::Vector3(axis) = axis else {
        return None;
    };
    Some(Value::CFrame(constraint::with_secondary(
        &frame(cframe),
        axis,
    )))
}

fn set_same_number(_: &Value, value: Value) -> Option<Value> {
    matches!(value, Value::Number(_)).then_some(value)
}

fn set_number(before: &Value, value: Value) -> Option<Value> {
    match (before, value) {
        (Value::Int(_), Value::Number(n)) => Some(Value::Int(n as i64)),
        (_, value @ (Value::Int(_) | Value::Number(_))) => Some(value),
        _ => None,
    }
}

// ----- Pivots -----

/// The pivot, or nil for a model that was never given one.
fn world_pivot(stored: &Value) -> Value {
    let Value::Other(stored) = stored else {
        return Value::Nil;
    };
    match other_variant(stored) {
        Some(Variant::OptionalCFrame(Some(frame))) => {
            convert(&Variant::CFrame(*frame), None, &|_| None)
        }
        _ => Value::Nil,
    }
}

fn set_world_pivot(_: &Value, pivot: Value) -> Option<Value> {
    let Value::CFrame(frame) = pivot else {
        return None;
    };
    let [x, y, z] = frame.rotation.map(|[x, y, z]| Vector3::new(x, y, z));
    let [px, py, pz] = frame.position;
    let frame = rbx_types::CFrame::new(Vector3::new(px, py, pz), Matrix3::new(x, y, z));
    Some(opaque(&Variant::OptionalCFrame(Some(frame))))
}

// ----- Velocities -----

fn opposite(value: &Value) -> Value {
    Value::Bool(*value != Value::Bool(true))
}

fn set_opposite(_: &Value, value: Value) -> Option<Value> {
    matches!(value, Value::Bool(_)).then(|| opposite(&value))
}

fn same(value: &Value) -> Value {
    value.clone()
}

fn set_same_item(_: &Value, value: Value) -> Option<Value> {
    matches!(value, Value::Enum(_)).then_some(value)
}

fn set_flag(_: &Value, value: Value) -> Option<Value> {
    matches!(value, Value::Bool(_)).then_some(value)
}

fn set_same(_: &Value, value: Value) -> Option<Value> {
    matches!(value, Value::Vector3(_)).then_some(value)
}

// ----- Brick colours -----

pub(crate) fn brick_color(color: &Value) -> Value {
    let color = match color {
        Value::Color3(color) => nearest_brick_color(*color),
        _ => BrickColor::MediumStoneGrey,
    };
    opaque(&Variant::BrickColor(color))
}

pub(crate) fn set_brick_color(_: &Value, color: Value) -> Option<Value> {
    let Value::Other(color) = color else {
        return None;
    };
    match other_variant(&color) {
        Some(Variant::BrickColor(color)) => Some(Value::Color3(brick_color_rgb(*color))),
        _ => None,
    }
}

// ----- Fonts -----

fn font_item(face: &Value) -> Value {
    let item = match face {
        Value::Font(face) => item_of_font(face),
        _ => UNKNOWN_FONT,
    };
    Value::enum_item("Font", item)
}

/// The face of an item. `Unknown` stands for none, so setting it changes nothing.
fn set_font_item(_: &Value, item: Value) -> Option<Value> {
    match item {
        Value::Enum(item) => font_of_item(item.value).map(Value::Font),
        _ => None,
    }
}

// ----- Text sizes -----

/// The text size of each item of `FontSize`, by its number.
const FONT_SIZES: [f64; 15] = [
    8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 18.0, 24.0, 36.0, 48.0, 28.0, 32.0, 42.0, 60.0, 96.0,
];

/// The item of the least size that is no smaller than the text's, or else the largest.
fn font_size(size: &Value) -> Value {
    let size = match size {
        Value::Number(size) => *size,
        _ => 0.0,
    };
    let largest = FONT_SIZES.len() - 1;
    let item = (0..largest)
        .filter(|item| FONT_SIZES[*item] >= size)
        .min_by(|a, b| FONT_SIZES[*a].total_cmp(&FONT_SIZES[*b]))
        .unwrap_or(largest);
    Value::enum_item("FontSize", item as u32)
}

fn set_font_size(_: &Value, item: Value) -> Option<Value> {
    match item {
        Value::Enum(item) => FONT_SIZES
            .get(item.value as usize)
            .map(|size| Value::Number(*size)),
        _ => None,
    }
}

// ----- Screen insets -----

const DEVICE_SAFE_INSETS: u32 = 1;
const CORE_UI_SAFE_INSETS: u32 = 2;

fn ignores_inset(insets: &Value) -> Value {
    Value::Bool(matches!(insets, Value::Enum(item) if item.value == DEVICE_SAFE_INSETS))
}

/// True moves the insets from the interface's to the device's and leaves the other two
/// kinds as they are; false is only ever set over the device's.
fn set_ignores_inset(insets: &Value, ignores: Value) -> Option<Value> {
    let now = match insets {
        Value::Enum(item) => item.value,
        _ => CORE_UI_SAFE_INSETS,
    };
    let then = match ignores {
        Value::Bool(true) if now == CORE_UI_SAFE_INSETS => DEVICE_SAFE_INSETS,
        Value::Bool(false) => CORE_UI_SAFE_INSETS,
        _ => return None,
    };
    Some(Value::enum_item("ScreenInsets", then))
}

// ----- Time of day -----

const SECONDS_IN_DAY: u32 = 24 * 60 * 60;

/// The seconds after midnight that `HH:MM:SS` names. The seconds, or the minutes and
/// the seconds, may be left out. Hours past the day wrap round: `30:00:00` is `06:00:00`.
fn parse_time(text: &str) -> Option<u32> {
    let mut parts = text.split(':').map(|part| part.trim().parse::<u32>().ok());
    let hours = parts.next()??;
    let minutes = parts.next().unwrap_or(Some(0))?;
    let seconds = parts.next().unwrap_or(Some(0))?;
    if parts.next().is_some() {
        return None;
    }
    let total = hours
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    Some(total % SECONDS_IN_DAY)
}

fn time_text(seconds: u32) -> Value {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    Value::string(format!("{hours:02}:{minutes:02}:{seconds:02}"))
}

/// The hours after midnight, as the 32-bit float the property is.
fn clock_time(time_of_day: &Value) -> Value {
    let seconds = match time_of_day {
        Value::String(text) => parse_time(text).unwrap_or(0),
        _ => 0,
    };
    Value::Number(f64::from((f64::from(seconds) / 3600.0) as f32))
}

/// Hours to the nearest second. Hours outside the day are midnight, not wrapped.
fn set_clock_time(_: &Value, hours: Value) -> Option<Value> {
    let Value::Number(hours) = hours else {
        return None;
    };
    let seconds = (hours * 3600.0).round();
    let in_day = seconds >= 0.0 && seconds < f64::from(SECONDS_IN_DAY);
    Some(time_text(if in_day { seconds as u32 } else { 0 }))
}

/// A time a script assigns, in the form it is kept in. Text that is not a time changes
/// nothing.
fn normalize_time_of_day(time: Value) -> Option<Value> {
    match time {
        Value::String(text) => parse_time(&text).map(time_text),
        _ => None,
    }
}
