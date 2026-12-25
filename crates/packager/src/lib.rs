//! The packager: from a project file and its place files to a game's packs.
//!
//! The `placewright` command is a thin face on these functions, and the developer
//! wizard calls the same ones:
//!
//! - [`project::read`] reads and checks a project file, [`Project::to_toml`] writes
//!   one back with every field it does not know kept;
//! - [`report::inspect`] says what a place holds, and what stands for each asset it
//!   refers to, its scripts' among them;
//! - [`assets`] lists the assets a project's places name with the files the developer
//!   supplies for them, and puts those in the packs;
//! - [`videos`] has the developer's own `ffmpeg` convert those the engine does not play;
//! - [`place_ids`] works out from the scripts which id each place of a game has;
//! - [`build::build`] bakes the packs, saying each step through a callback;
//! - [`outputs::write`] makes the outputs from the packs and the prebuilt runtimes,
//!   and [`outputs::report`] says what it made in the command's words.

mod asset_refs;
pub mod build;
pub mod place_ids;
pub mod project;
pub mod report;
pub mod scripts;
mod shipping;
pub mod translations;

pub use asset_refs::{assets, ids, references, videos};
pub use shipping::{icon, outputs, version};

pub use asset_refs::references::{AssetKind, Resolution};
pub use build::{build, build_with, Built, Progress};
pub use project::{read, Avatar, Hosting, Outputs, PlaceEntry, Project, ProjectError};
pub use report::{inspect, MadeId, PlaceReport, Reference, Use};
