//! The page's fingers, gamepads, sensors and on-screen keyboard as the engine's input,
//! and what the page reads back of them: which motors to run and whether to keep the
//! keyboard up.
//!
//! A browser has no events for a gamepad's buttons: the page reads each gamepad before
//! each frame and hands it over whole, and what changed since is told here.

use placewright_core::input::{Devices, Motion, PadButton, PadKind, Stick, TouchPhase, PADS};
use placewright_core::value::CFrame;
use placewright_script::InputEvent;
use wasm_bindgen::prelude::*;

use crate::{page_display, BrowserClient};

/// What a metre each second each second is of the pull of gravity.
const GRAVITY: f32 = 1.0 / 9.80665;
/// How much further apart two fingers on a trackpad count as for one pixel the page
/// says it would scroll while it zooms.
const PINCH: f64 = 0.01;

/// A gamepad as it was last seen.
#[derive(Clone, Copy, Default)]
struct Seen {
    buttons: [f32; 16],
    sticks: [[f32; 2]; 2],
}

/// What the page has told of its devices.
#[derive(Default)]
pub(crate) struct PageDevices {
    pads: [Option<Seen>; PADS],
    /// How the device was turned when it was last told, as `alpha`, `beta` and `gamma`.
    turned: Option<[f64; 3]>,
}

#[wasm_bindgen]
impl BrowserClient {
    /// What the player has to play with, when the page starts and when it finds out
    /// more. `touch` says it is played by touch, `touch_screen` that the screen feels
    /// fingers at all, and `sensors` that the device says how it is moved.
    pub fn devices(
        &mut self,
        keyboard: bool,
        mouse: bool,
        touch: bool,
        touch_screen: bool,
        sensors: bool,
    ) {
        self.push(InputEvent::Devices(Devices {
            keyboard,
            mouse,
            touch,
            touch_screen,
            accelerometer: sensors,
            gyroscope: sensors,
        }));
    }

    /// A finger came onto the canvas (`phase` 0), moved (1), left it (2) or was taken
    /// away by the browser (3). A finger that comes or leaves is when the browser lets
    /// the page's audio start.
    pub fn touch(&mut self, id: f64, phase: u8, x: f32, y: f32) {
        let phase = match phase {
            0 => TouchPhase::Began,
            1 => TouchPhase::Moved,
            2 => TouchPhase::Ended,
            _ => TouchPhase::Cancelled,
        };
        if matches!(phase, TouchPhase::Began | TouchPhase::Ended) {
            self.audio.unlock();
        }
        self.push(InputEvent::Touch {
            // Some browsers number fingers below nought.
            id: id as i64 as u64,
            phase,
            position: page_display().to_game([x, y]),
        });
    }

    /// Two fingers moved apart or together on a trackpad: a browser says it as a wheel
    /// turned with Control held.
    pub fn pinch(&mut self, delta_y: f64) {
        self.push(InputEvent::Trackpad {
            pan: [0.0; 2],
            pinch: (-delta_y * PINCH) as f32,
        });
    }

    /// A gamepad of the standard layout as it is now: how far each button is pressed and
    /// where the sticks are, down being positive as a browser has it.
    pub fn pad(&mut self, index: usize, id: &str, rumble: bool, buttons: &[f32], axes: &[f32]) {
        if index >= PADS {
            return;
        }
        let pad = index as u8;
        let before = self.devices.pads[index].unwrap_or_else(|| {
            self.push(InputEvent::PadConnected {
                pad,
                kind: kind(id),
                rumble,
            });
            Seen::default()
        });
        let mut now = Seen::default();
        for (to, value) in now.buttons.iter_mut().zip(buttons) {
            *to = *value;
        }
        for (stick, pair) in now.sticks.iter_mut().zip(axes.chunks_exact(2)) {
            *stick = [pair[0], -pair[1]];
        }
        self.devices.pads[index] = Some(now);
        for (at, value) in now.buttons.iter().enumerate() {
            let button = PadButton::from_standard(at);
            if let Some(button) = button.filter(|_| *value != before.buttons[at]) {
                self.push(InputEvent::PadButton {
                    pad,
                    button,
                    value: *value,
                });
            }
        }
        for (at, stick) in [Stick::Left, Stick::Right].into_iter().enumerate() {
            if now.sticks[at] != before.sticks[at] {
                self.push(InputEvent::PadStick {
                    pad,
                    stick,
                    position: now.sticks[at],
                });
            }
        }
    }

    /// A gamepad is not there, whether it went or never was.
    pub fn pad_gone(&mut self, index: usize) {
        let pad = self.devices.pads.get_mut(index);
        if pad.is_some_and(|pad| pad.take().is_some()) {
            self.push(InputEvent::PadDisconnected(index as u8));
        }
    }

    /// The gamepads whose motors are to run differently from now on: for each, its
    /// number and how hard the large and the small motor run, from 0 to 1.
    pub fn rumble(&mut self) -> Vec<f32> {
        let Some(client) = &self.client else {
            return Vec::new();
        };
        let asked = client.runtime.take_rumble();
        asked
            .iter()
            .flat_map(|asked| [f32::from(asked.pad), asked.motors[0], asked.motors[1]])
            .collect()
    }

    /// The device sped up, in metres each second each second, without gravity.
    pub fn accelerated(&mut self, x: f32, y: f32, z: f32) {
        let motion = Motion::Acceleration([x, y, z].map(|way| way * GRAVITY));
        self.push(InputEvent::Motion(motion));
    }

    /// The device is turned so: the event's `alpha`, `beta` and `gamma`, in degrees.
    pub fn turned(&mut self, alpha: f64, beta: f64, gamma: f64) {
        let angles = [alpha, beta, gamma].map(f64::to_radians);
        let before = self.devices.turned.replace(angles).unwrap_or(angles);
        let [alpha, beta, gamma] = angles;
        // The event turns the device about its own z, x and y in that order, with the
        // sky along z; here the sky is along y.
        let about = |axis: [f32; 3], angle: f64| CFrame::from_axis_angle(axis, angle);
        let at = about([1.0, 0.0, 0.0], -std::f64::consts::FRAC_PI_2)
            .times(&about([0.0, 0.0, 1.0], alpha))
            .times(&about([1.0, 0.0, 0.0], beta))
            .times(&about([0.0, 1.0, 0.0], gamma));
        let gravity = at.vector_to_object([0.0, -1.0, 0.0]);
        self.push(InputEvent::Motion(Motion::Gravity(gravity)));
        let step = |now: f64, before: f64| {
            let whole = std::f64::consts::TAU;
            ((now - before + whole * 1.5).rem_euclid(whole) - whole / 2.0) as f32
        };
        self.push(InputEvent::Motion(Motion::Rotation {
            turned: [
                step(beta, before[1]),
                step(gamma, before[2]),
                step(alpha, before[0]),
            ],
            at,
        }));
    }

    /// The on-screen keyboard covers this part of the canvas, in its pixels, or none of
    /// it with a height of nought.
    pub fn screen_keyboard(&mut self, y: f32, height: f32) {
        let display = page_display();
        let [width, _] = display.viewport(self.size);
        let [y, height] = display.to_game([y, height]);
        let place = (height > 0.0).then_some([0.0, y, width, height]);
        self.push(InputEvent::ScreenKeyboard(place));
    }

    /// Whether a finger that taps there begins to type, so the page brings the keyboard
    /// up while it hears the tap: a browser allows it at no other time.
    pub fn text_box_at(&self, x: f32, y: f32) -> bool {
        let client = self.client.as_ref();
        client.is_some_and(|client| {
            let at = page_display().to_game([x, y]);
            client.runtime.text_box_at(at)
        })
    }

    /// Whether the player is typing in a text box, so the page keeps the keyboard up.
    pub fn typing(&self) -> bool {
        let client = self.client.as_ref();
        client.is_some_and(|client| client.runtime.is_typing())
    }
}

/// What prints a gamepad has on its buttons, by what the browser calls it: its name,
/// and in most browsers the number of who made it.
fn kind(id: &str) -> PadKind {
    let id = id.to_lowercase();
    let named = |words: &[&str]| words.iter().any(|word| id.contains(word));
    if named(&["xbox", "xinput", "045e"]) {
        PadKind::Xbox
    } else if named(&["playstation", "dualshock", "dualsense", "054c"]) {
        PadKind::PlayStation
    } else {
        PadKind::Plain
    }
}
