//! What a program needs that stops scripts at a line and reads what they hold, as the one
//! that `placewright-cli dev` plays a game with does. This crate has none of it itself: it
//! says which scripts there are, compiles them with the names of their locals, and lets a
//! thread be stopped as at the end of a [turn](super::turns). No host of a built game asks
//! for any of that.

use std::rc::Rc;

use mlua::{AnyUserData, Function, Lua};
use placewright_core::InstanceId;

use crate::direct::{self, pace};
use crate::runtime::Runtime;

/// Is told of a runtime's scripts.
pub trait Debugs {
    /// A chunk was loaded, and nothing of it has run. `name` is its script's full name, or
    /// what a traceback calls it.
    fn loaded(&self, lua: &Lua, name: &str, source: &str, function: &Function);

    /// Functions loaded before have been given the processor's own code, in which Luau
    /// stops nowhere.
    fn made(&self, lua: &Lua);
}

impl Runtime {
    /// Has what is loaded from now on told of, and threads able to be [stopped](stops). The
    /// host calls it once it has given a clock and before any script starts. `make` is given
    /// the Luau state.
    ///
    /// A thread that was stopped goes on with [`begin_turn`](Self::begin_turn), and until
    /// then the runtime [is behind](Self::is_behind).
    pub fn debug_with(&self, make: impl FnOnce(&Lua) -> Rc<dyn Debugs>) {
        let debugs = make(&self.lua);
        // A turn with no end: what may be stopped at one may be stopped.
        self.shared.turns.never_ends();
        let _ = self.shared.debugs.set(debugs);
    }
}

/// Whether the thread at this address, which runs and could yield where it is, may be stopped
/// there with all that wait for it. If so, it is to yield with nothing at once, and is seen
/// as stopped then.
pub fn stops(thread: usize) -> bool {
    pace::stops(thread)
}

/// The addresses of the threads that wait for the one that was last stopped: each resumed the
/// one before it, and goes on in the same way.
pub fn waiters() -> Vec<usize> {
    pace::waiters()
}

/// The instance that a script's value is, if it is one.
pub fn instance_of(data: &AnyUserData) -> Option<InstanceId> {
    direct::instance_of(data)
}
