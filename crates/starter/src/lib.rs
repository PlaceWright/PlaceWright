//! The default scripts and the starter containers.
//!
//! - [`defaults`]: the default control, camera and animation scripts, which are Luau
//!   written against the engine's own script API, and the rule that puts them into a
//!   place that brings none of its own.
//! - [`starter`]: what a player gets on joining and a character on spawning: the
//!   camera and control settings of `StarterPlayer`, and copies of the scripts in
//!   `StarterPlayerScripts` and `StarterCharacterScripts`.
//! - [`interface`]: the interface of `StarterGui`, copied for each character by the
//!   client.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that. The
//! scripts are compiled in from `assets/scripts/`.
//!
//! The design is in `.claude/docs/design/client-scripts.md`.

pub mod defaults;
pub mod interface;
pub mod starter;
