//! What crosses between a game server's tree and a client's copy of it.
//!
//! A game server and a client each have their own `DataModel`. This crate is the
//! only thing that carries one to the other, and everything it carries is a message
//! of bytes on a transport connection:
//!
//! - [`wire`] is the wire form of a value.
//! - [`message`] holds the messages: [`ToClient`] and [`ToServer`].
//! - [`Replicator`] and [`ClientView`] are the server's end: what each client is
//!   told, and what a client's word may change.
//! - [`Mirror`] is the client's end: the copy, built from changes alone.
//! - [`close`] holds the codes a game server closes a connection with.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The design is in `.claude/docs/core-design.md`, "Client and server".

pub mod client;
pub mod close;
pub mod message;
pub mod server;
pub mod wire;

pub use client::{Applied, ApplyError, Mirror};
pub use message::{
    Change, Movement, ToClient, ToServer, TrackReport, MAX_CHANGES, MAX_STATES, MAX_TRACKS,
};
pub use server::{ClientView, MovementLimits, Replicator, Skip, Verdict};
pub use wire::{DecodeOther, EncodeOther, NetId, WireValue};
