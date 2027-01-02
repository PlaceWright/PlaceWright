//! `placewright-player <place>`: open a place in a window.
//! `placewright-player --join <coordinator>`: join a game served elsewhere.
//! `placewright-player`: play the game whose pack is attached to it or beside it, or,
//! with a join file beside it, join the hosted game it names.
//! `--host`: take in friends on the local network too.
//!
//! Wires the roles, joins the place through them and connects a client to the game
//! server the coordinator answers with: one the launcher started on a thread of its
//! own, or, joining, one a coordinator elsewhere started. Then each frame takes what
//! the server sent, runs the client's simulation steps that are due, reads the parts
//! out of the client's tree and draws them. When the window closes, the client's
//! connection closes, and the run waits for the coordinator to hear that it left.
//!
//! A computer starts it at [`main`], through the program in `main.rs`. Android loads this
//! library into the app and starts it at `android_main`, in `startup/android.rs`.

mod dev;
mod machine;
mod screens;
mod session;
mod startup;
#[cfg(test)]
mod tests;
pub mod tool;
mod window;

// The game server and what both sides share, from the crate the server executable
// is built from, under the names the rest of the player uses.
use placewright_server::{erasing, face, hearing, host, renewing, server, teleports};
// The client, which the browser client runs too.
use placewright_client as client;

use std::panic::AssertUnwindSafe;
use std::process::ExitCode;

use machine::log;
use machine::program::Program;
use screens::notice;
use startup::options::Options;
#[cfg(not(target_os = "android"))]
use startup::options::{parse, USAGE};
use startup::run::{run, Failure};

/// Scripts take and give back memory with every call, and Luau's own comes from here too.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The program on a computer: reads the command line and plays the game it asks for.
#[cfg(not(target_os = "android"))]
pub fn main() -> ExitCode {
    main_with(std::env::args().skip(1).collect(), tool::Tools::default())
}

/// The same for a program of these arguments that has `tools` beside a game it plays from its
/// source.
#[cfg(not(target_os = "android"))]
pub fn main_with(args: Vec<String>, tools: tool::Tools) -> ExitCode {
    notice::attach_console();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let options = match parse(&args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("placewright-player: {error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if options.until_input_ends {
        if let Err(error) = machine::life::end_with_input() {
            eprintln!("placewright-player: {error}");
            return ExitCode::FAILURE;
        }
    }
    log::start();
    // A game started with no arguments was opened by a player, who may see no console:
    // words the window could not show are shown in a box.
    play(&options, &Program, tools, args.is_empty())
}

/// The servers of the game that these arguments name, with no window, until this program's
/// input ends: `tool` has a look at each, a message takes `lag` longer to a player and back,
/// and `clock` is what they run by. `ready` is given
/// the code that a player on this computer joins with.
#[cfg(not(target_os = "android"))]
pub fn serve_with(
    args: &[String],
    tool: tool::ServerTool,
    lag: std::time::Duration,
    clock: &placewright_native::clock::GameClock,
    ready: impl FnOnce(String) -> Result<(), String>,
) -> ExitCode {
    notice::attach_console();
    let served = parse(args).and_then(|options| {
        machine::life::end_with_input()?;
        startup::serve::serve(&options, Some(tool), lag, clock, ready)
    });
    match served {
        Ok(()) => ExitCode::SUCCESS,
        // Whoever reads what the scripts say has been told.
        Err(_) if machine::life::said() == machine::life::Said::Over => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("placewright-player: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Plays the game to its end, and says how it ended: in a box too, if `shows` is set and
/// the window could not.
fn play(options: &Options, program: &Program, tools: tool::Tools, shows: bool) -> ExitCode {
    let show = |words: &str| {
        if shows {
            let (caption, text) = log::told(words);
            notice::show(&caption, &text);
        }
    };
    // What a panic said is in the log by now, and printed.
    let Ok(ran) = std::panic::catch_unwind(AssertUnwindSafe(|| run(options, program, tools)))
    else {
        let said = log::panicked().unwrap_or_default();
        show(&format!("Something in the game went wrong: {said}"));
        return ExitCode::from(101);
    };
    match ran {
        Ok(()) => {
            log::note("closed");
            ExitCode::SUCCESS
        }
        Err(Failure {
            words,
            shown,
            played,
        }) => {
            // Whoever started it has read what the scripts said, and asks only whether the
            // player closed the game.
            if played && options.until_input_ends {
                log::note("closed");
                return ExitCode::SUCCESS;
            }
            // The window has said it, and the log has it, where it was shown.
            if shown {
                log::note("closed at a fault");
            } else {
                log::say(&words);
            }
            // A game that was played says nothing as it closes, whatever its scripts did.
            if !shown && !played {
                show(&words);
            }
            ExitCode::FAILURE
        }
    }
}
