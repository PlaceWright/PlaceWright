//! The transport between a client and a game server: the interface every transport
//! implements, the frame every message crosses in, and the in-memory loopback.
//!
//! The interface is poll-style and never blocks: a send queues bytes at once, and the
//! frame loop drains whatever has arrived. It assumes no threads, files or sockets, so
//! QUIC, WebTransport and the browser's own WebTransport can all sit behind it.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The design is in `.claude/docs/design/transport.md`.

pub mod address;
pub mod close;
#[cfg(not(target_arch = "wasm32"))]
pub mod conformance;
pub mod connection;
pub mod control;
pub mod frame;
pub mod inbox;
pub mod lag;
pub mod loopback;
pub mod mux;
pub mod places;
pub mod routes;
pub mod stream;
#[cfg(target_arch = "wasm32")]
pub mod web;
#[cfg(target_arch = "wasm32")]
pub mod web_socket;

pub use address::{CertificateHash, QuicAddress};
pub use connection::{
    Carried, Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector,
};
pub use connection::{ListenError, Listener, MessageConnection, SendError, Side};
pub use control::Control;
pub use frame::{decode, encode, frame_len, FrameError, Message, Reader, Writer};
pub use frame::{FRAME_OVERHEAD, HEADER_LEN, MAX_PAYLOAD, PROTOCOL_VERSION};
pub use inbox::{Inbox, Room};
pub use lag::Lagging;
pub use loopback::LOOPBACK_MAX_DATAGRAM;
pub use loopback::{LoopbackConnection, LoopbackConnector, LoopbackListener, LoopbackNetwork};
pub use places::Places;

/// Locks a mutex, ignoring poisoning: for data that is whole after a panic of whoever
/// held it, as a queue is that is only ever pushed to or popped from.
pub fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The largest unreliable message over the network, QUIC's or WebTransport's, in
/// bytes. It is fixed, so a message that fits once always fits; `placewright-quic`
/// says why it is this.
pub const NETWORK_MAX_DATAGRAM: usize = 1100;

// Code written against the loopback must not meet a larger limit over the network.
const _: () = assert!(NETWORK_MAX_DATAGRAM <= LOOPBACK_MAX_DATAGRAM);
