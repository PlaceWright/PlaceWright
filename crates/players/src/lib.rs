//! The server's side of a player: the `Player` instance, its character, health, death
//! and respawning.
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
//! The design is in `.claude/docs/core-design.md`, "Players, spawning and respawning".

mod clone;
mod health;
mod server;
mod spawn;

pub use server::{Error, Server, User};
