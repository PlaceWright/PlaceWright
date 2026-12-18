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
//! The design is in `.claude/docs/core-design.md`, section "The transport".

pub mod close;
#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
pub mod connection;
pub mod control;
pub mod frame;
pub mod loopback;

pub use connection::{Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector};
pub use connection::{ListenError, Listener, MessageConnection, SendError, Side};
pub use control::Control;
pub use frame::{decode, encode, frame_len, FrameError, Message, Reader, Writer};
pub use frame::{FRAME_OVERHEAD, HEADER_LEN, MAX_PAYLOAD, PROTOCOL_VERSION};
pub use loopback::LOOPBACK_MAX_DATAGRAM;
pub use loopback::{LoopbackConnection, LoopbackConnector, LoopbackListener, LoopbackNetwork};
