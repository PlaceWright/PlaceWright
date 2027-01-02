//! Interface stories: one piece of a game's interface alone, at several sizes, with controls
//! for its values. [`Stories`] is what is looked at, and knows of no window. [`panel`] lays it
//! out in any `egui`, so that it may be a part of another window. [`shell`] is a window of its
//! own, and [`shot`] writes pictures with none.

mod canvas;
mod control;
mod keys;
mod look;
pub mod panel;
mod play;
mod project;
pub mod shell;
pub mod shot;
mod stories;
mod watch;

pub use canvas::{Canvas, Laid};
pub use control::{Control, Kind};
pub use look::Backdrop;
pub use panel::Panel;
pub use play::{Found, Line, Listing, Storybook};
pub use project::Project;
pub use stories::{Pane, Size, Stands, Stories, Wanted, LONGEST};
