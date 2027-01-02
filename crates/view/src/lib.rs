//! A frame of the client as every host shows it: what the native player's window and
//! the browser client's page do alike.
//!
//! [`WorldView`] runs the client's frame and makes the picture of its tree, which a
//! [`Scenery`] reads, with the
//! work that grows with a place [spread over frames](work). [`Loading`] says when the
//! world can be shown, [`join`] how a join is waited for, [`Mouse`] where the
//! pointer is held, [`Restoring`] what becomes of a lost graphics device, and [`edit`] makes an edit of the text box that is typed in. The host owns the clock, the input, the renderer and what stands
//! over the picture, and hands in what this needs of them.
//!
//! This crate is client-safe: no files, threads or clocks.

mod display;
mod fly_camera;
pub mod join;
mod loading;
mod mouse;
mod restoring;
mod scenery;
mod tally;
mod typing;
pub mod work;
mod world;

pub use display::Display;
pub use fly_camera::{Control, FlyCamera};
pub use loading::Loading;
pub use mouse::Mouse;
pub use restoring::Restoring;
pub use scenery::{empty_frame, Scenery, Seen};
pub use tally::Tally;
pub use typing::edit;
pub use world::{camera, Meter, Picture, Shot, WorldView};
