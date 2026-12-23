//! What works the game: the window's keys and mouse, the pointer as scripts ask for
//! it, and recorded input.

use placewright_render::Pointer;
use placewright_scene::cursors::ARROW;
use placewright_script::{InputEvent, MouseBehavior};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, CursorIcon};

use super::game::Game;
use crate::dev::fly_camera::Control;
use crate::dev::replay::Action;
use crate::machine::input;
use crate::window::view::View;

impl Game {
    /// Delivers the recorded input that is due. Returns the pictures to write of
    /// this frame and whether the recording ends the run.
    pub fn replay_due(&mut self) -> (Vec<String>, bool) {
        let mut shots = Vec::new();
        let mut close = false;
        let time = self.client.runtime.time();
        let due = self.replay.as_mut().map(|replay| replay.due(time));
        for action in due.unwrap_or_default() {
            match action {
                Action::Input(InputEvent::MouseMove { delta, .. }) => {
                    // A held pointer reports movement and stays where it is.
                    if !self.locked() {
                        self.pointer = [self.pointer[0] + delta[0], self.pointer[1] + delta[1]];
                    }
                    self.client.runtime.push_input(InputEvent::MouseMove {
                        position: self.pointer,
                        delta,
                    });
                }
                Action::Input(event) => self.client.runtime.push_input(event),
                Action::Text(text) => {
                    for letter in text.chars() {
                        self.client.runtime.push_input(InputEvent::Text(letter));
                    }
                }
                Action::Screenshot(path) => shots.push(path),
                Action::Close => close = true,
            }
        }
        (shots, close)
    }

    /// Holds, frees, hides or shows the pointer as scripts last asked, and says what
    /// pointer the picture is to hold.
    ///
    /// A free pointer is the window system's, wearing our image. A held one is hidden
    /// and drawn in the picture instead, where it stays exactly still and moves with
    /// the camera's own frame; the real one is put back under it every frame, and what
    /// the mouse did in between still arrives as movement of the device.
    pub fn apply_pointer_mode(&mut self, view: &View, focused: bool) -> Option<Pointer> {
        let wanted = (
            self.client.runtime.mouse_behavior(),
            self.client.runtime.mouse_icon_enabled(),
            self.client.runtime.mouse_icon(),
        );
        if wanted != self.pointer_mode {
            let was_held_at = self.held_at;
            self.held_at = match wanted.0 {
                MouseBehavior::Default => None,
                MouseBehavior::LockCenter => Some(view.middle()),
                // Where it was when it was first held.
                MouseBehavior::LockCurrentPosition => Some(self.held_at.unwrap_or(self.pointer)),
            };
            // A platform that cannot hold the pointer leaves it free.
            let _ = view.window.set_cursor_grab(match self.held_at {
                Some(_) => CursorGrabMode::Confined,
                None => CursorGrabMode::None,
            });
            // A window system may keep a held, hidden pointer somewhere of its own:
            // Windows keeps it at the middle of the window. Once it is let go it is put
            // back where it was held, before it is shown.
            if let (Some(at), None, true) = (was_held_at, self.held_at, focused) {
                view.put_pointer(at);
            }
            view.window
                .set_cursor_visible(wanted.1 && self.held_at.is_none());
            // A name no pointer was made for shows the usual one.
            let cursor = view
                .cursors
                .iter()
                .find(|cursor| cursor.name == wanted.2)
                .or_else(|| view.cursors.iter().find(|cursor| cursor.name == ARROW));
            match cursor {
                Some(cursor) => view.window.set_cursor(cursor.system.clone()),
                None => view.window.set_cursor(CursorIcon::Default),
            }
            self.pointer_image = cursor.map(|cursor| (cursor.name, cursor.hot, cursor.size));
            self.pointer_mode = wanted;
        }
        if self.pointer_mode.0 == MouseBehavior::LockCenter {
            // The window may have changed size.
            self.held_at = Some(view.middle());
        }
        let at = self.held_at?;
        self.pointer = at;
        if focused {
            view.put_pointer(at);
        }
        let (name, hot, size) = self.pointer_image?;
        self.pointer_mode.1.then(|| Pointer {
            image: name.into(),
            position: [at[0] - hot[0], at[1] - hot[1]],
            size,
        })
    }

    pub fn locked(&self) -> bool {
        self.pointer_mode.0 != MouseBehavior::Default
    }

    /// Takes in what the window says, as input for the game.
    pub fn window_event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    if let Some(control) = control_of(key) {
                        self.camera.hold(control, event.state.is_pressed());
                    }
                    if let Some(key) = input::key(key) {
                        self.client.runtime.push_input(if event.state.is_pressed() {
                            InputEvent::KeyDown(key)
                        } else {
                            InputEvent::KeyUp(key)
                        });
                    }
                }
                // What the key types, by the user's own layout.
                let typed = event.text.as_deref().filter(|_| event.state.is_pressed());
                for letter in typed.unwrap_or_default().chars() {
                    self.client.runtime.push_input(InputEvent::Text(letter));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                if *button == MouseButton::Right {
                    self.camera.hold(Control::Look, pressed);
                }
                if let Some(button) = input::button(*button) {
                    self.client.runtime.push_input(if pressed {
                        InputEvent::MouseButtonDown(button)
                    } else {
                        InputEvent::MouseButtonUp(button)
                    });
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // While the pointer is held it stays where it is held, and movement
                // comes from the device instead.
                if !self.locked() {
                    let position = [position.x as f32, position.y as f32];
                    let delta = [position[0] - self.pointer[0], position[1] - self.pointer[1]];
                    self.pointer = position;
                    self.client
                        .runtime
                        .push_input(InputEvent::MouseMove { position, delta });
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => *lines,
                    MouseScrollDelta::PixelDelta(pixels) => pixels.y as f32 / 120.0,
                };
                self.client
                    .runtime
                    .push_input(InputEvent::MouseWheel(notches));
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.camera.release_all();
                }
                self.client.runtime.push_input(if *focused {
                    InputEvent::FocusGained
                } else {
                    InputEvent::FocusLost
                });
            }
            _ => {}
        }
    }
}

/// The camera control a key works, if any.
fn control_of(key: KeyCode) -> Option<Control> {
    Some(match key {
        KeyCode::KeyW => Control::Forward,
        KeyCode::KeyS => Control::Back,
        KeyCode::KeyA => Control::Left,
        KeyCode::KeyD => Control::Right,
        KeyCode::KeyE => Control::Up,
        KeyCode::KeyQ => Control::Down,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Control::Fast,
        _ => return None,
    })
}
