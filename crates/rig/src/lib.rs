//! Rigs and animation.
//!
//! - [`Rig`]: a character as data, parts in a rest pose and the joints between them,
//!   read from text and built into a tree as a `Model`.
//! - [`joints`]: the `Motor6D` joints in a tree: placing the parts they hold from
//!   their root part, and posing them.
//! - [`Clip`]: an animation as data, keyframes of joint poses read from text.
//! - [`Animator`]: playback for one rig, tracks that fade and mix into one pose.
//! - [`bundled`]: the default rig and its idle, walk, jump and fall clips.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//! Assets arrive as text; the bundled ones are compiled in.
//!
//! The design is in `.claude/docs/core-design.md`, "The rig and animation".

mod animator;
pub mod bundled;
mod clip;
pub mod joints;
mod pose;
mod rig;
mod text;

pub use animator::{Animator, Track, TrackEvent, TrackId, DEFAULT_FADE};
pub use clip::{Clip, Easing, Key, Marker, Priority};
pub use joints::{apply_pose, assemble, assemble_under};
pub use pose::JointPose;
pub use rig::{Rig, RigImage, RigJoint, RigPart, RigShape, RigWeld};
pub use text::ParseError;
