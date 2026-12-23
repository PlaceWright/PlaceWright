//! What the native implementations of the roles share: files and threads, which the
//! rest of this crate must not touch. It is behind the feature `native`, which only a
//! crate that is not client-safe turns on, so no browser build has it.
//!
//! - [`files`] keeps a secret in a new file.
//! - [`worker`] is a store's or the user records' thread, and the caller's side of it.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the feature `native` is for crates that are not client-safe"
)]

pub mod files;
pub mod worker;
