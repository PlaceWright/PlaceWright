//! The core menu and the page's fullscreen, as the client is told of them.
//!
//! The page draws the menu (`page/menu.js`) and says here when it opens and closes; what
//! the game hears of it is the native player's. While it is open nothing the player does
//! reaches the game but what lets go.

use placewright_client::Client;
use placewright_gui::bar::TAKEN_BY_MENU;
use placewright_login::LoginStore;
use placewright_pack::{GameOptions, Index};
use placewright_roles::{EnterAs, LoginAsk};
use placewright_script::{InputEvent, Runtime};
use wasm_bindgen::prelude::*;

use crate::coordinator::FetchCoordinator;
use crate::{login, BrowserClient};

/// What stands for a developer's choices where a pack holds no game, as in development:
/// the page does not fill the screen by itself.
pub(crate) const NO_GAME: GameOptions = GameOptions {
    hide_core_menu: false,
    fullscreen: false,
    landscape: true,
    chat: true,
    player_list: true,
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
            runtime.take_of_bar(TAKEN_BY_MENU);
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

    /// Whether the player logged in on a login screen, and so may log off.
    pub fn has_logoff(&self) -> bool {
        self.login.is_some()
    }

    /// The name the player is shown by, once it is known.
    pub fn player_name(&self) -> Option<String> {
        self.client.as_ref().and_then(Client::player_name)
    }

    /// Logs the player off: the login is forgotten, and its session ended. The promise is
    /// kept once the coordinator has answered, whatever it said. The page leaves the game
    /// and loads again.
    pub fn log_off(&mut self) -> js_sys::Promise {
        self.leave();
        let login = self.login.take();
        wasm_bindgen_futures::future_to_promise(async move {
            if let Some((mut store, mut link)) = login {
                let entry = store.load();
                store.forget();
                if let Some(EnterAs::Session(token)) = entry {
                    let _ = login::ask(&mut link, LoginAsk::SignOff(token)).await;
                }
            }
            Ok(JsValue::UNDEFINED)
        })
    }

    /// Whether there is an account of the player to delete: one who joined a game has one,
    /// a guest too.
    pub fn has_account(&self) -> bool {
        self.account.is_some()
    }

    /// Whether the player is a guest, whom this page alone can prove.
    pub fn is_guest(&self) -> bool {
        let link = self.account.as_ref().map(|(_, link)| link);
        link.is_some_and(FetchCoordinator::is_guest)
    }

    /// The page of the game's server where a player who logs in deletes their account.
    pub fn account_page(&self) -> String {
        let link = self.account.as_ref().map(|(_, link)| link);
        link.map_or_else(String::new, |link| {
            format!("{}/delete-account", link.address())
        })
    }

    /// Deletes the guest's account. The promise is kept once it is deleted, and refused with
    /// words for the player.
    pub fn delete_guest(&self) -> js_sys::Promise {
        let account = self.account.as_ref().filter(|(_, link)| link.is_guest());
        let account = account.map(|(game, link)| (*game, link.another()));
        wasm_bindgen_futures::future_to_promise(async move {
            let (game, mut link) = account.ok_or("There is no guest to delete.")?;
            let ask = LoginAsk::Delete(game, EnterAs::Guest);
            match login::ask(&mut link, ask).await {
                Ok(_) => Ok(JsValue::UNDEFINED),
                Err(why) => Err(JsValue::from_str(&why)),
            }
        })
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

    /// Whether the player has subscriptions in the game, or may have.
    pub fn offers_subscriptions(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(Client::offers_subscriptions)
    }

    /// The player asked which those are.
    pub fn show_subscriptions(&mut self) {
        if let Some(client) = &mut self.client {
            client.show_subscriptions();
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
        if let Some(renderer) = &mut self.renderer {
            self.world
                .choose_quality(&mut self.quality, renderer, quality);
        } else {
            // The next renderer is told as it comes.
            self.quality.choose(quality);
            self.world.set_detail(&self.quality.detail());
        }
        self.window.quality = quality.number();
        if let Some(runtime) = self.runtime() {
            runtime.set_quality(quality.number());
        }
        self.quality()
    }

    /// The number of the `ScreenOrientation` item the screen is to be held in while the
    /// page fills it.
    pub fn orientation(&self) -> u32 {
        const SENSOR: u32 = 4;
        let asked = self.runtime().map_or(SENSOR, Runtime::screen_orientation);
        self.window.options.orientation(asked)
    }

    /// The page fills the screen from now on, or no longer does.
    pub fn fullscreen(&mut self, is: bool) {
        if std::mem::replace(&mut self.window.fullscreen, is) != is {
            self.push(InputEvent::Fullscreen(is));
        }
    }
}
