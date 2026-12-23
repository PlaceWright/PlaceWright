//! Instances, properties, signals and the task scheduler.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The design is in `.claude/docs/core-design.md`.

mod cframe;
pub mod classdb;
mod clone;
pub mod constraint;
pub mod datamodel;
pub mod easing;
pub mod effects;
pub mod humanoid;
pub mod input;
pub mod part;
pub mod scheduler;
pub mod streaming;
pub mod tween;
pub mod value;

pub use classdb::{ClassDb, ClassDbBuilder, ClassInfo, ClassTags, EnumInfo, EnumItem, EnumKey};
pub use classdb::{PropertyInfo, PropertyLink, PropertySpread, PropertyTags, PropertyView};
pub use datamodel::{flush, flush_with_limit, ConnectionId, DataModel, Error, InstanceId};
pub use datamodel::{Listener, PendingCall, Signal, TreeChange, FLUSH_DEPTH_LIMIT};
pub use value::{Value, ValueType};
