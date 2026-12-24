//! The core menu and the page's fullscreen, as the client is told of them.
//!
//! The page draws the menu (`page/menu.js`) and says here when it opens and closes; what
//! the game hears of it is the native player's. While it is open nothing the player does
//! reaches the game but what lets go.

use placewright_pack::{GameOptions, Index};
use placewright_script::{InputEvent, Runtime};
use wasm_bindgen::prelude::*;

use crate::BrowserClient;

/// What stands for a developer's choices where a pack holds no game, as in development:
/// the page does not fill the screen by itself.
pub(crate) const NO_GAME: GameOptions = GameOptions {
    hide_core_menu: false,
    fullscreen: false,
};

/// What the developer of a pack's game chose of its window.
pub(crate) fn options_of(index: &Index) -> GameOptions {
    match index.start_place() {
        Some(_) => index.options,
        None => NO_GAME,
    }
}

/// What the page has told of its window.
pub(crate) struct PageWindow {
    options: GameOptions,
    /// Whether there is a game to have a menu over: one that was joined.
    joining: bool,
    pub(crate) menu_open: bool,
    fullscreen: bool,
    /// How much of the top bar the menu's button takes, in the canvas's pixels.
    taken_of_bar: f32,
}

impl PageWindow {
    pub(crate) fn new(options: GameOptions, joining: bool) -> PageWindow {
        PageWindow {
            options,
            joining,
            menu_open: false,
            fullscreen: false,
            taken_of_bar: 0.0,
        }
    }

    /// Tells the runtime of the server a player is teleported to how the page is. The
    /// menu closes on the way.
    pub(crate) fn tell_new(&mut self, runtime: &Runtime) {
        self.menu_open = false;
        runtime.take_of_bar(self.taken_of_bar);
        if self.fullscreen {
            runtime.push_input(InputEvent::Fullscreen(true));
        }
    }
}

#[wasm_bindgen]
impl BrowserClient {
    /// Whether the page is to have the core menu: a game was joined, whose developer has
    /// not hidden it.
    pub fn has_menu(&self) -> bool {
        self.window.joining && !self.window.options.hide_core_menu
    }

    /// Whether the developer has the game fill the screen, which a page may do only once
    /// the player presses something.
    pub fn starts_fullscreen(&self) -> bool {
        self.window.joining && self.window.options.fullscreen
    }

    /// The core menu opened or closed.
    pub fn menu(&mut self, open: bool) {
        if std::mem::replace(&mut self.window.menu_open, open) != open {
            self.push(InputEvent::Menu(open));
        }
    }

    /// The page fills the screen from now on, or no longer does.
    pub fn fullscreen(&mut self, is: bool) {
        if std::mem::replace(&mut self.window.fullscreen, is) != is {
            self.push(InputEvent::Fullscreen(is));
        }
    }

    /// How much of the top bar the menu's button takes, from the left, in the canvas's
    /// pixels.
    pub fn take_of_bar(&mut self, pixels: f32) {
        self.window.taken_of_bar = pixels;
        if let Some(client) = &self.client {
            client.runtime.take_of_bar(pixels);
        }
    }
}
