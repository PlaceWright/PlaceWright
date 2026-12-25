//! What works the game: the window's keys and mouse, the pointer as scripts ask for
//! it, and recorded input.

use placewright_gui::Edit;
use placewright_render::Pointer;
use placewright_scene::cursors::ARROW;
use placewright_script::{InputEvent, MouseBehavior, MouseButton as Button};
use placewright_view::{Display, WorldView};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, CursorIcon};

use super::game::Game;
use crate::dev::fly_camera::Control;
use crate::dev::replay::Action;
use crate::machine::input;
use crate::screens::menu::Menu;
use crate::screens::ui::Ui;
use crate::window::view::View;

impl Game {
    /// Tells the game of an input, unless the core menu takes it.
    pub fn hear(&self, menu: &mut Option<Menu>, event: InputEvent) {
        let runtime = &self.client.runtime;
        let (at, typing) = (self.mouse.at(), runtime.is_typing());
        if !menu
            .as_mut()
            .is_some_and(|menu| menu.takes(&event, at, typing))
        {
            runtime.push_input(event);
        }
    }

    /// Makes an edit of the text box that is typed in, in its turn among the keys. While
    /// the core menu is open nothing is typed.
    pub fn edit(&self, menu: &Option<Menu>, edit: Edit) {
        let runtime = &self.client.runtime;
        if menu.as_ref().is_some_and(Menu::is_open) || !runtime.is_typing() {
            return;
        }
        let due = runtime.gui().hand(edit);
        runtime.push_input(due);
    }

    /// After the scripts' frame: asks the system for what the text box that is typed in
    /// needs, and tells the game of the on-screen keyboard.
    pub fn serve_typing(&mut self, view: &View) {
        let runtime = &self.client.runtime;
        let entry = runtime.gui().entry();
        let covers = self.typing.serve(entry, &view.window, view.display.scale());
        if let Some(covers) = covers {
            runtime.gui().screen_keyboard = covers.is_some();
            runtime.push_input(InputEvent::ScreenKeyboard(covers));
        }
    }

    /// Tells the game's scripts whether the core menu is open and whether the window
    /// fills the screen, where they were last told otherwise.
    pub fn tell_window(&mut self, menu_open: bool, fullscreen: bool) {
        let runtime = &self.client.runtime;
        if std::mem::replace(&mut self.menu_open, menu_open) != menu_open {
            runtime.push_input(InputEvent::Menu(menu_open));
        }
        if std::mem::replace(&mut self.fullscreen, fullscreen) != fullscreen {
            runtime.push_input(InputEvent::Fullscreen(fullscreen));
        }
        if menu_open {
            self.camera.release_all();
        }
    }

    /// Delivers the recorded input that is due. Returns the pictures to write of
    /// this frame and whether the recording ends the run.
    pub fn replay_due(&mut self, menu: &mut Option<Menu>, ui: &mut Ui) -> (Vec<String>, bool) {
        let mut shots = Vec::new();
        let mut close = false;
        let time = self.client.runtime.time() - self.shown_at;
        let due = self.replay.as_mut().map(|replay| replay.due(time));
        for action in due.unwrap_or_default() {
            match action {
                Action::Input(InputEvent::MouseMove { delta, .. }) => {
                    // A held pointer reports movement and stays where it is.
                    let at = self.mouse.at();
                    self.mouse.moved([at[0] + delta[0], at[1] + delta[1]]);
                    ui.pointer_moved_to_point(self.mouse.at());
                    let position = self.mouse.at();
                    self.hear(menu, InputEvent::MouseMove { position, delta });
                }
                Action::Input(event) => {
                    match event {
                        InputEvent::MouseButtonDown(Button::Left) => ui.pointer_button(true),
                        InputEvent::MouseButtonUp(Button::Left) => ui.pointer_button(false),
                        _ => {}
                    }
                    self.hear(menu, event);
                }
                Action::Text(text) => {
                    for letter in text.chars() {
                        self.hear(menu, InputEvent::Text(letter));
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
    /// A free pointer is the window system's, wearing our image. A held one, and one a
    /// script gave an image of the game's, is hidden and drawn in the picture instead. A
    /// held one is there so that it stays exactly still and moves with
    /// the camera's own frame; the real one is put back under it every frame, and what
    /// the mouse did in between still arrives as movement of the device.
    pub fn apply_pointer_mode(&mut self, view: &View, focused: bool) -> Option<Pointer> {
        // The core menu is pressed with a free pointer, whatever the game made of it.
        let free = self.menu_open;
        let runtime = &self.client.runtime;
        let behavior = if free {
            MouseBehavior::Default
        } else {
            runtime.mouse_behavior()
        };
        let shown = free || runtime.mouse_icon_enabled();
        let icon = if free {
            String::new()
        } else {
            WorldView::icon(&self.client)
        };
        let was_held_at = self.mouse.held_at();
        let held_at = self.mouse.follow(behavior, view.middle());
        let drawn = if free {
            None
        } else {
            self.world.pointer(&self.client, &self.mouse, view.display)
        };
        // With the display, as the pointers are made anew for another.
        let wanted = (behavior, shown && drawn.is_none(), icon, view.display);
        if wanted != self.pointer_mode {
            // A platform that cannot hold the pointer leaves it free.
            let _ = view.window.set_cursor_grab(match held_at {
                Some(_) => CursorGrabMode::Confined,
                None => CursorGrabMode::None,
            });
            // A window system may keep a held, hidden pointer somewhere of its own:
            // Windows keeps it at the middle of the window. Once it is let go it is put
            // back where it was held, before it is shown.
            if let (Some(at), None, true) = (was_held_at, held_at, focused) {
                view.put_pointer(at);
            }
            view.window
                .set_cursor_visible(wanted.1 && held_at.is_none());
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
            self.pointer_mode = wanted;
        }
        if let (Some(at), true) = (held_at, focused) {
            view.put_pointer(at);
        }
        drawn
    }

    /// Takes in what the window says, as input for the game, which counts in its own
    /// pixels.
    pub fn window_event(&mut self, event: &WindowEvent, menu: &mut Option<Menu>, display: Display) {
        match event {
            WindowEvent::Ime(event) => {
                if let Some(edit) = self.typing.heard(event) {
                    self.edit(menu, edit);
                }
            }
            WindowEvent::ModifiersChanged(now) => self.typing.modifiers(now.state()),
            WindowEvent::KeyboardInput { event, .. } if self.typing.takes_key(event) => {}
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    if let Some(control) = control_of(key) {
                        self.camera.hold(control, event.state.is_pressed());
                    }
                    if let Some(key) = input::key(key) {
                        self.hear(
                            menu,
                            if event.state.is_pressed() {
                                InputEvent::KeyDown(key)
                            } else {
                                InputEvent::KeyUp(key)
                            },
                        );
                    }
                }
                // What the key types, by the user's own layout.
                let typed = event
                    .text
                    .as_deref()
                    .filter(|_| event.state.is_pressed() && self.typing.types());
                for letter in typed.unwrap_or_default().chars() {
                    self.hear(menu, InputEvent::Text(letter));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                if *button == MouseButton::Right {
                    self.camera.hold(Control::Look, pressed);
                }
                if let Some(button) = input::button(*button) {
                    self.hear(
                        menu,
                        if pressed {
                            InputEvent::MouseButtonDown(button)
                        } else {
                            InputEvent::MouseButtonUp(button)
                        },
                    );
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // While the pointer is held it stays where it is held, and movement
                // comes from the device instead.
                if self.mouse.held_at().is_none() {
                    let position = display.to_game([position.x as f32, position.y as f32]);
                    let was = self.mouse.at();
                    let delta = [position[0] - was[0], position[1] - was[1]];
                    self.mouse.moved(position);
                    self.hear(menu, InputEvent::MouseMove { position, delta });
                }
            }
            WindowEvent::Touch(touch) => {
                self.hear(
                    menu,
                    InputEvent::Touch {
                        id: touch.id,
                        phase: input::phase(touch.phase),
                        position: display
                            .to_game([touch.location.x as f32, touch.location.y as f32]),
                    },
                );
            }
            WindowEvent::PinchGesture { delta, .. } => {
                self.hear(
                    menu,
                    InputEvent::Trackpad {
                        pan: [0.0; 2],
                        pinch: *delta as f32,
                    },
                );
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => *lines,
                    MouseScrollDelta::PixelDelta(pixels) => pixels.y as f32 / 120.0,
                };
                self.hear(menu, InputEvent::MouseWheel(notches));
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.camera.release_all();
                }
                self.hear(
                    menu,
                    if *focused {
                        InputEvent::FocusGained
                    } else {
                        InputEvent::FocusLost
                    },
                );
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
