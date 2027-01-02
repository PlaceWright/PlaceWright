//! What the native implementations of the roles share, and what the native hosts share of files.
//!
//! This crate is native only and not client-safe: it uses threads and files, so no
//! crate the browser client links may depend on it. It touches only the files and
//! folders it is given, and the system's fonts.
//!
//! - [`asset_folder`] names a project's asset files and puts one in their folder.
//! - [`asset_lock`] is the record of what of that folder was uploaded, and its ids.
//! - [`clock`] is the clock of a game played here, which can stand still.
//! - [`details`] is what a pack says of the game's assets and of how people look.
//! - [`files`] makes folders and keeps a secret in a new file.
//! - [`leash`] starts a program that ends when this one does.
//! - [`loose`] takes the assets folder beside a place played with no pack.
//! - [`machine`] says how busy this machine is.
//! - [`stderr`] takes what this process writes to standard error.
//! - [`system_fonts`] finds fonts of the system's for the characters ours lack.
//! - [`trust`] keeps which folders a person lets programs be run from.
//! - [`work`] runs work on threads of its own for the crates that start none.
//! - [`worker`] is a store's or the user records' thread, and the caller's side of it.
//!
//! The design is in `.claude/docs/design/roles.md`.

pub mod asset_folder;
pub mod asset_lock;
pub mod clock;
pub mod details;
pub mod files;
pub mod leash;
pub mod loose;
pub mod machine;
pub mod sounds;
pub mod stderr;
pub mod system_fonts;
pub mod trust;
pub mod work;
pub mod worker;
