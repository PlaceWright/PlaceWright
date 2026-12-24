//! Fingers: each has an `InputObject` for as long as it stays on the screen, and what they
//! do together is told as gestures.

use std::cell::{Cell, RefCell};

use mlua::Value as LuaValue;
use placewright_core::input::TouchPhase;
use placewright_core::value::vector::sub;
use placewright_core::{InstanceId, Signal, Value};
use placewright_gui::gesture::{Gesture, Gestures, Motion};
use placewright_gui::{InputPhase, INSET};

use super::devices::tell;
use super::input::{screen, take_in};
use super::report::{number, Report, Source};
use crate::remote::carry::{self, Arguments};
use crate::runtime::Shared;

pub(super) const SIGNALS: &[&str] = &[
    "TouchStarted",
    "TouchMoved",
    "TouchEnded",
    "TouchTap",
    "TouchTapInWorld",
    "TouchLongPress",
    "TouchPan",
    "TouchPinch",
    "TouchRotate",
    "TouchSwipe",
    "TouchDrag",
];

/// The gestures a GUI object tells of.
pub(super) const OBJECT_SIGNALS: &[&str] = &[
    "TouchTap",
    "TouchLongPress",
    "TouchPan",
    "TouchPinch",
    "TouchRotate",
    "TouchSwipe",
];

/// The fingers on the screen.
#[derive(Default)]
pub(crate) struct TouchState {
    fingers: RefCell<Vec<Finger>>,
    gestures: RefCell<Gestures>,
    /// Whether the first finger of the gesture came down on the interface.
    sunk: Cell<bool>,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u64,
    at: [f32; 2],
}

/// Something happened to a finger.
pub(super) fn deliver(shared: &Shared, id: u64, phase: TouchPhase, position: [f32; 2]) {
    let state = &shared.touch;
    let (nth, before, count) = {
        let mut fingers = state.fingers.borrow_mut();
        let found = fingers.iter().position(|finger| finger.id == id);
        let nth = match (found, phase) {
            (Some(nth), _) => nth,
            (None, TouchPhase::Began) => {
                fingers.push(Finger { id, at: position });
                fingers.len() - 1
            }
            _ => return,
        };
        let before = std::mem::replace(&mut fingers[nth].at, position);
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            fingers.remove(nth);
        }
        (nth, before, fingers.len())
    };
    let response = {
        super::gui::with(shared, |gui, model, blocked| {
            gui.touch(model, id, phase, position, blocked)
        })
    };
    let response = super::handles::touch(shared, id, nth == 0, phase, position, response);
    let began = phase == TouchPhase::Began;
    if began && count == 1 {
        state.sunk.set(response.sunk);
    }
    if nth == 0 {
        // The first finger is where the mouse is said to be.
        shared.input.position.set(position);
    }
    let [dx, dy] = sub(position, before);
    let (state_name, signal) = match phase {
        TouchPhase::Began => ("Begin", "TouchStarted"),
        TouchPhase::Moved => ("Change", "TouchMoved"),
        TouchPhase::Ended => ("End", "TouchEnded"),
        TouchPhase::Cancelled => ("Cancel", "TouchEnded"),
    };
    let source = Source::Touch(id);
    let report = Report {
        source,
        kind: "Touch",
        state: state_name,
        key_code: 0,
        position: screen(position),
        delta: [dx, dy, 0.0],
    };
    super::bindings::set_pointer(shared, nth);
    let told = take_in(shared, report, response);
    if let Some((object, sunk)) = told {
        let args = [Value::Instance(Some(object)), Value::Bool(sunk)];
        tell(shared, signal, &args);
    }
    let gestures = {
        let mut gestures = state.gestures.borrow_mut();
        match phase {
            TouchPhase::Began => gestures.began(id, position),
            TouchPhase::Moved => gestures.moved(id, position),
            TouchPhase::Ended => gestures.ended(id, false),
            TouchPhase::Cancelled => gestures.ended(id, true),
        }
    };
    if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        super::report::forget(shared, source);
    }
    for gesture in gestures {
        made(shared, &gesture);
    }
}

/// Takes every finger off the screen: the window lost the player.
pub(super) fn release(shared: &Shared) {
    let fingers = shared.touch.fingers.borrow().clone();
    for finger in fingers {
        deliver(shared, finger.id, TouchPhase::Cancelled, finger.at);
    }
}

/// Time goes by: a finger held still becomes a long press.
pub(crate) fn advance(shared: &Shared, seconds: f64) {
    let gestures = shared.touch.gestures.borrow_mut().advance(seconds as f32);
    for gesture in gestures {
        made(shared, &gesture);
    }
}

fn below_bar([x, y]: [f32; 2]) -> [f32; 2] {
    [x, y - INSET]
}

/// Tells of a gesture: the interface under it, then the service.
fn made(shared: &Shared, gesture: &Gesture) {
    let Some(lua) = shared.lua.try_upgrade() else {
        return;
    };
    let phase = match gesture.phase {
        InputPhase::Begin => "Begin",
        InputPhase::Change => "Change",
        InputPhase::End => "End",
    };
    let phase = number(&shared.model.borrow(), "UserInputState", phase).unwrap_or(0);
    let phase = Value::enum_item("UserInputState", phase);
    let direction = |name: &str| {
        let found = number(&shared.model.borrow(), "SwipeDirection", name);
        Value::enum_item("SwipeDirection", found.unwrap_or(0))
    };
    let float = |n: f32| Value::Number(f64::from(n));
    let fingers = Value::Int(gesture.fingers.len() as i64);
    // What comes before the state, and after the list of places if there is one.
    let (signal, places, values) = match gesture.motion {
        Motion::Tap => ("TouchTap", true, vec![]),
        Motion::LongPress => ("TouchLongPress", true, vec![phase]),
        Motion::Pan { total, velocity } => (
            "TouchPan",
            true,
            vec![Value::Vector2(total), Value::Vector2(velocity), phase],
        ),
        Motion::Pinch { scale, velocity } => (
            "TouchPinch",
            true,
            vec![float(scale), float(velocity), phase],
        ),
        Motion::Rotate { rotation, velocity } => (
            "TouchRotate",
            true,
            vec![float(rotation), float(velocity), phase],
        ),
        Motion::Swipe(way) => ("TouchSwipe", false, vec![direction(way.name()), fingers]),
        Motion::Drag(way) => ("TouchDrag", false, vec![direction(way.name()), fingers]),
    };
    let args = |processed: Option<bool>| -> mlua::Result<Value> {
        let mut all: Vec<LuaValue> = Vec::new();
        if places {
            let table = lua.create_table()?;
            for finger in &gesture.fingers {
                let at = Value::Vector2(below_bar(*finger));
                table.raw_push(shared.to_lua(&lua, &at)?)?;
            }
            all.push(LuaValue::Table(table));
        }
        for value in &values {
            all.push(shared.to_lua(&lua, value)?);
        }
        all.extend(processed.map(LuaValue::Boolean));
        let carried = carry::local(shared, &lua, &all)?;
        Ok(Arguments::Local(carried).into_value())
    };
    let under = super::gui::with(shared, |gui, _, blocked| {
        gui.pressed_at(gesture.start, blocked)
    });
    let of_object = OBJECT_SIGNALS.contains(&signal);
    if of_object {
        for target in &under.0 {
            let listened = is_listened(shared, *target, signal);
            if let (true, Ok(args)) = (listened, args(None)) {
                crate::runtime::signal::fire(shared, *target, signal, &[args]);
            }
        }
    }
    let processed = under.1 && hears_gestures(shared, under.0.last().copied());
    if let Ok(args) = args(Some(processed)) {
        tell(shared, signal, &[args]);
    }
    if gesture.motion == Motion::Tap && gesture.fingers.len() == 1 {
        let on_interface = shared.touch.sunk.get();
        let at = Value::Vector2(below_bar(gesture.fingers[0]));
        tell(shared, "TouchTapInWorld", &[at, Value::Bool(on_interface)]);
        if !on_interface {
            super::mouse::tapped(shared);
        }
    }
}

fn is_listened(shared: &Shared, id: InstanceId, signal: &str) -> bool {
    let model = shared.model.borrow();
    model.is_listened(id, &Signal::named(signal))
}

/// Whether anything in the interface an object is in listens for gestures.
fn hears_gestures(shared: &Shared, target: Option<InstanceId>) -> bool {
    let model = shared.model.borrow();
    let mut at = target;
    while let Some(id) = at {
        if model.is_a(id, "LayerCollector") == Ok(true) {
            let all = model.descendants(id).unwrap_or_default();
            return all.into_iter().any(|id| {
                OBJECT_SIGNALS
                    .iter()
                    .any(|signal| model.is_listened(id, &Signal::named(*signal)))
            });
        }
        at = model.parent(id).ok().flatten();
    }
    false
}
