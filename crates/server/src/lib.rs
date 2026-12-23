//! The game server: one place in its own runtime, the clients connected to it, and
//! the loop that gives it turns. It links no renderer and no window, so it runs on a
//! machine with neither.
//!
//! The windowed player runs a [`GameServer`](server::GameServer) on a thread of its
//! own; the `placewright-server` executable runs one in its main thread. Both hand it
//! a tree, a [`Listener`](placewright_transport::Listener) and a
//! [`Door`](server::Door), and from then on it calls only interfaces.
//!
//! [`face`] is the coordinator's API on the network, which the server executable's
//! `run` and `coordinator` commands serve, and the player too when it takes in
//! friends. [`agents`] is the coordinator's side of the agents that host its game
//! servers on other machines.

mod coordinator;
mod game;

pub use coordinator::{agents, face, hearing};
pub use game::{content, host, server};

// What a game server and a client both step, from the crate they share, under the
// names the server's own modules use.
pub use placewright_simulation as simulation;
pub use placewright_simulation::pace;

/// Locks a mutex, ignoring poisoning: what a thread that panicked held is still used
/// by the others.
pub fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
