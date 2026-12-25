//! The page's keyboard, mouse and focus as the engine's input, and what the page reads
//! back to hold or free the pointer.
//!
//! The page listens for its DOM events and hands each to a method here; keys and
//! buttons go through the same tables as the native window's
//! ([`Key::from_code`], [`MouseButton::from_index`]). Positions are the canvas's
//! pixels, as its size is: the page multiplies by the device pixel ratio.
//!
//! As in the native player, a pointer that scripts ask to hold (`MouseBehavior`
//! other than `Default`) is reported where it is held, and the mouse's movement as
//! the delta. The page asks for pointer lock while it is held; if the browser does
//! not grant it, the pointer still moves, and its movement is reported all the same.

use placewright_script::{InputEvent, Key, MouseBehavior, MouseButton};
use wasm_bindgen::prelude::*;

use crate::{page_display, BrowserClient};

/// What a page scrolls for one notch of the wheel, by its `deltaMode`: pixels, lines
/// or pages.
const PIXELS_PER_NOTCH: f64 = 100.0;
const LINES_PER_NOTCH: f64 = 3.0;

impl BrowserClient {
    pub(crate) fn push(&mut self, event: InputEvent) {
        if self.window.menu_open && event.is_play() {
            return;
        }
        if let Some(client) = &mut self.client {
            client.runtime.push_input(event);
        }
    }

    /// Holds or frees the pointer as scripts last asked, after a frame. The core menu is
    /// pressed with a free pointer, whatever the game made of it.
    pub(crate) fn hold_pointer(&mut self) {
        let Some(client) = &self.client else { return };
        let size = page_display().to_game(self.size.map(|side| side as f32));
        let middle = size.map(|side| side / 2.0);
        let behavior = if self.window.menu_open {
            MouseBehavior::Default
        } else {
            client.runtime.mouse_behavior()
        };
        self.mouse.follow(behavior, middle);
    }
}

#[wasm_bindgen]
impl BrowserClient {
    /// A key went down or came up: `code` is the event's `KeyboardEvent.code`.
    /// Returns whether the engine has the key, so the page keeps it from the browser.
    /// A key going down is when the browser lets the page's audio start. One held down
    /// goes down again and again, which typing alone heeds. Once the player has left, the
    /// keys are the browser's again.
    pub fn key(&mut self, code: &str, down: bool) -> bool {
        if self.client.is_none() {
            return false;
        }
        if down {
            self.audio.unlock();
        }
        let Some(key) = Key::from_code(code) else {
            return false;
        };
        self.push(if down {
            InputEvent::KeyDown(key)
        } else {
            InputEvent::KeyUp(key)
        });
        true
    }

    /// A key that went down typed `text`, by the user's own layout: `KeyboardEvent.key`,
    /// where it is a character. The page says it after [`key`](Self::key).
    pub fn text(&mut self, text: &str) {
        for letter in text.chars() {
            self.push(InputEvent::Text(letter));
        }
    }

    /// A mouse button went down or came up: `index` is the event's `MouseEvent.button`.
    /// A button going down is when the browser lets the page's audio start.
    pub fn button(&mut self, index: i16, down: bool) {
        if down {
            self.audio.unlock();
        }
        if let Some(button) = MouseButton::from_index(index) {
            self.push(if down {
                InputEvent::MouseButtonDown(button)
            } else {
                InputEvent::MouseButtonUp(button)
            });
        }
    }

    /// The mouse moved: `x` and `y` are where the pointer is on the canvas, and `dx`
    /// and `dy` the event's movement, both in the canvas's pixels. `locked` says the
    /// page has pointer lock, when only the movement means anything.
    pub fn pointer_moved(&mut self, x: f32, y: f32, dx: f32, dy: f32, locked: bool) {
        let delta = match (locked, self.pointer_seen) {
            (true, _) => [dx, dy],
            (false, Some(seen)) => [x - seen[0], y - seen[1]],
            (false, None) => [0.0, 0.0],
        };
        // Under pointer lock the position stands still, so it is seen afresh after.
        self.pointer_seen = (!locked).then_some([x, y]);
        let display = page_display();
        let (delta, [x, y]) = (display.to_game(delta), display.to_game([x, y]));
        self.mouse.moved([x, y]);
        let position = self.mouse.at();
        self.push(InputEvent::MouseMove { position, delta });
    }

    /// The wheel turned: the event's `deltaY` and `deltaMode`. A page's `deltaY` is
    /// positive towards the user; the engine's notches are positive away.
    pub fn wheel(&mut self, delta_y: f64, mode: u32) {
        let notches = match mode {
            0 => delta_y / PIXELS_PER_NOTCH,
            1 => delta_y / LINES_PER_NOTCH,
            _ => delta_y,
        };
        if notches != 0.0 {
            self.push(InputEvent::MouseWheel(-notches as f32));
        }
    }

    /// The page gained or lost the keyboard. Losing it releases every key and button
    /// held.
    pub fn focus(&mut self, gained: bool) {
        if !gained {
            self.pointer_seen = None;
        }
        self.push(if gained {
            InputEvent::FocusGained
        } else {
            InputEvent::FocusLost
        });
    }

    /// Whether scripts ask for the pointer to be held, so the page asks for pointer
    /// lock.
    pub fn pointer_held(&self) -> bool {
        self.mouse.held_at().is_some()
    }

    /// Whether the page shows the pointer: scripts have not hidden it, it is not held,
    /// and it is not in the picture.
    pub fn pointer_shown(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|client| client.runtime.mouse_icon_enabled())
            && self.mouse.held_at().is_none()
            && !self.pointer_drawn
    }

    /// The name of the pointer the page's own is to wear, which
    /// [`pointer_image`](Self::pointer_image) draws.
    pub fn pointer_name(&self) -> Option<String> {
        Some(self.world.worn(self.client.as_ref()?).to_owned())
    }

    /// The image of the pointer the page's own is to wear: its width and its height, the
    /// pixel that is its point, and then its pixels, four numbers to each. It is as many
    /// of the canvas's pixels large as the one drawn in the picture while it is held.
    pub fn pointer_image(&self) -> Option<Vec<u32>> {
        let worn = self.world.worn(self.client.as_ref()?);
        let ours = placewright_scene::cursors::all(page_display().scale());
        let (_, image, hot) = ours.into_iter().find(|(name, ..)| *name == worn)?;
        let shape = [image.width(), image.height(), hot[0], hot[1]];
        let pixels = image.rgba().iter().map(|byte| u32::from(*byte));
        Some(shape.into_iter().chain(pixels).collect())
    }
}
