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

pub use classes::{constraint, effects, humanoid, material, model, part, streaming, workspace};
pub use classes::{scale, value_objects};
pub use motion::{easing, tween};
pub use tree::{classdb, datamodel, tags};

pub use tree::classdb::{
    ClassDb, ClassDbBuilder, ClassInfo, ClassTags, EnumInfo, EnumItem, EnumKey,
};
pub use tree::classdb::{PropertyInfo, PropertyLink, PropertySpread, PropertyTags, PropertyView};
pub use tree::datamodel::{flush, flush_with_limit, ConnectionId, DataModel, Error, InstanceId};
pub use tree::datamodel::{Listener, PendingCall, Signal, TreeChange, FLUSH_DEPTH_LIMIT};
pub use tree::read::Reader;
pub use value::{Value, ValueType};
