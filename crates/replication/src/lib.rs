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
//! - [`remote`] is the server's end of other players' characters, and
//!   [`Interpolator`] the client's: a character the client does not own is drawn
//!   from a stream of where its root part is.
//! - [`Mirror`] is the client's end: the copy, built from changes alone.
//! - [`close`] holds the codes a game server closes a connection with.
//! - [`terrain`] carries a terrain's voxels: the grid as it is now, then the chunks
//!   that changed, or in a place that streams, the chunks near each client.
//! - [`snapshot`] keeps what a client is first told of a tree as bytes, for a pack.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The design is in `.claude/docs/design/client-and-server.md`.

pub mod client;
pub mod close;
pub mod interpolate;
pub mod message;
pub mod remote;
pub mod server;
pub mod snapshot;
pub mod terrain;
pub mod wire;

pub use client::{Applied, ApplyError, Mirror};
pub use interpolate::Interpolator;
pub use message::{
    Change, Movement, RemoteMovement, ToClient, ToServer, TrackReport, MAX_CHANGES, MAX_STATES,
    MAX_TRACKS,
};
pub use remote::tracks_differ;
pub use server::{ClientView, MovementLimits, Replicator, Skip, Verdict};
pub use wire::{DecodeOther, EncodeOther, NetId, WireValue};
