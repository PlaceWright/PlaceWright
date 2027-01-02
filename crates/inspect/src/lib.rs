//! The inspector of a game that `placewright-cli dev` plays: the tree of the server and of
//! each client, an instance's properties on both sides, the remotes that pass, and the game
//! stopped and moved on a step at a time.
//!
//! A game that is built has none of this. It is played by `placewright-player` and
//! `placewright-server`, neither of which has this crate in it; `placewright-dev-player`, the
//! program here, is the player's library with the [tools](placewright_player::tool) made here,
//! and the library drops those for a game that does not come from its source.
//!
//! A [`Hub`] in the process with the servers passes on what is asked. Each server answers on
//! its own thread between two turns, and each window on its own, so nobody else ever holds a
//! tree. Answers are words, never instances, and nothing that is read is written. The scripts
//! of a game have no name for any of it.
//!
//! The design is in `.claude/docs/design/dev-runner.md`, under "The inspector".

pub mod debug;
mod editor;
mod hub;
mod look;
mod panel;
mod remotes;
mod say;
mod server;
mod style;
#[cfg(test)]
mod tests;
pub mod wire;

pub use editor::with_editor;
pub use hub::{Hub, Link};
pub use panel::{Inspector, Options};
