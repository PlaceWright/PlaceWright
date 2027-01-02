//! A run from its options to its end: the roles are wired, and the window plays the
//! game through them.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use placewright_http::GamePublicKey;
use placewright_pack::GameOptions;
use placewright_render::{Automatic, Present};
use winit::event_loop::ControlFlow;

use super::files;
use super::options::Options;
use crate::dev::replay::Replay;
use crate::dev::timings::Timings;
use crate::machine::gamepads::Gamepads;
use crate::machine::google;
use crate::machine::pages::{NoPages, Pages, SystemPages};
use crate::machine::program::{self, Program, IN_HAND};
use crate::machine::typing::TextEntry;
use crate::machine::{graphics, haste, log};
use crate::screens::menu::Menu;
use crate::session::login::Ways;
use crate::session::roles::{self, JoinWays, Roles, ServerSetup, Target};
use crate::session::source::Source;
use crate::session::{pack, saves};
use crate::tool::Tools;
use crate::window::app::{App, Coming, Going, Phase, Setup};
use crate::window::away::Away;
use crate::window::events::Pace;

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

/// Plays the game `options` ask for. `tools` are for one played from its source alone.
pub fn run(options: &Options, program: &Program, tools: Tools) -> Result<(), Failure> {
    let timings = Timings::new(options.timings);
    haste::ask();
    // The graphics device is made while the rest starts and the window opens.
    // A window no one sees does not wait for the display.
    let present = if options.hidden {
        Present::Unsynced
    } else {
        Present::Synced
    };
    let device = graphics::Asked {
        gpu: options.gpu,
        present,
        timed: options.device_timings,
    };
    let graphics = graphics::Coming::start(device)?;
    let source = (options.place.as_ref())
        .map(|place| Source::read(place.as_ref(), options.place_id, options.copy()))
        .transpose()?;
    let tools = tools.for_source(source.is_some());
    let one_more;
    let options = match tools.join {
        Some(code) => {
            one_more = Options {
                join: Some(code),
                ..options.clone()
            };
            &one_more
        }
        None => options,
    };
    // Read every file before anything runs, so a bad path fails cleanly.
    let sources = files::scripts(&options.scripts)?;
    // A game with no place file and no coordinator to join is the one in this
    // program's pack; one joining may still find its client pack there.
    let file = program.file()?;
    // A client made for a hosted game joins the coordinator its join file names.
    let from_file;
    let options = match (&options.place, &options.join) {
        (None, None) => match program.join_file()? {
            Some(file) => {
                from_file = Options {
                    join: Some(file.coordinator),
                    game_key: Some(file.game_key),
                    locked_down: file.locked_down,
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
        None => match &options.pack {
            Some(given) => Some(pack::Found::Given(given.clone())),
            None => program.pack()?,
        },
    };
    if options.place.is_none() && options.join.is_none() && found.is_none() {
        return Err(program.without_pack().into());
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
    if let Some(source) = &source {
        clips.extend(files::own_default_animations(&source.first().alone.folder)?);
    }

    let mut replay = files::replay(options)?;
    let login_replay = replay.as_mut().and_then(Replay::take_login);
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
    let of_game = index.as_ref().filter(|_| options.place.is_none());
    let privacy_policy = of_game.and_then(|index| index.privacy_policy.clone());
    let has_store = index
        .as_ref()
        .is_some_and(|index| !index.stores.is_empty() && options.place.is_none() && !options.host);
    let mut title = (tools.title)
        .or_else(|| game_name.clone())
        .unwrap_or_else(|| "PlaceWright".to_owned());
    let mut hosting = None;
    let (roles, save) = match &options.join {
        None => {
            let (place, save) = match (&source, &found) {
                (Some(source), _) => (
                    roles::PlaceFrom::Source(source.clone(), tools.servers),
                    placewright_store::place_save_folder(&source.first().alone.name),
                ),
                (None, Some(found)) => {
                    let name = game_name.clone().unwrap_or_default();
                    (
                        roles::PlaceFrom::Pack {
                            name: name.clone(),
                            found: found.clone(),
                        },
                        pack::save_folder(saves, &name, &file),
                    )
                }
                (None, None) => return Err(program.without_pack().into()),
            };
            let save = match &options.save {
                Some(folder) => PathBuf::from(folder),
                None => save?,
            };
            let setup = ServerSetup {
                // One played from its source has its own places, whatever pack gives its content.
                places: source.as_ref().map_or_else(
                    || roles::Places::of(index.as_ref()),
                    roles::Places::of_source,
                ),
                place,
                scripts: server_scripts,
                // A game that takes in friends has them pay nobody: its servers are this
                // player's own, whose word on what another bought is not to be had.
                sells: index
                    .as_ref()
                    .filter(|_| options.place.is_none() && !options.host)
                    .map(|index| roles::sells_of(index, placewright_payments::providers()))
                    .unwrap_or_default(),
                outside: options.outside.clone(),
                failed: Arc::clone(&server_failed),
                lag: tools.lag,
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
                // The code lets in whoever has it, and a log may be passed on.
                log::hide(&host.code.to_string());
                eprintln!(
                    "placewright-player: friends on this network join with the code {}",
                    host.code
                );
                title = format!("{title} - friends join with {}", host.code);
                hosting = Some(host);
                (roles, save)
            } else {
                (Roles::single_player(setup, &save)?, save)
            }
        }
        Some(coordinator) => {
            // The guest's key is kept in the save folder.
            let save = match (&options.save, &game_name) {
                (folder, _) if tools.player.is_some() => {
                    let game = match (folder, &source) {
                        (Some(folder), _) => PathBuf::from(folder),
                        (None, source) => placewright_store::place_save_folder(
                            source.as_ref().map_or("", |it| &it.first().alone.name),
                        )?,
                    };
                    let player = tools.player.unwrap_or(1).to_string();
                    game.join("players").join(player)
                }
                (Some(folder), _) => PathBuf::from(folder),
                (None, Some(name)) => pack::save_folder(saves, name, &file)?,
                (None, None) => saves::joined_folder(coordinator)?,
            };
            let code = (!coordinator.contains("://") && options.game_key.is_none())
                .then(|| placewright_http::JoinCode::parse(coordinator))
                .transpose()?;
            let ways = JoinWays {
                locked_down: options.locked_down,
                route: options.route,
                remembered: Some(saves::route_file(&save, coordinator)),
            };
            let roles = match code {
                Some(code) => Roles::joining_code(&code, &save, ways)?,
                None => {
                    let key = options
                        .game_key
                        .as_deref()
                        .map(GamePublicKey::from_argument)
                        .transpose()?;
                    Roles::joining(coordinator, key, &save, ways)?
                }
            };
            (roles, save)
        }
    };
    log::open(&save);
    let build = index.as_ref().map_or("none", |index| index.build.as_str());
    let name = game_name.as_deref().unwrap_or("a place file");
    log::note(&format!("the game: {name}, build {build}"));
    // The player's login, for a game whose coordinator says it has a screen for one.
    let login = {
        let file = saves::login_file(&save, options.join.as_deref());
        let pages: Box<dyn Pages> = match options.hidden {
            true => Box::new(NoPages),
            false => Box::new(SystemPages::default()),
        };
        let store = Box::new(placewright_store::LoginFile::new(file));
        Ways::new(store, pages, google::picker())
    };
    // The game's content that every join needs, the default clips before any script
    // asks for one, and the window's icon are read on a thread of their own while the
    // window opens: given no pack, the engine's own is made, which takes a while.
    // Images come while the loading screen is shown.
    let content = {
        let found = found.clone();
        // A game played with no pack takes what is in its places and beside them.
        let source = source.clone().filter(|_| found.is_none());
        std::thread::Builder::new()
            .name("content".to_owned())
            .spawn(move || pack::Content::read(found.as_ref(), source.as_ref()))
            .map_err(|error| format!("cannot start reading the game's files: {error}"))?
    };

    timings.mark("started the game's roles");
    let event_loop = program
        .event_loop()
        .map_err(|error| format!("cannot start: {error}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut automatic = match program::IN_HAND {
        true => Automatic::in_hand(),
        false => Automatic::new(),
    };
    automatic.choose(options.quality);
    automatic.fix_resolution(options.resolution);
    let mut app = App {
        setup: Setup {
            target: source
                .as_ref()
                .map_or_else(|| Target::of(index.as_ref()), Source::target),
            name: game_name.unwrap_or_else(|| "PlaceWright".to_owned()),
            title,
            keep_window: options.keep_window.as_ref().map(PathBuf::from),
            tile: tools.tile,
            found,
            save,
            clips,
            sources,
            fly: options.fly,
            hidden: options.hidden,
            fullscreen,
            options: game_options,
            privacy_policy,
            sells_in_store: options.join.is_some() || has_store,
            unpaced: options.unpaced,
            size: options.size,
            device,
            scale: options.scale,
            replay,
            screenshot: options.screenshot.clone(),
            loading_screenshot: options.loading_screenshot.clone(),
        },
        coordinator: roles.coordinator,
        connector: roles.connector,
        tool: (tools.window).map(|tool| Rc::new(RefCell::new(tool))),
        login,
        signing_off: false,
        clipboard: TextEntry::new(options.hidden).clipboard(),
        edit_menu: Default::default(),
        keyboard: TextEntry::new(options.hidden),
        login_replay,
        login_time: 0.0,
        failed: Rc::new(Cell::new(false)),
        view: None,
        phase: Phase::Opening,
        menu: (!game_options.hide_core_menu).then(|| Menu::new(IN_HAND)),
        menu_drawn: None,
        over_time: 0.0,
        content: Coming::Thread(Some(content)),
        shop_pages: None,
        gamepads: if options.hidden {
            None
        } else {
            Gamepads::open()
        },
        locale: options.locale.clone(),
        opened: Instant::now(),
        stands_alone: roles.clock.is_some(),
        clock: roles.clock.unwrap_or_default(),
        away: Away::default(),
        client_started: 0.0,
        focused: false,
        frames_left: options.frames,
        failure: None,
        panicked: None,
        left: Ok(()),
        timings,
        detail: automatic.detail(),
        automatic,
        pace: Pace::default(),
        last_shown: None,
        going: Going::from_now(),
        graphics: Some(graphics),
        restoring: Default::default(),
        loses_again: false,
        opening: None,
        visible: false,
    };
    let ran = event_loop
        .run_app(&mut app)
        .map_err(|error| format!("the window failed: {error}"));
    if let Some(panic) = app.panicked.take() {
        std::panic::resume_unwind(panic);
    }
    app.timings.tell_summary();
    // What the servers' scripts do as they end takes time, which a clock that stands does not
    // give.
    app.clock.go();
    // Closing the window closes the client's connection, and the run waits until the
    // coordinator is done with the seat.
    if let Phase::Playing(game)
    | Phase::Failed {
        game: Some(game), ..
    } = std::mem::replace(&mut app.phase, Phase::Opening)
    {
        app.leave(*game);
    }
    app.finish_sign_off();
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
