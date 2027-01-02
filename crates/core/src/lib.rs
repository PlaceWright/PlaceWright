//! Instances, properties, signals and the task scheduler.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The design is in `.claude/docs/core-design.md`.

mod classes;
pub mod input;
mod motion;
pub mod scheduler;
mod tree;
pub mod value;

pub use classes::{
    adorn, collision, constraint, effects, humanoid, lighting, made, material, mechanism, model,
    mover, older_names, ownership, part, picture, players, remote, scale, sensor, sound, streaming,
    touch, union, value_objects, video, word, workspace, world,
};
pub use motion::{damp, easing, tween};
pub use tree::{classdb, datamodel, placed, tags};

pub use tree::classdb::{
    ClassDb, ClassDbBuilder, ClassInfo, ClassTags, EnumInfo, EnumItem, EnumKey,
};
pub use tree::classdb::{
    PropertyInfo, PropertyLink, PropertySpread, PropertyTags, PropertyView, Pull,
};
pub use tree::datamodel::{flush, flush_with_limit, ConnectionId, DataModel, Error, InstanceId};
pub use tree::datamodel::{
    Collector, Follower, Listener, Loose, PendingCall, Signal, TreeChange, FLUSH_DEPTH_LIMIT,
};
pub use tree::read::{Reader, Styled};
pub use value::{Value, ValueType};
