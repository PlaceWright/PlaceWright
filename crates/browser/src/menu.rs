//! The core menu and the page's fullscreen, as the client is told of them.
//!
//! The page draws the menu (`page/menu.js`) and says here when it opens and closes; what
//! the game hears of it is the native player's. While it is open nothing the player does
//! reaches the game but what lets go.

use placewright_client::Client;
use placewright_pack::{GameOptions, Index};
use placewright_script::{InputEvent, Runtime};
use wasm_bindgen::prelude::*;

use crate::BrowserClient;

/// What stands for a developer's choices where a pack holds no game, as in development:
/// the page does not fill the screen by itself.
pub(crate) const NO_GAME: GameOptions = GameOptions {
    hide_core_menu: false,
    fullscreen: false,
    chat: true,
    player_list: true,
};

/// How much of the top bar the menu's button takes, from the left, in the game's pixels:
/// it is 44 wide and 12 from the corner, as the page's style has it, with 8 after it.
const TAKEN_OF_BAR: f32 = 64.0;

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
    /// The level of graphics quality the player fixed, if one is.
    quality: Option<u8>,
}

impl PageWindow {
    pub(crate) fn new(options: GameOptions, joining: bool) -> PageWindow {
        PageWindow {
            options,
            joining,
            menu_open: false,
            fullscreen: false,
            quality: None,
        }
    }

    fn has_menu(&self) -> bool {
        self.joining && !self.options.hide_core_menu
    }

    /// Tells a new client, the first or that of a server a player is teleported to, how
    /// the page is and what the game has, before any script of the game's runs.
    pub(crate) fn tell(&self, client: &mut Client) {
        client.set_options(&self.options);
        let runtime = &client.runtime;
        // The page hears of copying, cutting and pasting by itself: see `typing`.
        runtime.gui().clipboard = None;
        if self.has_menu() {
            runtime.take_of_bar(TAKEN_OF_BAR);
        }
        if self.fullscreen {
            runtime.push_input(InputEvent::Fullscreen(true));
        }
        runtime.set_quality(self.quality);
    }
}

impl BrowserClient {
    fn runtime(&self) -> Option<&Runtime> {
        self.client.as_ref().map(|client| &client.runtime)
    }
}

#[wasm_bindgen]
impl BrowserClient {
    /// Whether the page is to have the core menu: a game was joined, whose developer has
    /// not hidden it.
    pub fn has_menu(&self) -> bool {
        self.window.has_menu()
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

    /// Whether the game's scripts let the button in the top bar show.
    pub fn has_menu_button(&self) -> bool {
        self.runtime().is_none_or(Runtime::has_top_bar)
    }

    /// Whether the player may reset the character now.
    pub fn can_reset(&self) -> bool {
        self.runtime().is_some_and(Runtime::can_reset)
    }

    /// The player asked to reset the character.
    pub fn reset_character(&self) {
        if let Some(runtime) = self.runtime() {
            runtime.reset_character();
        }
    }

    /// Whether the player may choose how it looks.
    pub fn offers_look(&self) -> bool {
        self.client.as_ref().is_some_and(Client::offers_look)
    }

    /// The player asked to choose how it looks.
    pub fn choose_look(&mut self) {
        if let Some(client) = &mut self.client {
            client.choose_look();
        }
    }

    /// The level of graphics quality the player chose, 1 to 10, or 0 where it is picked by
    /// how long frames take.
    pub fn quality(&self) -> u8 {
        self.quality.chosen().number().unwrap_or(0)
    }

    /// The player steps the graphics quality one up or down. Gives what it is then.
    pub fn step_quality(&mut self, up: bool) -> u8 {
        let quality = self.quality.chosen().beside(up);
        self.world
            .choose_quality(&mut self.quality, &mut self.renderer, quality);
        self.window.quality = quality.number();
        if let Some(runtime) = self.runtime() {
            runtime.set_quality(quality.number());
        }
        self.quality()
    }

    /// The number of the `ScreenOrientation` item the game wants the screen held in.
    pub fn orientation(&self) -> u32 {
        const SENSOR: u32 = 4;
        self.runtime().map_or(SENSOR, Runtime::screen_orientation)
    }

    /// The page fills the screen from now on, or no longer does.
    pub fn fullscreen(&mut self, is: bool) {
        if std::mem::replace(&mut self.window.fullscreen, is) != is {
            self.push(InputEvent::Fullscreen(is));
        }
    }
}
