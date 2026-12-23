//! What an `InputObject` says: one for each key, button, stick and finger, told anew
//! whenever that changes.

use std::cell::RefCell;
use std::collections::HashMap;

use mlua::{Lua, MultiValue};
use placewright_core::input::{Key, MouseButton, PadButton, Stick};
use placewright_core::{DataModel, EnumKey, InstanceId, Value};

use super::{item, one, Methods};
use crate::runtime::call::Args;
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;

pub(super) const METHODS: Methods = ("InputObject", &[("IsModifierKeyDown", is_modifier_down)]);

/// What an `InputObject` stands for. There is one object for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    Key(Key),
    Button(MouseButton),
    Movement,
    Wheel,
    /// The pointer coming onto a GUI object, and leaving it.
    Came,
    Went,
    /// A finger, for as long as it is on the screen.
    Touch(u64),
    PadButton(u8, PadButton),
    Stick(u8, Stick),
    Acceleration,
    Gravity,
    Rotation,
    /// What an action whose input was taken away is given.
    Cancelled,
}

/// The names of the `UserInputType` items of the gamepads.
pub(super) const PADS: [&str; 8] = [
    "Gamepad1", "Gamepad2", "Gamepad3", "Gamepad4", "Gamepad5", "Gamepad6", "Gamepad7", "Gamepad8",
];

/// What one `InputObject` holds after an event.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Report {
    pub source: Source,
    /// The `UserInputType` item.
    pub kind: &'static str,
    /// The `UserInputState` item.
    pub state: &'static str,
    /// The number of the `KeyCode` item.
    pub key_code: u32,
    pub position: [f32; 3],
    pub delta: [f32; 3],
}

impl Report {
    /// The signal of `UserInputService` that carries it.
    pub fn signal(&self) -> &'static str {
        match self.state {
            "Begin" => "InputBegan",
            "Change" => "InputChanged",
            _ => "InputEnded",
        }
    }

    pub fn is_over(&self) -> bool {
        matches!(self.state, "End" | "Cancel")
    }
}

/// The objects made so far.
#[derive(Default)]
pub(crate) struct Objects(RefCell<HashMap<Source, InstanceId>>);

/// The number of an enum's item; none if the class data lacks it.
pub(crate) fn number(model: &DataModel, enum_name: &str, item: &str) -> Option<u32> {
    let item = model.class_db().enum_item(enum_name, EnumKey::Name(item));
    item.map(|item| item.value)
}

/// The number of a `KeyCode` item by its name.
pub(crate) fn key_number(shared: &Shared, name: &str) -> u32 {
    number(&shared.model.borrow(), "KeyCode", name).unwrap_or(0)
}

/// The object for a source, made on first use. `None` if the class data has no
/// `InputObject`.
pub(crate) fn object(shared: &Shared, source: Source) -> Option<InstanceId> {
    let objects = &shared.input.objects.0;
    if let Some(id) = objects.borrow().get(&source) {
        return Some(*id);
    }
    let made = shared.model.borrow_mut().create_unchecked("InputObject");
    let id = made.ok()?;
    objects.borrow_mut().insert(source, id);
    Some(id)
}

/// Whether a source has its object already.
pub(super) fn is_made(shared: &Shared, source: Source) -> bool {
    shared.input.objects.0.borrow().contains_key(&source)
}

/// Forgets the object of a finger that has left: the next is another.
pub(super) fn forget(shared: &Shared, source: Source) {
    shared.input.objects.0.borrow_mut().remove(&source);
}

/// Updates the object of the report's source and returns it.
pub(crate) fn shown(shared: &Shared, report: &Report) -> Option<InstanceId> {
    let object = object(shared, report.source)?;
    {
        let mut model = shared.model.borrow_mut();
        let kind = number(&model, "UserInputType", report.kind);
        let state = number(&model, "UserInputState", report.state);
        let mut set = |name: &str, value: Value| {
            // A class data without the property simply does not show it.
            let _ = model.set(object, name, value);
        };
        set("KeyCode", Value::enum_item("KeyCode", report.key_code));
        if let Some(kind) = kind {
            set("UserInputType", Value::enum_item("UserInputType", kind));
        }
        set("Position", Value::Vector3(report.position));
        set("Delta", Value::Vector3(report.delta));
        if let Some(state) = state {
            set("UserInputState", Value::enum_item("UserInputState", state));
        }
    }
    flush_if_immediate(shared);
    Some(object)
}

fn is_modifier_down(
    lua: &Lua,
    shared: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let keys = match item(args, 1, "ModifierKey")? {
        0 => [Key::LeftShift, Key::RightShift],
        1 => [Key::LeftControl, Key::RightControl],
        2 => [Key::LeftAlt, Key::RightAlt],
        _ => [Key::LeftSuper, Key::RightSuper],
    };
    let down = keys.into_iter().any(|key| shared.input.is_held(key));
    one(lua, shared, &Value::Bool(down))
}
