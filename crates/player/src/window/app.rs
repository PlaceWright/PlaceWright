//! The window's state: which phase it is in, and how it goes from one to the next.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use placewright_pack::GameOptions;
use placewright_render::{Automatic, Detail};
use placewright_rig::Clip;
use placewright_roles::CoordinatorLink;
use placewright_transport::Connector;
use placewright_view::empty_frame;
use placewright_view::join::Step;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Fullscreen, Window};

use super::view::View;
use crate::client::Departure;
use crate::dev::replay::Replay;
use crate::dev::timings::{self, Timings};
use crate::machine::gamepads::Gamepads;
use crate::machine::graphics;
use crate::screens::menu::{self, Menu};
use crate::screens::screen::Choice;
use crate::session::game::Game;
use crate::session::join::{Fault, Join, Joined};
use crate::session::leave::leave;
use crate::session::pack;
use crate::session::roles::Target;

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
    /// The window's size in pixels, if not the usual one.
    pub size: Option<(u32, u32)>,
    /// The display's scale, if not what the system says.
    pub scale: Option<f64>,
    /// Recorded input to deliver to the first game, if a file of it was given.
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
    /// Set when a script of the client writes an error.
    pub failed: Rc<Cell<bool>>,
    pub view: Option<View>,
    pub phase: Phase,
    /// The core menu, unless the game hides it, and what it was last drawn as: the
    /// picture's size, and whether it was open.
    pub menu: Option<Menu>,
    pub menu_drawn: Option<([u32; 2], bool, menu::Allowed)>,
    /// The time the core menu was last drawn at, in seconds: see [`crate::dev::replay::FrameClock::over`].
    pub menu_time: f64,
    /// The game's client content, made on a thread of its own as the window opens.
    pub content: Coming,
    /// The gamepads, but in a hidden run, which takes only recorded input.
    pub gamepads: Option<Gamepads>,
    /// The language and country the player has.
    pub locale: String,
    /// The window's own clock, for what moves on the loading screen.
    pub opened: Instant,
    /// When the client being joined started its clock.
    pub client_started: Instant,
    /// Whether the window has the keyboard, so the pointer is the game's to hold.
    pub focused: bool,
    pub frames_left: Option<u64>,
    /// Why the run failed, if it did, and whether the player was shown it in the
    /// window.
    pub failure: Option<(String, bool)>,
    /// Whether the seat of a game given up after a lost connection was not freed.
    pub left: Result<(), String>,
    /// The load's timeline, told with `--timings`.
    pub timings: Timings,
    /// How much detail is drawn, and what picks it, unless the player fixed it.
    pub detail: Detail,
    pub automatic: Automatic,
    /// When the last frame of play was shown.
    pub last_shown: Option<Instant>,
    /// The graphics device, made on a thread of its own from the start of the run.
    pub graphics: graphics::Coming,
    /// The window, open but not yet shown, while the device is readied to draw to
    /// it.
    pub opening: Option<Arc<Window>>,
    /// Whether the window has been shown, which it is once its first frame is drawn.
    pub visible: bool,
}

/// The game's client content: coming from the thread that makes it, or come.
pub enum Coming {
    Thread(Option<std::thread::JoinHandle<Result<pack::Content, String>>>),
    Come(pack::Content),
}

impl App {
    pub fn frame(&mut self, event_loop: &ActiveEventLoop) {
        // A run that is ending draws no more.
        if self.view.is_none() || self.failure.is_some() || event_loop.exiting() {
            return;
        }
        let started = Instant::now();
        let phase = std::mem::replace(&mut self.phase, Phase::Opening);
        let during = match &phase {
            Phase::Opening => "opening",
            Phase::Joining(_) => "joining",
            Phase::Entering(_) => "entering",
            Phase::Playing(game) if game.shown => timings::PLAYING,
            Phase::Playing(_) => "loading",
            Phase::Failed { .. } => "fault",
        };
        // Before there is a game the renderer readies nothing but takes in the
        // pipelines its threads have made, and draws only what is ready: the
        // loading screen at once. A pipeline that cannot be made is a fault.
        let mut fault = None;
        if matches!(
            phase,
            Phase::Opening | Phase::Joining(_) | Phase::Entering(_)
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
                let now = self.opened.elapsed().as_secs_f64();
                let Target { game, place } = self.setup.target;
                let join = Join::start(&mut *self.coordinator, game, place, now);
                Phase::Joining(Box::new(join))
            }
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
        self.timings.frame(started.elapsed(), during);
    }

    /// The fault screen, after the loading screen's picture is taken if one was
    /// asked for.
    pub fn failed(&mut self, words: String, game: Option<Box<Game>>) -> Phase {
        // Standard error has the words of every fault the window shows; a run with
        // no window on the screen has them once, as it ends.
        if !self.setup.hidden {
            eprintln!("placewright-player: {words}");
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
        self.timings.mark("left for another place");
        self.close_menu();
        let user = game.user;
        drop(game);
        self.draw_loading(Step::Connecting, None, &empty_frame());
        Phase::Joining(Box::new(Join::follow(departure, user)))
    }

    fn close_menu(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.close();
        }
    }

    /// Fills the screen the window is on, or goes back to the window it was. A window
    /// kept off the screen stays as it is.
    pub fn toggle_fullscreen(&self) {
        let Some(view) = self.view.as_ref().filter(|_| !self.setup.hidden) else {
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
