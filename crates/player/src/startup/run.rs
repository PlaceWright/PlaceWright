//! A run from its options to its end: the roles are wired, and the window plays the
//! game through them.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use placewright_http::GamePublicKey;
use placewright_pack::GameOptions;
use placewright_render::{Automatic, Present, Quality};
use winit::event_loop::{ControlFlow, EventLoop};

use super::files;
use super::options::Options;
use crate::dev::timings::Timings;
use crate::machine::gamepads::Gamepads;
use crate::machine::graphics;
use crate::screens::menu::Menu;
use crate::session::roles::{self, Roles, ServerSetup, Target};
use crate::session::{pack, saves};
use crate::window::app::{App, Coming, Phase, Setup};

/// Why a run failed: words for the player, and whether the window has shown them.
pub struct Failure {
    pub words: String,
    pub shown: bool,
    /// Whether the game was played and closed all the same: it is for whoever checks the
    /// run, and no trouble of the player's.
    pub played: bool,
}

impl From<String> for Failure {
    fn from(words: String) -> Failure {
        Failure {
            words,
            shown: false,
            played: false,
        }
    }
}

impl From<&str> for Failure {
    fn from(words: &str) -> Failure {
        Failure::from(words.to_owned())
    }
}

pub fn run(options: &Options) -> Result<(), Failure> {
    let timings = Timings::new(options.timings);
    // The graphics device is made while the rest starts and the window opens.
    // A window no one sees does not wait for the display.
    let present = if options.hidden {
        Present::Unsynced
    } else {
        Present::Synced
    };
    let graphics = graphics::Coming::start(options.gpu, present, options.device_timings)?;
    // Read every file before anything runs, so a bad path fails cleanly.
    let sources = files::scripts(&options.scripts)?;
    // A game with no place file and no coordinator to join is the one in this
    // program's pack; one joining may still find its client pack there.
    let program = std::env::current_exe()
        .map_err(|error| format!("cannot find this program's own file: {error}"))?;
    // A client made for a hosted game joins the coordinator its join file names.
    let from_file;
    let options = match (&options.place, &options.join) {
        (None, None) => match pack::join_file(&program)? {
            Some((coordinator, key)) => {
                from_file = Options {
                    join: Some(coordinator),
                    game_key: Some(key),
                    ..options.clone()
                };
                &from_file
            }
            None => options,
        },
        _ => options,
    };
    let found = match &options.place {
        Some(_) => options.pack.clone().map(pack::Found::Given),
        None => pack::find(options.pack.as_deref(), &program),
    };
    if options.place.is_none() && options.join.is_none() && found.is_none() {
        return Err(pack::missing(&program).into());
    }
    // A game's pack gives the build it says and compares, so that a copy of another
    // build of the same game is refused.
    // Its name and where it keeps saves are read here too, at startup only.
    let index = match &found {
        Some(found) => {
            let index = pack::index_of(found)?;
            timings.mark("read the pack's index");
            placewright_roles::build::set_game(&index.build)?;
            Some(index)
        }
        None => None,
    };
    let saves = index.as_ref().and_then(|index| index.saves.as_ref());
    // How the window is, as the packaged game's developer chose. A place file played in
    // development opens in a window, as does a game that takes in friends, whose code its
    // title shows, and one told its size.
    let game_options = match &options.place {
        Some(_) => GameOptions {
            fullscreen: false,
            ..GameOptions::default()
        },
        None => index.as_ref().map_or(
            GameOptions {
                fullscreen: false,
                ..GameOptions::default()
            },
            |index| index.options,
        ),
    };
    let fullscreen = options
        .fullscreen
        .unwrap_or(game_options.fullscreen && !options.host && options.size.is_none());
    let mut clips = files::animations(&options.animations)?;
    if let Some(place) = &options.place {
        clips.extend(files::own_default_animations(place)?);
    }

    let replay = files::replay(options)?;
    let server_scripts = files::scripts(&options.server_scripts)?;

    // The roles are wired here and nowhere else. The game starts the same way in
    // every wiring: log in, ask the coordinator to join, connect to the server.
    let server_failed = Arc::new(AtomicBool::new(false));
    // A packaged game played here starts in its pack's start place, which its server
    // reads as it starts, and keeps its saves where its pack says, else under its
    // own name: the one its pack gives, else the executable's.
    let game_name = match &options.place {
        Some(_) => None,
        None => index
            .as_ref()
            .and_then(|index| index.game.clone())
            .or_else(|| found.as_ref().map(pack::Found::game_name)),
    };
    let mut title = game_name
        .clone()
        .unwrap_or_else(|| "PlaceWright".to_owned());
    let mut hosting = None;
    let roles = match &options.join {
        None => {
            let (place, save) = match (&options.place, &found) {
                (Some(place), _) => (
                    roles::PlaceFrom::File(place.clone()),
                    placewright_store::place_save_folder(place),
                ),
                (None, Some(found)) => {
                    let name = game_name.clone().unwrap_or_default();
                    (
                        roles::PlaceFrom::Pack {
                            name: name.clone(),
                            found: found.clone(),
                        },
                        pack::save_folder(saves, &name, &program),
                    )
                }
                (None, None) => return Err(pack::missing(&program).into()),
            };
            let save = match &options.save {
                Some(folder) => PathBuf::from(folder),
                None => save?,
            };
            let setup = ServerSetup {
                // A place file is played by itself, whatever pack gives its content.
                places: roles::Places::of(index.as_ref().filter(|_| options.place.is_none())),
                place,
                scripts: server_scripts,
                outside: options.outside.clone(),
                failed: Arc::clone(&server_failed),
            };
            if options.host {
                let ip = options
                    .host_address
                    .or_else(roles::local_network_address)
                    .ok_or(
                        "this machine is on no local network, so friends cannot reach it: \
                         connect it to one, or give `--host-address`",
                    )?;
                let (roles, host) = Roles::hosting(setup, &save, ip)?;
                // The one line on standard output about it, and the title, show the
                // code friends join with.
                println!("join code {}", host.code);
                eprintln!(
                    "placewright-player: friends on this network join with the code {}",
                    host.code
                );
                title = format!("{title} - friends join with {}", host.code);
                hosting = Some(host);
                roles
            } else {
                Roles::single_player(setup, &save)?
            }
        }
        Some(coordinator) => {
            // The guest's key is kept in the save folder.
            let save = match (&options.save, &game_name) {
                (Some(folder), _) => PathBuf::from(folder),
                (None, Some(name)) => pack::save_folder(saves, name, &program)?,
                (None, None) => saves::joined_folder(coordinator)?,
            };
            let code = (!coordinator.contains("://") && options.game_key.is_none())
                .then(|| placewright_http::JoinCode::parse(coordinator))
                .transpose()?;
            match code {
                Some(code) => Roles::joining_code(&code, &save)?,
                None => {
                    let key = options
                        .game_key
                        .as_deref()
                        .map(GamePublicKey::from_argument)
                        .transpose()?;
                    Roles::joining(coordinator, key, &save)?
                }
            }
        }
    };
    // The game's content that every join needs, the default clips before any script
    // asks for one, and the window's icon are read on a thread of their own while the
    // window opens: given no pack, the engine's own is made, which takes a while.
    // Images come while the loading screen is shown.
    let content = {
        let found = found.clone();
        // A place played with no pack takes what is in it and beside it.
        let place = match (&options.place, &found) {
            (Some(place), None) => Some(std::path::PathBuf::from(place)),
            _ => None,
        };
        std::thread::Builder::new()
            .name("content".to_owned())
            .spawn(move || pack::Content::read(found.as_ref(), place.as_deref()))
            .map_err(|error| format!("cannot start reading the game's files: {error}"))?
    };

    timings.mark("started the game's roles");
    let event_loop = EventLoop::new().map_err(|error| format!("cannot start: {error}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        setup: Setup {
            target: match &options.place {
                Some(_) => Target::default(),
                None => Target::of(index.as_ref()),
            },
            name: game_name.unwrap_or_else(|| "PlaceWright".to_owned()),
            title,
            found,
            clips,
            sources,
            fly: options.fly,
            hidden: options.hidden,
            fullscreen,
            unpaced: options.unpaced,
            size: options.size,
            scale: options.scale,
            replay,
            screenshot: options.screenshot.clone(),
            loading_screenshot: options.loading_screenshot.clone(),
        },
        coordinator: roles.coordinator,
        connector: roles.connector,
        failed: Rc::new(Cell::new(false)),
        view: None,
        phase: Phase::Opening,
        menu: (!game_options.hide_core_menu).then(Menu::default),
        menu_drawn: None,
        content: Coming::Thread(Some(content)),
        gamepads: if options.hidden {
            None
        } else {
            Gamepads::open()
        },
        locale: options.locale.clone(),
        opened: Instant::now(),
        client_started: Instant::now(),
        focused: false,
        frames_left: options.frames,
        failure: None,
        left: Ok(()),
        timings,
        detail: match options.quality {
            Quality::Fixed(level) => level.detail(),
            Quality::Automatic => Automatic::new().level().detail(),
        },
        automatic: (options.quality == Quality::Automatic).then(Automatic::new),
        last_shown: None,
        graphics,
        opening: None,
        visible: false,
    };
    let ran = event_loop
        .run_app(&mut app)
        .map_err(|error| format!("the window failed: {error}"));
    app.timings.tell_summary();
    // Closing the window closes the client's connection, and the run waits until the
    // coordinator is done with the seat.
    if let Phase::Playing(game)
    | Phase::Failed {
        game: Some(game), ..
    } = std::mem::replace(&mut app.phase, Phase::Opening)
    {
        app.leave(*game);
    }
    // Then the friends' game stops, and each friend still in it is told why.
    drop(hosting);
    ran?;
    match app.failure {
        Some((words, shown)) => Err(Failure {
            words,
            shown,
            played: false,
        }),
        None => match app.left {
            Err(error) => Err(error.into()),
            Ok(()) if app.failed.get() || server_failed.load(Ordering::Relaxed) => Err(Failure {
                played: true,
                ..Failure::from("a script raised an error, or the game server failed")
            }),
            Ok(()) => Ok(()),
        },
    }
}
