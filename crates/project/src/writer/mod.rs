//! Writing: a tree as a new folder, and a change back to the file it came from.

pub(crate) mod changes;
pub(crate) mod disk;
pub(crate) mod edit;
mod file;
mod folder;
mod names;
pub(crate) mod print;
mod recovery;
mod save;
pub(crate) mod values;
mod variant;

pub use changes::Changes;
pub use folder::{Folder, Options, LOOSE_PARTS};
pub use recovery::{whole_place, Recovered};
pub use save::{Changed, Files, Plan};
