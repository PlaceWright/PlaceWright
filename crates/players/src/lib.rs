//! The server's side of a player: the `Player` instance, its character, health, death
//! and respawning. And the little a client does when players reach it by replication.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! Everything here is work a game server does. It makes and destroys instances and
//! decides where a character stands; it knows nothing of input, the camera, drawing
//! or how a character moves. Time is the seconds it is stepped with, and randomness
//! comes from the host.
//!
//! - [`Server`] holds the players: joining, `LoadCharacter`, and the respawn timers.
//! - `spawn` chooses a `SpawnLocation` and builds the character on it.
//! - `health` keeps every `Humanoid`'s `Health` in range, kills at zero and below
//!   `Workspace.FallenPartsDestroyHeight`, and fires `Died` and `HealthChanged`.
//!
//! - [`remote`] is the client's side: the signals of players and characters that
//!   arrive in a copy of the server's tree.
//!
//! The design is in `.claude/docs/core-design.md`, "Players, spawning and respawning".

mod clone;
mod health;
pub mod remote;
mod server;
mod spawn;

pub use server::{Error, Server, User};
