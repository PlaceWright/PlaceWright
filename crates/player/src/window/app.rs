//! The window's state: which phase it is in, and how it goes from one to the next.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use placewright_gui::Clipboard;
use placewright_native::clock::GameClock;
use placewright_pack::GameOptions;
use placewright_render::{Automatic, Detail};
use placewright_rig::Clip;
use placewright_roles::CoordinatorLink;
use placewright_transport::Connector;
use placewright_view::empty_frame;
use placewright_view::join::{AnswerWait, Step};
use placewright_view::Restoring;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Fullscreen, Window};

use super::away::Away;
use super::events::Pace;
use super::playing::{LOADING_WORK, PLAYING_WORK};
use super::view::View;
use crate::client::Departure;
use crate::dev::replay::Replay;
use crate::dev::timings::{self, Timings};
use crate::machine::edit_menu::EditMenu;
use crate::machine::gamepads::Gamepads;
use crate::machine::pages::SystemPages;
use crate::machine::program::IN_HAND;
use crate::machine::typing::TextEntry;
use crate::machine::{graphics, log, memory};
use crate::screens::menu::{self, Menu};
use crate::screens::screen::Choice;
use crate::session::game::Game;
use crate::session::join::{Fault, Join, Joined};
use crate::session::leave::leave;
use crate::session::login::{LogIn, Ways};
use crate::session::pack;
use crate::session::roles::Target;
use crate::tool::{Shared, Tile};

/// What the layer over the game was drawn as: the picture's size, the core menu's state if
/// there is one, and whether a tool was open.
pub type MenuDrawn = ([u32; 2], Option<(bool, menu::Allowed)>, bool);

/// How long a run with no window on the screen waits between two frames of its
/// loading screen; how long a join may take is `placewright_client::limits`.
const JOIN_TURN: std::time::Duration = std::time::Duration::from_millis(5);

/// What every join of the game starts from, set at startup.
pub struct Setup {
    /// The game, and the place a player who joins it starts in.
    pub target: Target,
    /// The game's name, which the loading screen shows.
    pub name: String,
    /// The window's title.
    pub title: String,
    /// The file the window's place on the screen is kept in, for the next run.
    pub keep_window: Option<PathBuf>,
    /// Where the window opens among others, where nothing is kept of it.
    pub tile: Option<Tile>,
    /// The pack the game's images come from, if not the engine's own.
    pub found: Option<pack::Found>,
    /// The folder the player's saves are in here.
    pub save: PathBuf,
    /// The animations the client plays, each with the id it answers to, given on
    /// the command line or beside the place: they take the place of the pack's.
    pub clips: Vec<(String, Clip)>,
    /// The player's own scripts: each file's name and its source.
    pub sources: Vec<(String, String)>,
    /// Whether the picture comes from the free camera: only with `--fly`.
    pub fly: bool,
    /// Whether the window is kept off the screen.
    pub hidden: bool,
    /// Whether a hidden window's frames are drawn without keeping a display's pace.
    pub unpaced: bool,
    /// Whether the window opens filling the screen.
    pub fullscreen: bool,
    /// What the game's developer chose.
    pub options: GameOptions,
    /// Where the game's privacy policy is, for its menu.
    pub privacy_policy: Option<String>,
    /// Whether the game may sell by the store of the device. What a game played elsewhere sells
    /// by is its server's to say.
    pub sells_in_store: bool,
    /// The window's size in pixels, if not the usual one.
    pub size: Option<(u32, u32)>,
    /// Which graphics device draws, and how it shows its pictures.
    pub device: graphics::Asked,
    /// The display's scale, if not what the system says.
    pub scale: Option<f64>,
    /// Recorded input to deliver to the next game shown, if a file of it was given.
    pub replay: Option<Replay>,
    pub screenshot: Option<String>,
    /// Where the loading screen is written as it last looked, once it goes.
    pub loading_screenshot: Option<String>,
}

/// What the window shows.
pub enum Phase {
    /// The window has just opened: the join is asked once the loading screen has
    /// been drawn, so the window is never late.
    Opening,
    /// The coordinator is asked how its players log in.
    Asking(AnswerWait),
    /// The player has no login: the game's files are awaited before the login screen.
    Readying,
    /// The login screen.
    LogIn(Box<LogIn>),
    /// A join is going on.
    Joining(Box<Join>),
    /// The player is let in, and the game's files are awaited before the game starts.
    Entering(Box<Joined>),
    /// In the game; the loading screen covers it until [`Game::shown`].
    Playing(Box<Game>),
    /// A fault, in words, shown with **Retry** and **Close**, over the game if there
    /// was one.
    Failed {
        words: String,
        fault: Fault,
        game: Option<Box<Game>>,
    },
}

/// The player's window: the game in it, and the join that leads there.
pub struct App {
    pub setup: Setup,
    pub coordinator: Box<dyn CoordinatorLink>,
    pub connector: Box<dyn Connector>,
    /// The ways to log in, once the coordinator has said them, and the player's login.
    pub login: Ways,
    /// Whether the end of a session was asked for and not yet answered.
    pub signing_off: bool,
    /// The clipboard, for the system's menu and the login screen, and that screen's on-screen
    /// keyboard.
    pub clipboard: Option<Box<dyn Clipboard>>,
    pub keyboard: TextEntry,
    /// The system's menu for the box that is typed in.
    pub edit_menu: EditMenu,
    /// Recorded input to deliver to the login screen, and the time it has got to.
    pub login_replay: Option<Replay>,
    pub login_time: f64,
    /// Set when a script of the client writes an error.
    pub failed: Rc<Cell<bool>>,
    pub view: Option<View>,
    pub phase: Phase,
    /// The core menu, unless the game hides it, and what it was last drawn as: the
    /// picture's size, whether it was open, and whether a tool was.
    pub menu: Option<Menu>,
    pub menu_drawn: Option<MenuDrawn>,
    /// What is beside the game in the window, if anything.
    pub tool: Option<Shared>,
    /// The time a screen or the core menu was last drawn over the picture at, in seconds,
    /// which never goes back: see [`crate::dev::replay::FrameClock::over`].
    pub over_time: f64,
    /// The game's client content, made on a thread of its own as the window opens.
    pub content: Coming,
    /// What the page a player pays on sends them back to, once there was one.
    pub shop_pages: Option<SystemPages>,
    /// The gamepads, but in a hidden run, which takes only recorded input.
    pub gamepads: Option<Gamepads>,
    /// The language and country the player has.
    pub locale: String,
    /// The window's own clock, for what moves on the loading screen.
    pub opened: Instant,
    /// The clock the game runs by. It can be made to stand still where all of the game stands
    /// alone in this process, and nobody else plays on.
    pub clock: GameClock,
    pub stands_alone: bool,
    /// Whether the player is away from the app.
    pub away: Away,
    /// What the clock read when the client being joined was made.
    pub client_started: f64,
    /// Whether the window has the keyboard, so the pointer is the game's to hold.
    pub focused: bool,
    pub frames_left: Option<u64>,
    /// Why the run failed, if it did, and whether the player was shown it in the
    /// window.
    pub failure: Option<(String, bool)>,
    /// What a frame panicked with, if one did.
    pub panicked: Option<Box<dyn std::any::Any + Send>>,
    /// Whether the seat of a game given up after a lost connection was not freed.
    pub left: Result<(), String>,
    /// The load's timeline, told with `--timings`.
    pub timings: Timings,
    /// How much detail is drawn, and what picks it, unless the player fixed it.
    pub detail: Detail,
    pub automatic: Automatic,
    /// When its frames are due, where they wait for no display.
    pub pace: Pace,
    /// When the last frame of play was shown.
    pub last_shown: Option<Instant>,
    /// How the frames of play go, for the log.
    pub going: Going,
    /// The graphics device while it comes: made on a thread of its own from the start of the
    /// run, and again where it was lost.
    pub graphics: Option<graphics::Coming>,
    /// How far the drawing is on its way back from a device that was lost.
    pub restoring: Restoring,
    /// Whether recorded input has each device lost as soon as it is there.
    pub loses_again: bool,
    /// The window, open but not yet shown, while the device is readied to draw to
    /// it.
    pub opening: Option<Arc<Window>>,
    /// Whether the window has been shown, which it is once its first frame is drawn.
    pub visible: bool,
}

/// How the frames of play go since the log was last told.
pub struct Going {
    pub since: Instant,
    pub frames: u32,
    /// The longest between two frames, in seconds.
    pub longest: f64,
}

impl Going {
    pub fn from_now() -> Going {
        Going {
            since: Instant::now(),
            frames: 0,
            longest: 0.0,
        }
    }

    /// Takes a frame `after` so many seconds, and tells the log how it goes when it is due.
    pub fn on(&mut self, after: f64, level: u32) {
        self.frames += 1;
        self.longest = self.longest.max(after);
        if !log::due() {
            return;
        }
        let rate = f64::from(self.frames) / self.since.elapsed().as_secs_f64().max(0.001);
        let used = memory::used().map_or("?".to_owned(), |used| (used >> 20).to_string());
        log::note(&format!(
            "playing: {rate:.0} frames a second, the longest {:.0} ms, detail {level}, \
             {used} MB of memory",
            self.longest * 1000.0
        ));
        *self = Going::from_now();
    }
}

/// The game's client content: coming from the thread that makes it, or come.
pub enum Coming {
    Thread(Option<std::thread::JoinHandle<Result<pack::Content, String>>>),
    Come(pack::Content),
}

impl App {
    /// Runs a [frame](Self::frame). One that panics ends the run, which then panics with
    /// the same: the window system's loop keeps a panic until the window's next message,
    /// and a hidden window may never get one.
    pub fn run_frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.panicked.is_some() {
            return;
        }
        let frame = std::panic::AssertUnwindSafe(|| self.frame(event_loop));
        if let Err(panic) = std::panic::catch_unwind(frame) {
            self.panicked = Some(panic);
            event_loop.exit();
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        // A run that is ending draws no more.
        let still = self.away.is() && self.clock.stands();
        if self.view.is_none() || still || self.failure.is_some() || event_loop.exiting() {
            return;
        }
        if !self.restore(event_loop) {
            return;
        }
        let started = Instant::now();
        let phase = std::mem::replace(&mut self.phase, Phase::Opening);
        let during = match &phase {
            Phase::Opening => "opening",
            Phase::Asking(_) => "joining",
            Phase::Readying => "loading",
            Phase::LogIn(_) => "logging in",
            Phase::Joining(_) => "joining",
            Phase::Entering(_) => "entering",
            Phase::Playing(game) if game.shown => timings::PLAYING,
            Phase::Playing(_) => "loading",
            Phase::Failed { .. } => "fault",
        };
        // What comes in play is readied beside the game; until then each frame waits to be
        // told whether all is ready.
        if let Some(view) = self.view.as_mut() {
            let playing = during == timings::PLAYING;
            let work = match self.restoring.is_going_on() {
                true => LOADING_WORK,
                false => PLAYING_WORK,
            };
            view.renderer.ready_beside(playing.then_some(work));
        }
        // Before there is a game the renderer readies nothing but takes in the
        // pipelines its threads have made, and draws only what is ready: the
        // loading screen at once. A pipeline that cannot be made is a fault.
        let mut fault = None;
        if matches!(
            phase,
            Phase::Opening
                | Phase::Asking(_)
                | Phase::Readying
                | Phase::LogIn(_)
                | Phase::Joining(_)
                | Phase::Entering(_)
        ) {
            if let Some(view) = self.view.as_mut() {
                fault = view.renderer.prepare(&empty_frame(), &mut || false).err();
            }
        }
        self.phase = match phase {
            _ if fault.is_some() => {
                let words = fault.map(|fault| fault.to_string()).unwrap_or_default();
                self.failed(words, None)
            }
            Phase::Opening => {
                self.draw_loading(Step::Joining, None, &empty_frame());
                self.timings.mark("drew the first frame");
                self.begin()
            }
            Phase::Asking(wait) => self.asking(wait),
            Phase::Readying => self.readying(),
            Phase::LogIn(log_in) => self.logging_in(log_in, event_loop),
            Phase::Joining(join) => self.joining(join),
            Phase::Entering(joined) => self.entering(joined),
            Phase::Playing(game) => self.playing(game, event_loop),
            Phase::Failed {
                words,
                fault,
                mut game,
            } => {
                let choice = self.draw_failure(&fault, game.as_deref_mut());
                self.chosen(choice, words, fault, game, event_loop)
            }
        };
        // A run with no one to see the window ends at a fault, with its picture
        // taken if one was asked for.
        if self.setup.hidden && matches!(self.phase, Phase::Failed { .. }) {
            if let Phase::Failed {
                words,
                fault,
                mut game,
            } = std::mem::replace(&mut self.phase, Phase::Opening)
            {
                self.draw_failure(&fault, game.as_deref_mut());
                self.end_failed(words.clone(), false, event_loop);
                self.phase = Phase::Failed { words, fault, game };
            }
        }
        self.restored();
        // One in which the player left the game drew the loading screen.
        let left = during == timings::PLAYING && !matches!(self.phase, Phase::Playing(_));
        let during = if left { "leaving" } else { during };
        self.timings.frame(started, Instant::now(), during);
    }

    /// The fault screen, after the loading screen's picture is taken if one was
    /// asked for.
    pub fn failed(&mut self, words: String, game: Option<Box<Game>>) -> Phase {
        // Standard error has the words of every fault the window shows; a run with
        // no window on the screen has them once, as it ends.
        if !self.setup.hidden {
            log::say(&words);
        }
        self.close_menu();
        self.take_loading_screenshot(&empty_frame());
        Phase::Failed {
            fault: Fault::from_words(&words),
            words,
            game,
        }
    }

    /// Acts on the player's choice on the fault screen.
    pub fn chosen(
        &mut self,
        choice: Option<Choice>,
        words: String,
        fault: Fault,
        game: Option<Box<Game>>,
        event_loop: &ActiveEventLoop,
    ) -> Phase {
        match choice {
            None => Phase::Failed { words, fault, game },
            Some(Choice::Retry) => {
                if let Some(game) = game {
                    self.leave(*game);
                }
                Phase::Opening
            }
            Some(Choice::Close) => {
                self.end_failed(words.clone(), true, event_loop);
                Phase::Failed { words, fault, game }
            }
        }
    }

    /// Ends the run at a fault, which the player was shown or not.
    pub fn end_failed(&mut self, words: String, shown: bool, event_loop: &ActiveEventLoop) {
        self.failure = Some((words, shown));
        event_loop.exit();
    }

    /// Closes a game's connection and waits until its seat is given up.
    pub fn leave(&mut self, game: Game) {
        let Game {
            client,
            server,
            user,
            ..
        } = game;
        drop(client);
        let game = self.setup.target.game;
        self.left = self
            .left
            .clone()
            .and(leave(&mut *self.coordinator, game, server, user));
    }

    /// Goes with a teleported player to the server its own names: the game is closed,
    /// whose server hears the player leave, and the next one joined.
    pub fn depart(&mut self, game: Game, departure: Departure) -> Phase {
        self.shop_pages = None;
        self.timings.mark("left for another place");
        self.close_menu();
        let user = game.user;
        drop(game);
        self.draw_loading(Step::Connecting, None, &empty_frame());
        Phase::Joining(Box::new(Join::follow(departure, user)))
    }

    pub fn close_menu(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.close();
        }
    }

    /// Fills the screen the window is on, or goes back to the window it was. A window
    /// kept off the screen stays as it is.
    pub fn toggle_fullscreen(&self) {
        let Some(view) = self
            .view
            .as_ref()
            .filter(|_| !self.setup.hidden && !IN_HAND)
        else {
            return;
        };
        let to = match view.window.fullscreen() {
            Some(_) => None,
            None => Some(Fullscreen::Borderless(None)),
        };
        view.window.set_fullscreen(to);
    }

    /// The game being played or shown behind a fault, if there is one.
    pub fn game_mut(&mut self) -> Option<&mut Game> {
        match &mut self.phase {
            Phase::Playing(game) => Some(game.as_mut()),
            Phase::Failed {
                game: Some(game), ..
            } => Some(game.as_mut()),
            _ => None,
        }
    }

    /// The game being played, once the world is shown: the one input goes to.
    pub fn shown_game(&mut self) -> Option<&mut Game> {
        match &mut self.phase {
            Phase::Playing(game) if game.shown => Some(game.as_mut()),
            _ => None,
        }
    }

    /// Waits a turn, in a run with no window on the screen.
    pub fn hidden_turn(&self) {
        if self.setup.hidden {
            std::thread::sleep(JOIN_TURN);
        }
    }
}
