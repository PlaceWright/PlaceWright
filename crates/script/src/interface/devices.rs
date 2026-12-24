//! What the player has to play with, as `UserInputService` tells it: which devices there
//! are and which was used last, the gamepads, the sensors and the on-screen keyboard.

use std::cell::{Cell, RefCell};

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::input::{Devices, InputEvent, Motion, PadKind, Stick, PADS, PAD_BUTTONS};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use super::report::{key_number, number, object, Report, Source, PADS as PAD_NAMES};
use super::{item, key_names, list, nothing, one, Methods};
use crate::instance::set_if_changed;
use crate::runtime::call::Args;
use crate::runtime::signal::fire;
use crate::runtime::Shared;

const SERVICE: &str = "UserInputService";

pub(super) const METHODS: Methods = (
    SERVICE,
    &[
        ("GetLastInputType", get_last_input_type),
        ("GetConnectedGamepads", get_connected),
        ("GetGamepadConnected", get_gamepad_connected),
        ("GetGamepadState", get_state),
        ("GetSupportedGamepadKeyCodes", get_supported),
        ("GamepadSupports", supports),
        ("IsGamepadButtonDown", is_button_down),
        ("GetNavigationGamepads", get_navigation),
        ("IsNavigationGamepad", is_navigation),
        ("SetNavigationGamepad", set_navigation),
        ("GetStringForKeyCode", get_string),
        ("GetImageForKeyCode", get_image),
        ("GetDeviceAcceleration", get_acceleration),
        ("GetDeviceGravity", get_gravity),
        ("GetDeviceRotation", get_rotation),
        ("GetUserCFrame", get_user_cframe),
        ("RecenterUserHeadCFrame", recenter),
    ],
);

pub(super) const SIGNALS: &[&str] = &[
    "DeviceAccelerationChanged",
    "DeviceGravityChanged",
    "DeviceRotationChanged",
    "GamepadConnected",
    "GamepadDisconnected",
    "LastInputTypeChanged",
    "PointerAction",
    "UserCFrameChanged",
];

/// A stick or a trigger this near its rest is at rest.
const DEAD: f32 = 0.1;

/// How long a player does nothing before `Player.Idled` first fires, and between that and
/// the next, in seconds.
const IDLE_AFTER: f64 = 120.0;
const IDLE_AGAIN: f64 = 30.0;

/// The number of `UserInputType.None`, and of `Gamepad1`.
const NO_TYPE: u32 = 22;
const FIRST_PAD: u32 = 12;

/// A gamepad that is there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pad {
    pub kind: PadKind,
    pub rumble: bool,
    pub buttons: [f32; PAD_BUTTONS.len()],
    pub sticks: [[f32; 2]; 2],
}

/// The devices, and what was last heard of them.
pub(crate) struct DeviceState {
    has: Cell<Devices>,
    pub(super) pads: RefCell<[Option<Pad>; PADS]>,
    /// The `UserInputType` last used.
    last: Cell<u32>,
    /// Whether a gamepad was used later than the keyboard and the mouse.
    by_pad: Cell<bool>,
    /// The gamepads that move the selection, a bit for each.
    navigates: Cell<u8>,
    keyboard: Cell<Option<[f32; 4]>>,
    /// How long nothing was pressed, and when that is next told.
    idle: Cell<f64>,
    tell_idle: Cell<f64>,
    turned: Cell<CFrame>,
}

impl Default for DeviceState {
    fn default() -> Self {
        DeviceState {
            has: Cell::default(),
            pads: RefCell::default(),
            last: Cell::new(NO_TYPE),
            by_pad: Cell::new(false),
            navigates: Cell::new(1),
            keyboard: Cell::new(None),
            idle: Cell::new(0.0),
            tell_idle: Cell::new(IDLE_AFTER),
            turned: Cell::new(CFrame::IDENTITY),
        }
    }
}

impl DeviceState {
    pub(super) fn has(&self) -> Devices {
        self.has.get()
    }

    /// The kind of the first gamepad, for the names of its buttons.
    pub(super) fn pad_kind(&self) -> PadKind {
        let pads = self.pads.borrow();
        pads.iter()
            .flatten()
            .next()
            .map_or(PadKind::Plain, |pad| pad.kind)
    }

    pub(super) fn has_pad(&self) -> bool {
        self.pads.borrow().iter().any(Option::is_some)
    }

    pub(super) fn navigates(&self, pad: u8) -> bool {
        self.navigates.get() & (1 << pad.min(7)) != 0
    }

    /// The number of the `PreferredInput` item.
    pub(crate) fn preferred(&self) -> u32 {
        const KEYS: u32 = 0;
        const PAD: u32 = 1;
        const TOUCH: u32 = 2;
        let has = self.has.get();
        let desk = has.keyboard || has.mouse;
        match (self.has_pad(), desk) {
            (true, false) => PAD,
            (true, true) if self.by_pad.get() => PAD,
            (_, true) => KEYS,
            (false, false) if has.touch || has.touch_screen => TOUCH,
            _ => KEYS,
        }
    }
}

fn pad_type(pad: usize) -> Value {
    Value::enum_item("UserInputType", FIRST_PAD + pad as u32)
}

/// The service's property as the devices have it now.
fn property(state: &DeviceState, key: &str) -> Option<Value> {
    let has = state.has.get();
    let part = |at: usize| {
        let place = state.keyboard.get().unwrap_or_default();
        Value::Vector2([place[at], place[at + 1]])
    };
    Some(match key {
        "TouchEnabled" => Value::Bool(has.touch),
        "TouchScreenEnabled" => Value::Bool(has.touch_screen || has.touch),
        "KeyboardEnabled" => Value::Bool(has.keyboard),
        "MouseEnabled" => Value::Bool(has.mouse),
        "GamepadEnabled" => Value::Bool(state.has_pad()),
        "AccelerometerEnabled" => Value::Bool(has.accelerometer),
        "GyroscopeEnabled" => Value::Bool(has.gyroscope),
        "VREnabled" => Value::Bool(false),
        "PreferredInput" => Value::enum_item("PreferredInput", state.preferred()),
        "OnScreenKeyboardVisible" => Value::Bool(state.keyboard.get().is_some()),
        "OnScreenKeyboardPosition" => part(0),
        "OnScreenKeyboardSize" => part(2),
        "UserHeadCFrame" => Value::CFrame(CFrame::IDENTITY),
        _ => return None,
    })
}

/// The properties that follow from the devices.
const FOLLOW: [&str; 11] = [
    "TouchEnabled",
    "TouchScreenEnabled",
    "KeyboardEnabled",
    "MouseEnabled",
    "GamepadEnabled",
    "AccelerometerEnabled",
    "GyroscopeEnabled",
    "PreferredInput",
    "OnScreenKeyboardPosition",
    "OnScreenKeyboardSize",
    "OnScreenKeyboardVisible",
];

pub(super) fn worked_out(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> Option<Value> {
    let value = property(&shared.devices, key)?;
    (model.is_a(id, SERVICE) == Ok(true)).then_some(value)
}

/// Writes what follows from the devices into the tree, so that a change of it is told.
fn settle(shared: &Shared) {
    let mut model = shared.model.borrow_mut();
    if let Some(service) = model.service(SERVICE) {
        for name in FOLLOW {
            if let Some(value) = property(&shared.devices, name) {
                set_if_changed(&mut model, service, name, value);
            }
        }
    }
}

/// Fires a signal of `UserInputService`.
pub(super) fn tell(shared: &Shared, signal: &str, args: &[Value]) {
    let service = shared.model.borrow().service(SERVICE);
    if let Some(service) = service {
        fire(shared, service, signal, args);
    }
}

/// A device was used: what follows from which was used last.
pub(super) fn used(shared: &Shared, kind: &str) {
    let state = &shared.devices;
    state.idle.set(0.0);
    state.tell_idle.set(IDLE_AFTER);
    let Some(kind) = number(&shared.model.borrow(), "UserInputType", kind) else {
        return;
    };
    if kind == NO_TYPE || state.last.replace(kind) == kind {
        return;
    }
    let pad = (FIRST_PAD..FIRST_PAD + PADS as u32).contains(&kind);
    if state.by_pad.replace(pad) != pad {
        settle(shared);
    }
    let kind = Value::enum_item("UserInputType", kind);
    tell(shared, "LastInputTypeChanged", &[kind]);
}

/// Time goes by for a player that does nothing.
pub(crate) fn idle(shared: &Shared, seconds: f64) {
    let state = &shared.devices;
    let idle = state.idle.get() + seconds;
    state.idle.set(idle);
    if idle < state.tell_idle.get() {
        return;
    }
    state.tell_idle.set(idle + IDLE_AGAIN);
    let player = local_player(&shared.model.borrow());
    if let Some(player) = player {
        fire(shared, player, "Idled", &[Value::Number(idle)]);
    }
}

/// `Players.LocalPlayer`.
pub(crate) fn local_player(model: &DataModel) -> Option<InstanceId> {
    let players = model.service("Players")?;
    model.read(players).instance("LocalPlayer")
}

/// The local player's character.
pub(crate) fn local_character(model: &DataModel) -> Option<InstanceId> {
    model.read(local_player(model)?).instance("Character")
}

fn at_rest(value: f32) -> f32 {
    if value.abs() < DEAD {
        0.0
    } else {
        value.clamp(-1.0, 1.0)
    }
}

/// Takes in an event of a device other than the keyboard, the mouse and the fingers. What
/// comes of it is reported to `input`.
pub(super) fn deliver(shared: &Shared, event: InputEvent, input: &mut dyn FnMut(Report)) {
    let state = &shared.devices;
    match event {
        InputEvent::Devices(has) => {
            state.has.set(has);
            settle(shared);
            super::buttons::settle(shared);
        }
        InputEvent::PadConnected { pad, kind, rumble } => {
            let Some(place) = PAD_NAMES.get(usize::from(pad)) else {
                return;
            };
            debug_assert!(!place.is_empty());
            state.pads.borrow_mut()[usize::from(pad)] = Some(Pad {
                kind,
                rumble,
                buttons: Default::default(),
                sticks: Default::default(),
            });
            settle(shared);
            tell(shared, "GamepadConnected", &[pad_type(usize::from(pad))]);
        }
        InputEvent::PadDisconnected(pad) => {
            let nth = usize::from(pad);
            let there = state.pads.borrow().get(nth).copied().flatten();
            let Some(there) = there else {
                return;
            };
            // What was held is let go of first.
            rest(shared, pad, &there, input);
            state.pads.borrow_mut()[nth] = None;
            settle(shared);
            tell(shared, "GamepadDisconnected", &[pad_type(nth)]);
        }
        InputEvent::PadButton { pad, button, value } => {
            let nth = usize::from(pad);
            let value = at_rest(value).max(0.0);
            let before = {
                let mut pads = state.pads.borrow_mut();
                let Some(Some(there)) = pads.get_mut(nth) else {
                    return;
                };
                std::mem::replace(&mut there.buttons[button as usize], value)
            };
            if before == value {
                return;
            }
            let phase = match (before > 0.0, value > 0.0) {
                (false, true) => "Begin",
                (true, true) => "Change",
                _ => "End",
            };
            input(Report {
                source: Source::PadButton(pad, button),
                kind: PAD_NAMES[nth],
                state: phase,
                key_code: key_number(shared, button.name()),
                position: [0.0, 0.0, value],
                delta: [0.0, 0.0, value - before],
            });
        }
        InputEvent::PadStick {
            pad,
            stick,
            position,
        } => {
            let nth = usize::from(pad);
            let long = position[0].hypot(position[1]);
            let position = if long < DEAD {
                [0.0; 2]
            } else {
                position.map(|n| n / long.max(1.0))
            };
            let before = {
                let mut pads = state.pads.borrow_mut();
                let Some(Some(there)) = pads.get_mut(nth) else {
                    return;
                };
                std::mem::replace(&mut there.sticks[stick as usize], position)
            };
            if before == position {
                return;
            }
            let [x, y] = position;
            input(Report {
                source: Source::Stick(pad, stick),
                kind: PAD_NAMES[nth],
                state: "Change",
                key_code: key_number(shared, stick.name()),
                position: [x, y, 0.0],
                delta: [x - before[0], y - before[1], 0.0],
            });
        }
        InputEvent::ScreenKeyboard(place) => {
            state.keyboard.set(place);
            settle(shared);
        }
        InputEvent::Motion(motion) => sensed(shared, motion),
        _ => {}
    }
}

/// Lets go of all that is held on a gamepad.
fn rest(shared: &Shared, pad: u8, held: &Pad, input: &mut dyn FnMut(Report)) {
    for (button, _) in PAD_BUTTONS {
        if held.buttons[button as usize] > 0.0 {
            let value = 0.0;
            deliver(shared, InputEvent::PadButton { pad, button, value }, input);
        }
    }
    for stick in [Stick::Left, Stick::Right] {
        let position = [0.0; 2];
        let rest = InputEvent::PadStick {
            pad,
            stick,
            position,
        };
        deliver(shared, rest, input);
    }
}

/// Lets go of all that is held on every gamepad.
pub(super) fn let_go(shared: &Shared, input: &mut dyn FnMut(Report)) {
    let pads = *shared.devices.pads.borrow();
    for (pad, held) in (0u8..).zip(pads) {
        if let Some(held) = held {
            rest(shared, pad, &held, input);
        }
    }
}

/// A sensor spoke.
fn sensed(shared: &Shared, motion: Motion) {
    let (source, kind, signal, position) = match motion {
        Motion::Acceleration(to) => (
            Source::Acceleration,
            "Accelerometer",
            "DeviceAccelerationChanged",
            to,
        ),
        Motion::Gravity(to) => (Source::Gravity, "Accelerometer", "DeviceGravityChanged", to),
        Motion::Rotation { turned, at } => {
            shared.devices.turned.set(at);
            (Source::Rotation, "Gyro", "DeviceRotationChanged", turned)
        }
    };
    let report = Report {
        source,
        kind,
        state: "Change",
        key_code: 0,
        position,
        delta: [0.0; 3],
    };
    super::bindings::sensed(shared, motion);
    if let Some(object) = super::report::shown(shared, &report) {
        let mut args = vec![Value::Instance(Some(object))];
        if let Motion::Rotation { at, .. } = motion {
            args.push(Value::CFrame(at));
        }
        tell(shared, signal, &args);
    }
}

// ----- Methods -----

fn get_last_input_type(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let last = Value::enum_item("UserInputType", s.devices.last.get());
    one(lua, s, &last)
}

fn pads_where(s: &Shared, says: impl Fn(usize, &Option<Pad>) -> bool) -> Vec<Value> {
    let pads = s.devices.pads.borrow();
    let found = pads.iter().enumerate().filter(|(nth, pad)| says(*nth, pad));
    found.map(|(nth, _)| pad_type(nth)).collect()
}

fn get_connected(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let found = pads_where(s, |_, pad| pad.is_some());
    Ok(MultiValue::from_iter([list(lua, s, &found)?]))
}

/// The gamepad a `UserInputType` argument names: its number, and it if it is there.
pub(super) fn pad_arg(s: &Shared, args: &Args) -> mlua::Result<Option<(usize, Pad)>> {
    let nth = item(args, 1, "UserInputType")?.wrapping_sub(FIRST_PAD) as usize;
    let pads = s.devices.pads.borrow();
    Ok(pads.get(nth).copied().flatten().map(|pad| (nth, pad)))
}

fn get_gamepad_connected(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::Bool(pad_arg(s, args)?.is_some()))
}

/// The object of everything a gamepad has, as it is now.
fn get_state(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let table = lua.create_table()?;
    if let Some((nth, pad)) = pad_arg(s, args)? {
        let id = nth as u8;
        let buttons = PAD_BUTTONS.iter().map(|(button, name)| {
            let value = pad.buttons[*button as usize];
            (Source::PadButton(id, *button), *name, [0.0, 0.0, value])
        });
        let sticks = [Stick::Left, Stick::Right].map(|stick| {
            let [x, y] = pad.sticks[stick as usize];
            (Source::Stick(id, stick), stick.name(), [x, y, 0.0])
        });
        for (source, name, position) in buttons.chain(sticks) {
            let new = !super::report::is_made(s, source);
            let Some(object) = object(s, source) else {
                continue;
            };
            if new {
                // Nothing was heard of it yet.
                let state = if position[2] > 0.0 { "Begin" } else { "End" };
                super::report::shown(
                    s,
                    &Report {
                        source,
                        kind: PAD_NAMES[nth],
                        state,
                        key_code: key_number(s, name),
                        position,
                        delta: [0.0; 3],
                    },
                );
            }
            table.raw_push(s.instance(lua, object)?)?;
        }
    }
    Ok(MultiValue::from_iter([LuaValue::Table(table)]))
}

fn get_supported(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let mut found = Vec::new();
    if pad_arg(s, args)?.is_some() {
        let buttons = PAD_BUTTONS.iter().map(|(_, name)| *name);
        for name in buttons.chain(["Thumbstick1", "Thumbstick2"]) {
            found.push(Value::enum_item("KeyCode", key_number(s, name)));
        }
    }
    Ok(MultiValue::from_iter([list(lua, s, &found)?]))
}

fn supports(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let there = pad_arg(s, args)?.is_some();
    let key = item(args, 2, "KeyCode")?;
    let mut names = PAD_BUTTONS.iter().map(|(_, name)| *name);
    let has = names.any(|name| key_number(s, name) == key)
        || ["Thumbstick1", "Thumbstick2"]
            .iter()
            .any(|name| key_number(s, name) == key);
    one(lua, s, &Value::Bool(there && has))
}

fn is_button_down(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let pad = pad_arg(s, args)?;
    let key = item(args, 2, "KeyCode")?;
    let down = pad.is_some_and(|(_, pad)| {
        PAD_BUTTONS
            .iter()
            .any(|(button, name)| pad.buttons[*button as usize] > 0.0 && key_number(s, name) == key)
    });
    one(lua, s, &Value::Bool(down))
}

fn get_navigation(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let found = pads_where(s, |nth, _| s.devices.navigates(nth as u8));
    Ok(MultiValue::from_iter([list(lua, s, &found)?]))
}

/// The bit of the gamepad an argument names; none for what is no gamepad.
fn pad_bit(args: &Args) -> mlua::Result<u8> {
    let nth = item(args, 1, "UserInputType")?.wrapping_sub(FIRST_PAD);
    Ok(1u8.checked_shl(nth).unwrap_or(0))
}

fn is_navigation(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let is = s.devices.navigates.get() & pad_bit(args)? != 0;
    one(lua, s, &Value::Bool(is))
}

fn set_navigation(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let bit = pad_bit(args)?;
    let on = !matches!(args.get(2), LuaValue::Nil | LuaValue::Boolean(false));
    let now = s.devices.navigates.get();
    s.devices
        .navigates
        .set(if on { now | bit } else { now & !bit });
    nothing()
}

fn key_name(s: &Shared, args: &Args) -> mlua::Result<String> {
    let key = item(args, 1, "KeyCode")?;
    let model = s.model.borrow();
    let item = model.class_db().enum_item("KeyCode", key);
    Ok(item.map(|item| item.name.to_string()).unwrap_or_default())
}

fn get_string(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = key_name(s, args)?;
    let short = !args.get(2).is_nil() && item(args, 2, "KeyCodeStringFormat")? == 1;
    let text = key_names::string(&name, s.devices.pad_kind(), short);
    one(lua, s, &Value::string(text))
}

fn get_image(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = key_name(s, args)?;
    let image = key_names::image(&name, s.devices.pad_kind());
    one(lua, s, &Value::string(image))
}

/// The object of a sensor. One that never spoke says nothing moves.
fn sensor(lua: &Lua, s: &Shared, source: Source, kind: &'static str) -> mlua::Result<LuaValue> {
    if !super::report::is_made(s, source) {
        let report = Report {
            source,
            kind,
            state: "Change",
            key_code: 0,
            position: [0.0; 3],
            delta: [0.0; 3],
        };
        super::report::shown(s, &report);
    }
    match object(s, source) {
        Some(object) => s.instance(lua, object),
        None => Ok(LuaValue::Nil),
    }
}

fn get_acceleration(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let object = sensor(lua, s, Source::Acceleration, "Accelerometer")?;
    Ok(MultiValue::from_iter([object]))
}

fn get_gravity(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let object = sensor(lua, s, Source::Gravity, "Accelerometer")?;
    Ok(MultiValue::from_iter([object]))
}

fn get_rotation(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let object = sensor(lua, s, Source::Rotation, "Gyro")?;
    let at = s.to_lua(lua, &Value::CFrame(s.devices.turned.get()))?;
    Ok(MultiValue::from_iter([object, at]))
}

/// No headset is worn, so each part of the body is where it starts.
fn get_user_cframe(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    item(args, 1, "UserCFrame")?;
    one(lua, s, &Value::CFrame(CFrame::IDENTITY))
}

fn recenter(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    nothing()
}
