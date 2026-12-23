//! What the crates' tests share, so that none of it is written twice. It is a
//! dev-dependency alone: no program and no library links it.
//!
//! - [`animations`]: an animation file.
//! - [`places`]: the saved places of `fixtures/places`, and finding things in a tree.
//! - [`world`]: a runtime whose output is kept, parts to stand on, and the simulation.
//!   Behind the feature `world`.
//! - [`process`]: a folder of a test's own, and a program run beside the test.
//! - [`links`]: connections that lose, count or end what they carry.

pub mod animations;
pub mod links;
pub mod places;
pub mod process;
#[cfg(feature = "world")]
pub mod world;

/// The length of one simulation step, in seconds.
pub const STEP: f64 = 1.0 / 60.0;
