//! The game server: one place in its own runtime, the clients connected to it, and
//! the loop that gives it turns. It links no renderer and no window, so it runs on a
//! machine with neither.
//!
//! The windowed player runs a [`GameServer`](server::GameServer) on a thread of its
//! own; the `placewright-server` executable runs one in its main thread. Both hand it
//! a tree, a [`Listener`](placewright_transport::Listener) and a
//! [`Door`](server::Door), and from then on it calls only interfaces.

pub mod hearing;
pub mod host;
pub mod pace;
pub mod server;
pub mod simulation;
