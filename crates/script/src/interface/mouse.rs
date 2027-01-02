//! The mouse as an object: what `Player:GetMouse` gives and `Tool.Equipped` hands over,
//! and what it points at.

use std::cell::{Cell, OnceCell};

use mlua::{Lua, MultiValue};
use placewright_core::input::{InputEvent, Key, MouseButton};
use placewright_core::players::local_player;
use placewright_core::value::vector::{add, scale};
use placewright_core::value::CFrame;
use placewright_core::world::{Filter, PartHit};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::INSET;

use super::devices::local_character;
use super::{one, Methods};
use crate::camera::lens;
use crate::runtime::call::Args;
use crate::runtime::signal::fire;
use crate::runtime::Shared;
use crate::values::small_types::ray;
use crate::world::camera::current;

const CLASS: &str = "Mouse";

pub(super) const SIGNALS: &[&str] = &[
    "Button1Down",
    "Button1Up",
    "Button2Down",
    "Button2Up",
    "Idle",
    "KeyDown",
    "KeyUp",
    "Move",
    "WheelBackward",
    "WheelForward",
];

/// How far the mouse reaches into the world, in studs.
const REACH: f32 = 1000.0;

/// The one mouse there is.
#[derive(Default)]
pub(crate) struct MouseState {
    object: OnceCell<InstanceId>,
    /// Whether anything happened to it since the last frame.
    busy: Cell<bool>,
    /// The tool that was last seen in the hand.
    tool: Cell<Option<InstanceId>>,
}

pub(super) const METHODS: Methods = ("Player", &[("GetMouse", get)]);

/// The mouse's object, made on first use.
fn object(shared: &Shared) -> Option<InstanceId> {
    if let Some(id) = shared.mouse.object.get() {
        return Some(*id);
    }
    let made = shared.model.borrow_mut().create_unchecked("PlayerMouse");
    let id = made.ok()?;
    Some(*shared.mouse.object.get_or_init(|| id))
}

/// The image scripts want as the pointer through `Mouse.Icon`.
pub(super) fn icon(shared: &Shared, model: &DataModel) -> Option<String> {
    let id = *shared.mouse.object.get()?;
    let icon = model.read(id).content_id("Icon").to_string();
    (!icon.is_empty()).then_some(icon)
}

/// The player clicked in the world: with a tool in the hand, its `Humanoid` says where.
fn aim(shared: &Shared) {
    let Some(mouse) = object(shared) else {
        return;
    };
    let mut model = shared.model.borrow_mut();
    if held_tool(&model).is_none() {
        return;
    }
    let person = local_character(&model).and_then(|character| {
        model
            .find_first_child_of_class(character, "Humanoid")
            .ok()?
    });
    if let Some((person, hit)) = person.zip(hit(shared, &model, mouse)) {
        // Fails only for a `Humanoid` already gone.
        let _ = model.set_unchecked(person, "TargetPoint", Value::Vector3(hit.point));
    }
}

fn tell(shared: &Shared, signal: &str, args: &[Value]) {
    if let Some(id) = shared.mouse.object.get() {
        shared.mouse.busy.set(true);
        fire(shared, *id, signal, args);
    }
}

/// The key as the older key signals say it: its `KeyCode`'s number as one letter.
fn letter(shared: &Shared, key: Key) -> Value {
    let number = super::report::key_number(shared, key.name());
    let letter = char::from((number % 256) as u8);
    Value::string(letter.to_lowercase().to_string())
}

/// Tells what an event of the keyboard and the mouse is to the mouse's listeners. One the
/// interface or an action `took` presses nothing in the world.
pub(super) fn heard(shared: &Shared, event: InputEvent, took: bool) {
    let button = |button: MouseButton, down: bool| match (button, down) {
        (MouseButton::Left, true) => Some("Button1Down"),
        (MouseButton::Left, false) => Some("Button1Up"),
        (MouseButton::Right, true) => Some("Button2Down"),
        (MouseButton::Right, false) => Some("Button2Up"),
        _ => None,
    };
    let signal = match event {
        InputEvent::MouseMove { .. } => Some("Move"),
        InputEvent::MouseButtonDown(which) if !took => button(which, true),
        InputEvent::MouseButtonUp(which) if !took => button(which, false),
        InputEvent::MouseWheel(turned) if !took && turned > 0.0 => Some("WheelForward"),
        InputEvent::MouseWheel(turned) if !took && turned < 0.0 => Some("WheelBackward"),
        _ => None,
    };
    if let Some(signal) = signal {
        tell(shared, signal, &[]);
    }
    if !took && event == InputEvent::MouseButtonDown(MouseButton::Left) {
        aim(shared);
    }
    match event {
        InputEvent::KeyDown(key) if !took => tell(shared, "KeyDown", &[letter(shared, key)]),
        InputEvent::KeyUp(key) => tell(shared, "KeyUp", &[letter(shared, key)]),
        _ => {}
    }
}

/// A finger tapped the world, which is a click there.
pub(super) fn tapped(shared: &Shared) {
    aim(shared);
    tell(shared, "Button1Down", &[]);
    tell(shared, "Button1Up", &[]);
}

/// The tool in the local character's hand.
pub(super) fn held_tool(model: &DataModel) -> Option<InstanceId> {
    let character = local_character(model)?;
    model.find_first_child_of_class(character, "Tool").ok()?
}

/// What `BindActivate` bound was pressed or let go of: a click, and the use of a tool.
pub(super) fn activate(shared: &Shared, down: bool) {
    tell(shared, if down { "Button1Down" } else { "Button1Up" }, &[]);
    let mut model = shared.model.borrow_mut();
    if let Some(tool) = held_tool(&model) {
        if !model.read(tool).flag("ManualActivationOnly", false) {
            let mut server = shared.players.borrow_mut();
            server.activate(&mut model, tool, down);
        }
    }
}

/// Readies the mouse for the tools of whoever plays here, and tells that one was taken in
/// the hand or put away.
pub(super) fn begin_frame(shared: &Shared) {
    if local_player(&shared.model.borrow()).is_none() {
        return;
    }
    if shared.mouse.object.get().is_none() {
        if let Some(mouse) = object(shared) {
            shared.players.borrow_mut().set_mouse(mouse);
        }
    }
    let now = held_tool(&shared.model.borrow());
    let before = shared.mouse.tool.replace(now);
    if before == now {
        return;
    }
    let Some(service) = shared.model.borrow().service("ContextActionService") else {
        return;
    };
    for (tool, signal) in [(before, "LocalToolUnequipped"), (now, "LocalToolEquipped")] {
        if tool.is_some() {
            fire(shared, service, signal, &[Value::Instance(tool)]);
        }
    }
}

/// A frame in which nothing happened to the mouse is one it was idle in.
pub(crate) fn frame(shared: &Shared) {
    if !shared.mouse.busy.replace(false) {
        tell(shared, "Idle", &[]);
        shared.mouse.busy.set(false);
    }
}

/// Where the mouse looks from, and which way.
fn line(shared: &Shared, model: &DataModel) -> Option<([f32; 3], [f32; 3])> {
    let camera = current(model)?;
    Some(lens(shared, model, camera).ray(shared.input.position.get(), 0.0))
}

/// What the mouse points at: not the local character, nor what is in `TargetFilter`.
fn hit(shared: &Shared, model: &DataModel, mouse: InstanceId) -> Option<PartHit> {
    let (from, direction) = line(shared, model)?;
    let ignored = [
        local_character(model),
        model.read(mouse).instance("TargetFilter"),
    ];
    let skip = |part: InstanceId| {
        ignored
            .iter()
            .flatten()
            .any(|within| part == *within || model.is_descendant_of(part, *within) == Ok(true))
    };
    let world = shared.world.host()?;
    let filter = Filter::past(&skip, false);
    world.cast(model, from, scale(direction, REACH), &filter)
}

/// The side of a part a direction in the world points out of, by the number of its
/// `NormalId` item.
fn side(model: &DataModel, hit: &PartHit) -> u32 {
    let own = match model.read(hit.part).cframe("CFrame") {
        Some(frame) => frame.vector_to_object(hit.normal),
        None => hit.normal,
    };
    let most = [0, 1, 2]
        .into_iter()
        .max_by(|a, b| own[*a].abs().total_cmp(&own[*b].abs()))
        .unwrap_or(0);
    // Right, top and back are 0, 1 and 2, and their opposites follow.
    most as u32 + if own[most] < 0.0 { 3 } else { 0 }
}

pub(super) fn worked_out(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> Option<Value> {
    if model.is_a(id, CLASS) != Ok(true) {
        return None;
    }
    let [x, y] = shared.input.position.get();
    let size = || {
        let camera = current(model)?;
        model.read(camera).pair("ViewportSize")
    };
    let size = |axis: usize| Value::Int(size().map_or(0, |size| size[axis] as i64));
    let from = || line(shared, model).unwrap_or(([0.0; 3], [0.0, 0.0, -1.0]));
    let up = [0.0, 1.0, 0.0];
    Some(match key {
        "X" => Value::Int(x.round() as i64),
        "Y" => Value::Int((y - INSET).round() as i64),
        "ViewSizeX" => size(0),
        "ViewSizeY" => size(1),
        "UnitRay" => {
            let (origin, direction) = from();
            ray(origin, direction)
        }
        "Origin" => {
            let (origin, direction) = from();
            Value::CFrame(CFrame::look_along(origin, direction, up))
        }
        "Hit" => {
            let (origin, direction) = from();
            let at = match hit(shared, model, id) {
                Some(hit) => hit.point,
                None => add(origin, scale(direction, REACH)),
            };
            Value::CFrame(CFrame::look_along(at, direction, up))
        }
        "Target" => Value::Instance(hit(shared, model, id).map(|hit| hit.part)),
        "TargetSurface" => {
            let found = hit(shared, model, id);
            let side = found.map_or(0, |hit| side(model, &hit));
            Value::enum_item("NormalId", side)
        }
        _ => return None,
    })
}

/// Of another player's mouse nothing is known here.
fn get(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let own = local_player(&shared.model.borrow()) == Some(id);
    let mouse = if own { object(shared) } else { None };
    one(lua, shared, &Value::Instance(mouse))
}
