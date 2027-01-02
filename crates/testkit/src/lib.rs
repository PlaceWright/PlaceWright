//! What the crates' tests share, so that none of it is written twice. It is a
//! dev-dependency alone: no program and no library links it.
//!
//! - [`animations`]: an animation file.
//! - [`clothes`]: a body and layered clothing to put on it.
//! - [`keys`]: key pairs of RSA. Behind the feature `keys`.
//! - [`places`]: the saved places of `fixtures/places`, and finding things in a tree.
//! - [`world`]: a runtime whose output is kept, parts to stand on, and the simulation.
//!   Behind the feature `world`.
//! - [`process`]: a folder of a test's own, and a program run beside the test.
//! - [`remotes`]: a place whose scripts use every kind of remote.
//! - [`text`]: a tree as text, to compare two.
//! - [`travel`]: a game of two places that teleports its players between them.
//! - [`tree`]: a tree of a test's own, instances in it and what they hold.
//! - [`unions`]: unions as a place file keeps them.
//! - [`links`]: connections that lose, count or end what they carry.
//! - [`network`]: a network a client can be moved on and cut off from.

pub mod animations;
pub mod clothes;
pub mod files;
#[cfg(feature = "keys")]
pub mod keys;
pub mod links;
pub mod meshes;
pub mod network;
pub mod places;
pub mod process;
pub mod remotes;
pub mod text;
pub mod travel;
pub mod tree;
pub mod unions;
#[cfg(feature = "world")]
pub mod world;

/// The length of one simulation step, in seconds.
pub const STEP: f64 = 1.0 / 60.0;
