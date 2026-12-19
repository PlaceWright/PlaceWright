//! The developer wizard: a window that writes a project file, `placewright.toml`,
//! and runs the packager on it. It is a face on `placewright-packager`, not a second
//! packager: every answer it takes is a field of the project file.
//!
//! [`state`] holds the project and the steps with no window; [`screens`] draws
//! them; [`style`] is the look, and the only place a styling library is called.

pub mod screens;
pub mod state;
pub mod style;

pub use screens::Dialogs;
pub use state::{Notice, PlaceSummary, Step, Wizard};
