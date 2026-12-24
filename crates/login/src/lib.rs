//! Guest login, the client's half and the messages: a client's guest key and its
//! proof, and the messages of login and join between a client and its coordinator.
//!
//! - [`GuestKey`] is the key pair a client makes on its first run, from a seed kept in
//!   a [`KeyStore`]; where the store keeps it is the platform's business (a file for a
//!   native client, the browser's storage for a page).
//! - [`GuestKey::prove`] signs a challenge from the identity role, for one game and
//!   one purpose; [`verify`] checks it.
//! - [`wire`] holds the request and answer frames between a client and its
//!   coordinator, the coordinator's [`serve`], and the client's helpers.
//! - [`servers`] writes what a game server asks of its coordinator, and the answer, as
//!   text for whatever carries it between their processes.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets, randomness of its own or the wall clock. `clippy.toml` in this
//! crate enforces that. A key's seed is drawn by the platform and handed in.
//!
//! The design is in `.claude/docs/design/identity.md`.

mod key;
pub mod servers;
pub mod wire;

pub use key::{proof_message, verify, GuestKey, KeyStore, MemoryKeyStore, LOGIN_PURPOSE, SEED_LEN};
pub use wire::{
    challenge_request, join_request, read_challenge, read_joined, serve, FromCoordinator,
    ToCoordinator,
};
