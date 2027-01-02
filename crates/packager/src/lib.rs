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
//! - [`naming`] renames a file of the assets folder with all that names it, and turns
//!   paths into other references;
//! - [`defaults`] is the library of our originals for the files Roblox ships with its
//!   programs;
//! - [`videos`] has the developer's own `ffmpeg` convert those the engine does not play;
//! - [`place_ids`] works out from the scripts which id each place of a game has;
//! - [`purchases`] says whether the scripts sell anything, and what;
//! - [`store_page`] makes what a store asks of a game: its pictures, its privacy policy
//!   and the answers that follow from it;
//! - [`bake`] makes ahead of time what a player would make of each image and mesh;
//! - [`build::build`] bakes the packs, saying each step through a callback;
//! - [`outputs::write`] makes the outputs from the packs and the prebuilt runtimes,
//!   and [`outputs::report`] says what it made in the command's words.

mod asset_refs;
pub mod bake;
pub mod build;
pub mod place_ids;
pub mod player_keys;
pub mod project;
pub mod purchases;
pub mod report;
mod room;
pub mod scripts;
mod shipping;
pub mod store_page;
pub mod translations;

pub use asset_refs::{assets, defaults, ids, naming, references, videos};
pub use shipping::{icon, outputs, version};

pub use asset_refs::references::{AssetKind, Resolution};
pub use build::{build, build_for, build_with, Built, Progress};
pub use project::{
    read, Avatar, Compress, Compression, Hosting, Outputs, PlaceEntry, Project, ProjectError,
};
pub use report::{inspect, inspect_entry, MadeId, PlaceReport, Reference, Use};
