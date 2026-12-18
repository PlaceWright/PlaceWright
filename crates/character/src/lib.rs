//! The character: the smallest model a `Humanoid` can move, and the controller that
//! moves it.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The two halves are kept apart because they end up on different sides of the wire:
//!
//! - [`build`] makes a character in the tree. Deciding when and where one is made is
//!   the server's business.
//! - [`controller`] moves every character in the tree. It is the simulation of a
//!   player's own character, which runs on that player's client.
//! - [`follow`] fires the controller's signals on a copy of a character that the
//!   other side moves: a game server's copy of a player's character.
//!
//! The controller needs only a `Model` holding a `Humanoid` and a part named
//! `HumanoidRootPart`, so a full rig can be put in the model without changing it.
//!
//! The design is in `.claude/docs/core-design.md`, "The character".

pub mod build;
pub mod controller;
pub mod follow;

pub use build::{build_character, Character, CharacterSettings, ROOT_PART_SIZE};
pub use controller::Characters;
pub use follow::Follower;
