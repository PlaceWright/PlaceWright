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

mod assets;
mod camera;
mod characters;
mod chat;
mod direct;
mod instance;
mod interface;
mod lighting;
mod localization;
mod market;
mod playback;
mod remote;
mod runtime;
mod services;
mod solid;
mod stores;
mod teleport;
mod values;
mod world;

pub use instance::makers::Maker;
pub use market::{OwnSubscription, OwnSubscriptions, ShopKind, ShopPrompt, ShopState};
pub use placewright_core::input::{InputEvent, Key, MouseBehavior, MouseButton};
pub use placewright_core::scheduler::StepReport;
pub use placewright_gui::Gui;
pub use placewright_players::{Error as PlayerError, Request, User};
pub use placewright_rig::Priority;
pub use playback::animation::{AnimationAsset, ClipTree, TrackMirror};
pub use playback::video::VideoLoaded;
pub use remote::session::{ExitReason, SoundPlayed};
pub use remote::{Passing, RemoteWatcher};
pub use runtime::debugged;
pub use runtime::{
    compile, terminal_output, Error, Job, OpenStep, Outcome, OutputLevel, OutputSink, Pulse,
    Runtime, DEFAULT_SCRIPT_TIMEOUT,
};
pub use services::{Outside, Preload};
pub use stores::Stores;
pub use teleport::{Belongings, Here, Leaving, TeleportAsk, TeleportNews, Wish};
pub use world::camera::CameraView;

/// The registry name under which the glue's metamethods are kept.
const META_KEY: &str = "placewright.meta";
