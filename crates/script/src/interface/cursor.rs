//! The gamepad's own pointer: `GamepadService` and `StarterGui.VirtualCursorMode`. The
//! left stick moves it over the interface as the mouse would, and A presses.
//!
//! What draws it is a default script, by `GamepadCursorEnabled` and where the mouse is.

use std::cell::Cell;

use mlua::{Lua, MultiValue};
use placewright_core::input::{InputEvent, MouseButton, PadButton, Stick};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::{Response, INSET};

use super::{nothing, Methods};
use crate::instance::set_if_changed;
use crate::runtime::call::{fail, Args};
use crate::runtime::{OutputLevel, Shared};

const SERVICE: &str = "GamepadService";
const ENABLED: &str = "GamepadCursorEnabled";

pub(super) const METHODS: Methods = (
    SERVICE,
    &[
        ("EnableGamepadCursor", enable),
        ("DisableGamepadCursor", disable),
    ],
);

/// `Enum.VirtualCursorMode.Enabled`. By default there is no cursor.
const MODE_ENABLED: u32 = 2;

/// How fast the stick moves it at most and the other stick scrolls, in pixels a second.
const SPEED: f32 = 900.0;
const SCROLL: f32 = 12.0;

/// How far a stick is pushed that is not at rest.
const REST: f32 = 0.1;

#[derive(Default)]
pub(crate) struct CursorState {
    shown: Cell<bool>,
    push: Cell<[f32; 2]>,
    scroll: Cell<f32>,
    /// Whether A is down on it.
    down: Cell<bool>,
}

/// Whether the place gives the player the cursor, which the button that starts choosing
/// then turns on and off.
pub(super) fn is_given(shared: &Shared) -> bool {
    let model = shared.model.borrow();
    let gui = model.service("StarterGui");
    let mode = gui.and_then(|gui| model.get(gui, "VirtualCursorMode").ok());
    matches!(mode, Some(Value::Enum(mode)) if mode.value == MODE_ENABLED)
}

pub(super) fn toggle(shared: &Shared) {
    let show = !shared.cursor.shown.get();
    if show {
        put(shared, middle(shared));
    }
    set(shared, show);
}

fn set(shared: &Shared, shown: bool) {
    let state = &shared.cursor;
    state.shown.set(shown);
    if !shown {
        state.push.set([0.0; 2]);
        state.scroll.set(0.0);
        if state.down.replace(false) {
            let up = InputEvent::MouseButtonUp(MouseButton::Left);
            let response = super::gui::take(shared, up);
            super::gui::tell(shared, response, None);
        }
    }
    let mut model = shared.model.borrow_mut();
    if let Ok(service) = model.create_service(SERVICE) {
        set_if_changed(&mut model, service, ENABLED, Value::Bool(shown));
    }
}

/// The middle of the screen, where it is until it is moved.
fn middle(shared: &Shared) -> [f32; 2] {
    super::navigation::screen(&shared.model.borrow()).map(|side| side / 2.0)
}

/// Moves it there, or as near as the screen has room.
fn put(shared: &Shared, at: [f32; 2]) {
    let size = super::navigation::screen(&shared.model.borrow());
    let position = [0, 1].map(|axis| at[axis].clamp(0.0, (size[axis] - 1.0).max(0.0)));
    shared.input.position.set(position);
    let moved = InputEvent::MouseMove {
        position,
        delta: [0.0; 2],
    };
    let response = super::gui::take(shared, moved);
    super::gui::tell(shared, response, None);
}

/// Takes what moves or presses the cursor while it is shown. None for an event that is
/// not for it.
pub(super) fn take(shared: &Shared, event: InputEvent) -> Option<Response> {
    let state = &shared.cursor;
    if !state.shown.get() {
        return None;
    }
    let taken = Some(Response {
        sunk: true,
        ..Response::default()
    });
    match event {
        InputEvent::PadStick {
            stick, position, ..
        } => {
            let [x, y] = position.map(|n| if n.abs() < REST { 0.0 } else { n });
            match stick {
                // Up on a stick is up on the screen, where down is more.
                Stick::Left => state.push.set([x, -y]),
                Stick::Right => state.scroll.set(y),
            }
            taken
        }
        InputEvent::PadButton {
            button: PadButton::A,
            value,
            ..
        } => {
            let down = value > 0.0;
            if state.down.replace(down) == down {
                return taken;
            }
            let press = if down {
                InputEvent::MouseButtonDown(MouseButton::Left)
            } else {
                InputEvent::MouseButtonUp(MouseButton::Left)
            };
            Some(super::gui::take(shared, press))
        }
        _ => None,
    }
}

/// The mouse itself was moved: the pointer is its own again.
pub(super) fn mouse_moved(shared: &Shared) {
    if shared.cursor.shown.get() {
        set(shared, false);
    }
}

/// Goes on moving and scrolling as the sticks are pushed.
pub(super) fn advance(shared: &Shared, seconds: f64) {
    let state = &shared.cursor;
    if !state.shown.get() {
        return;
    }
    let push = state.push.get();
    if push != [0.0; 2] {
        // A stick pushed half way moves it a quarter as fast, to aim with.
        let by = push.map(|n| n * n.abs() * SPEED * seconds as f32);
        let at = shared.input.position.get();
        put(shared, [at[0] + by[0], at[1] + by[1]]);
    }
    let turned = state.scroll.get() * SCROLL * seconds as f32;
    if turned != 0.0 {
        let response = super::gui::take(shared, InputEvent::MouseWheel(turned));
        super::gui::tell(shared, response, None);
    }
}

/// The middle of a GUI object where the player sees it, in the window's pixels, or why it
/// has none.
fn middle_of(shared: &Shared, object: InstanceId) -> Result<[f32; 2], &'static str> {
    super::gui::refresh(shared);
    super::gui::with(shared, |gui, model, _| gui.show_choice(model, object));
    super::gui::refresh(shared);
    let model = shared.model.borrow();
    let mut at = Some(object);
    while let Some(id) = at {
        let is = |class: &str| model.is_a(id, class) == Ok(true);
        if is("GuiObject") && !model.read(id).flag("Visible", true) {
            return Err("it is not visible");
        }
        if is("LayerCollector") {
            if !is("ScreenGui") {
                return Err("it is not on the screen");
            }
            if !model.read(id).flag("Enabled", true) {
                return Err("its ScreenGui is not enabled");
            }
            break;
        }
        at = model.parent(id).ok().flatten();
    }
    let pair = |name: &str| model.read(object).pair(name).unwrap_or_default();
    let (from, size) = (pair("AbsolutePosition"), pair("AbsoluteSize"));
    let from = [from[0], from[1] + INSET];
    let screen = super::navigation::screen(&model);
    if (0..2).any(|axis| from[axis] < 0.0 || from[axis] + size[axis] > screen[axis]) {
        return Err("it is off the screen");
    }
    Ok([from[0] + size[0] / 2.0, from[1] + size[1] / 2.0])
}

fn is_in_player_gui(model: &DataModel, object: InstanceId) -> bool {
    let mut at = model.parent(object).ok().flatten();
    while let Some(id) = at {
        if model.is_a(id, "BasePlayerGui") == Ok(true) {
            return true;
        }
        at = model.parent(id).ok().flatten();
    }
    false
}

fn enable(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let at = match args.optional_instance(1)? {
        None => middle(s),
        Some(object) => {
            {
                let model = s.model.borrow();
                if model.is_a(object, "GuiObject") != Ok(true) {
                    return fail("GamepadService:EnableGamepadCursor needs a GuiObject");
                }
                if !is_in_player_gui(&model, object) {
                    return fail(
                        "GamepadService:EnableGamepadCursor needs a GuiObject in the PlayerGui",
                    );
                }
            }
            middle_of(s, object).unwrap_or_else(|why| {
                let text = format!("The gamepad cursor begins in the middle of the screen and not on the object: {why}");
                s.emit(OutputLevel::Warn, &text);
                middle(s)
            })
        }
    };
    put(s, at);
    set(s, true);
    nothing()
}

fn disable(_: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    if s.cursor.shown.get() {
        set(s, false);
    }
    nothing()
}
