//! The coordinator's HTTP API: the messages it carries, the game key that secures it,
//! and a client's end of it.
//!
//! This crate is native only and not client-safe: it uses threads, sockets and
//! files. The coordinator's side of the API is served by the server executable.
//!
//! - [`GameKey`] is the game's key pair, made once and kept. The client carries the
//!   public half; the coordinator makes its HTTPS certificate from the private half
//!   at startup. A client trusts the coordinator whose certificate holds the game's
//!   public key and whose handshake that key signed ([`trust`]).
//! - [`JoinCode`] is what a player hosting on the local network shows a friend: the
//!   coordinator's address and its key's [fingerprint](KeyFingerprint).
//! - [`cors`] is which pages from other origins may use the API.
//! - [`api`] is the paths and what each carries: the login and join frames of
//!   `placewright_login::wire`, and the coordinator's health as JSON.
//! - [`agent`] is how an agent on a host machine joins a coordinator with the
//!   agents' secret, takes its orders and tells what its game servers do.
//! - [`HttpsCoordinator`] is a client's [`CoordinatorLink`](placewright_roles::CoordinatorLink)
//!   over the API, asking on a thread of its own so that no frame waits.
//!
//! The design is in `.claude/docs/design/http-api.md`.

pub mod agent;
pub mod api;
mod client;
pub mod cors;
mod game_key;
mod join_code;
pub mod trust;

pub use client::{CoordinatorUrl, HttpsClient, HttpsCoordinator, ANSWER_TIMEOUT, CONNECT_TIMEOUT};
pub use game_key::{GameKey, GamePublicKey, PRIVATE_FILE, PUBLIC_FILE};
pub use join_code::{JoinCode, KeyFingerprint, KeyPin, FINGERPRINT_LEN};
