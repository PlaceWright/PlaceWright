//! The packager: from a project file and its place files to a game's packs.
//!
//! The `placewright` command is a thin face on these functions, and the developer
//! wizard calls the same ones:
//!
//! - [`project::read`] reads and checks a project file, [`Project::to_toml`] writes
//!   one back with every field it does not know kept;
//! - [`report::inspect`] says what a place holds, and what stands for each asset it
//!   refers to;
//! - [`build::build`] bakes the packs, saying each step through a callback, and
//!   [`build::write`] puts the ones the outputs need on disk.

pub mod build;
pub mod project;
pub mod references;
pub mod report;

pub use build::{build, Built, Progress};
pub use project::{read, Outputs, PlaceEntry, Project, ProjectError};
pub use references::Resolution;
pub use report::{inspect, PlaceReport, Reference};
