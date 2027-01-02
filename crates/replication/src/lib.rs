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

mod client_end;
mod messages;
mod server_end;

pub use client_end::{client, interpolate};
pub use messages::remote::{
    too_large_for_a_datagram, WireRemote, MOST_FROM_CLIENT, MOST_FROM_SERVER, MOST_UNRELIABLE,
};
pub use messages::rotation::rounded;
pub use messages::teleport::{ServerFacts, TeleportWish, TeleportWord, MOST_TELEPORT_DATA};
pub use messages::{close, message, snapshot, teleport, terrain, wire};
pub use server_end::{ownership, remote, server};

pub use client_end::client::{Applied, ApplyError, Mirror, PutOwn};
pub use client_end::interpolate::Interpolator;
pub use messages::message::{
    Area, Change, EffectWord, Movement, PartReport, RemoteMovement, ToClient, ToServer,
    TrackReport, MAX_CHANGES, MAX_REPORTS, MAX_STATES, MAX_TRACKS,
};
pub use messages::wire::{DecodeOther, EncodeOther, NetId, WireValue};
pub use server_end::bodies::RootOf;
pub use server_end::foci::REQUEST_KEPT;
pub use server_end::ownership::{OwnedBody, PartLimits};
pub use server_end::remote::tracks_differ;
pub use server_end::server::{ClientView, MovementLimits, Replicator, Skip, Verdict};
pub use server_end::streaming::{INSTANCES_PER_TURN, STREAM_OUT_SLACK};
