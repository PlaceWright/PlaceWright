//! Rigs and animation.
//!
//! - [`Rig`]: a character as data, parts in a rest pose and the joints between them,
//!   read from text and built into a tree as a `Model`.
//! - [`joints`]: the `Motor6D` joints in a tree: placing the parts they hold from
//!   their root part, and posing them.
//! - [`Clip`]: an animation as data, keyframes of joint poses or curves, read from text
//!   or from the instances a file or a script holds one as.
//! - [`curve`]: values keyed at times, and the bytes a file keeps them in.
//! - [`Animator`]: playback for one rig, tracks that fade and mix into one pose.
//! - [`graph`]: animation graphs, nodes that select, blend and layer clips.
//! - [`ik`]: `IKControl`s, which turn a chain of joints so that its end reaches a target.
//! - [`bundled`]: our own two rigs and the clips for each.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//! Assets arrive as text; the bundled ones are compiled in.
//!
//! The design is in `.claude/docs/design/rig-and-animation.md`.

mod animator;
pub mod bundled;
mod channel;
mod clip;
mod clip_tree;
pub mod curve;
pub mod description;
pub mod graph;
pub mod ik;
pub mod joints;
mod pose;
mod rig;
mod sent;
mod text;
mod welds;

pub use animator::{Animator, Track, TrackEvent, TrackId, DEFAULT_FADE};
pub use channel::{turn_of, Channel, JointCurves, NumberChannel, NumberKey, Turn};
pub use clip::{Clip, Easing, Key, Marker, Priority, SentClip};
pub use clip_tree::{
    axis_curves, build_sequence, find_animation, float_keys, marker_keys, read_clip, rotation_keys,
    rotation_order, ClipReport, KEYS_PROPERTY,
};
pub use joints::{apply_pose, assemble, assemble_under, reseat, Posed};
pub use pose::JointPose;
pub use rig::{Rig, RigImage, RigJoint, RigPart, RigShape};
pub use sent::{pack_clip, unpack_clip};
pub use text::ParseError;
