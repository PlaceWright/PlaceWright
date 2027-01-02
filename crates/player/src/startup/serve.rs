//! The servers of a game played from its source, with no window and no player of its own:
//! for a game that several windows play on one computer.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use placewright_native::clock::GameClock;

use super::files;
use super::options::Options;
use crate::machine::life::{self, Said};
use crate::session::roles::{Hosting, PlaceFrom, Places, ServerSetup};
use crate::session::source::Source;
use crate::tool::ServerTool;

/// How often it is looked at whether whoever started this has gone.
const TURN: Duration = Duration::from_millis(20);

/// Runs them until this program's input ends. Only this computer can join them. `ready` is
/// given the code to join with.
pub fn serve(
    options: &Options,
    tool: Option<ServerTool>,
    lag: Duration,
    clock: &GameClock,
    ready: impl FnOnce(String) -> Result<(), String>,
) -> Result<(), String> {
    let place = options.place.as_ref().ok_or("there is no place to serve")?;
    let source = Source::read(place.as_ref(), options.place_id, options.copy())?;
    let save = match &options.save {
        Some(folder) => PathBuf::from(folder),
        None => placewright_store::place_save_folder(&source.first().alone.name)?,
    };
    let failed = Arc::new(AtomicBool::new(false));
    let setup = ServerSetup {
        places: Places::of_source(&source),
        place: PlaceFrom::Source(source, tool),
        scripts: files::scripts(&options.server_scripts)?,
        sells: Default::default(),
        outside: options.outside.clone(),
        failed: Arc::clone(&failed),
        lag,
    };
    let hosting = Hosting::start(setup, &save, IpAddr::V4(Ipv4Addr::LOCALHOST), clock)?;
    ready(hosting.code.to_string())?;
    while life::said() != Said::Over {
        std::thread::sleep(TURN);
    }
    // What its scripts do as it ends takes time, which a clock that stands does not give.
    clock.go();
    drop(hosting);
    match failed.load(Ordering::Relaxed) {
        true => Err("a script raised an error, or the game server failed".to_owned()),
        false => Ok(()),
    }
}
