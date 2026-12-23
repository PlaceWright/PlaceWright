//! The Luau binding over the core.
//!
//! A [`Runtime`] binds one Luau state to one `DataModel`. Scripts see instances, values
//! and signals and nothing of the host; waiting goes through the core's scheduler and
//! time is simulated.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The design is in `.claude/docs/design/scheduler-and-luau.md`, "The Luau binding".

mod animation;
mod attributes;
mod brick_color;
mod call;
mod camera;
mod client;
mod effects;
mod gui;
mod humanoid;
mod input;
mod instance;
mod instance_methods;
mod json;
mod materials;
mod players;
mod raycast;
mod region;
mod require;
mod runtime;
mod sandbox;
mod signal;
mod sound;
mod stores;
mod task;
mod terrain;
mod tween;
mod value_methods;
mod value_types;
mod values;

pub use animation::TrackMirror;
pub use camera::CameraView;
pub use placewright_core::input::{InputEvent, Key, MouseBehavior, MouseButton};
pub use placewright_core::scheduler::StepReport;
pub use placewright_gui::Gui;
pub use placewright_players::{Error as PlayerError, User};
pub use placewright_rig::Priority;
pub use raycast::{RaycastHit, RaycastQuery};
pub use runtime::{
    compile, Error, Outcome, OutputLevel, OutputSink, Runtime, DEFAULT_SCRIPT_TIMEOUT,
};
pub use stores::Stores;

/// The registry name under which the glue's metamethods are kept.
const META_KEY: &str = "placewright.meta";
