//! A game that the editor plays, as the editor sees it and changes it.
//!
//! The game runs in a program of its own. Its server has a [`Telling`] beside it, which tells
//! the editor of the whole tree and then of every change, a few times a second, by the same
//! messages a client is told of its game with. The editor has a [`Watching`], which makes a
//! tree of its own from that. What a person changes in that tree is sent the other way and
//! done in the running game: never in the place the game was started from.
//!
//! The editor listens on this computer alone, and says where and with which secret in a file
//! that only its user may read. No built game has any of this: see
//! `crates/dev/tests/inspector_guard.rs`.

mod game;
mod line;
mod mirror;
mod say;
#[cfg(test)]
mod tests;

pub use game::Telling;
pub use line::{Line, Listens};
pub use mirror::{Turned, Watching};
pub use say::Origin;
