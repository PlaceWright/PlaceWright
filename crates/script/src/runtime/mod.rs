//! The runtime a host drives: one Luau state over one `DataModel`.

pub(crate) mod actors;
pub(crate) mod call;
pub(crate) mod clock;
pub(crate) mod closing;
pub(crate) mod collecting;
pub mod debugged;
pub(crate) mod given;
mod hosting;
pub(crate) mod log;
mod native;
mod output;
pub(crate) mod parallel;
mod players;
mod presenting;
pub(crate) mod require;
pub(crate) mod running;
pub(crate) mod sandbox;
pub(crate) mod services;
pub(crate) mod settings;
mod setup;
mod shared;
pub(crate) mod signal;
pub(crate) mod simulating;
pub(crate) mod starting;
mod stepping;
pub(crate) mod task;
mod threads;
mod turns;
pub(crate) mod unicode;
mod watchdog;

use std::fmt;
use std::rc::Rc;

use mlua::Lua;

pub use native::Job;
pub use output::{terminal_output, OutputLevel, OutputSink};
pub use setup::Error;
pub(crate) use shared::Shared;
pub use stepping::OpenStep;
pub use threads::Outcome;
pub use watchdog::{Pulse, DEFAULT_SCRIPT_TIMEOUT};

/// What a script runs: source text, or Luau bytecode made by [`compile`].
#[derive(Clone, Debug)]
pub(crate) enum Code {
    Text(String),
    Bytecode(Rc<[u8]>),
}

/// The globals whose fields are read each time they are named, as they may change. Those
/// of any other are read once.
const MUTABLE_GLOBALS: [&str; 8] = [
    "Game",
    "Workspace",
    "_G",
    "game",
    "plugin",
    "script",
    "shared",
    "workspace",
];

/// How far Luau goes to make a script fast.
#[derive(Clone, Copy)]
enum Optimised {
    /// As in Studio: every call has its line in a traceback.
    ToDebug,
    /// As a published game: a small function may be put where it is called, and then has
    /// no line of its own.
    ToPlay,
}

/// `named` keeps the names of locals, and each local, for who reads them.
fn compiler(optimised: Optimised, named: bool) -> mlua::chunk::Compiler {
    mlua::chunk::Compiler::new()
        .set_debug_level(if named { 2 } else { 1 })
        .set_optimization_level(match optimised {
            Optimised::ToDebug => 1,
            Optimised::ToPlay => 2,
        })
        .set_vector_ctor("Vector3.new")
        .set_mutable_globals(MUTABLE_GLOBALS)
        // Ours know the types of the host, which Luau's own do not.
        .set_disabled_builtins(["typeof", "getmetatable"])
}

/// Compiles Luau source to the bytecode this build's Luau runs, as the packager does
/// for every script it bakes. Bytecode is read only by a Luau whose bytecode
/// versions include the one it was written in, and Luau does not check bytecode for
/// safety, so it is only ever loaded from a pack of the same build. A syntax error
/// is returned in Luau's words.
pub fn compile(source: &str) -> Result<Vec<u8>, String> {
    compiler(Optimised::ToPlay, false)
        .compile(source)
        .map_err(|error| error.to_string())
}

/// The name the glue chunk has in tracebacks. Its lines are left out of reports.
pub(crate) const GLUE_NAME: &str = "[placewright]";

/// One Luau state bound to one `DataModel`, with its task scheduler.
///
/// The host must hold no borrow of the `DataModel` while it calls a method here.
pub struct Runtime {
    pub(crate) lua: Lua,
    pub(crate) shared: Rc<Shared>,
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runtime")
            .field("time", &self.time())
            .finish_non_exhaustive()
    }
}
