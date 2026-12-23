//! What the native implementations of the roles share, with the standard library alone.
//!
//! This crate is native only and not client-safe: it uses threads and files, so no
//! crate the browser client links may depend on it. It touches only the files and
//! folders it is given.
//!
//! - [`files`] makes folders and keeps a secret in a new file.
//! - [`worker`] is a store's or the user records' thread, and the caller's side of it.
//!
//! The design is in `.claude/docs/design/roles.md`.

pub mod files;
pub mod worker;
