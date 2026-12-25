//! The interface: rectangles, words and images in planes of their own, over the
//! finished picture or in the world. Whoever lays an interface out hands it over as
//! [`GuiQuad`]s; the renderer knows nothing of buttons, fonts or layouts.
//!
//! Every quad is one instance of one strip, and its shader works out the corners, the
//! outline, the clip and the fading edges, so quads that read the same image are one
//! draw. A layer whose shapes are the same `Rc` as the last frame's sends nothing but
//! where it is.

pub(crate) mod gui_painter;
mod gui_pipelines;
mod held;
mod layer;
pub(crate) mod overlay;
mod quads;
mod view;

pub use layer::{
    GuiCast, GuiGradient, GuiGradientShape, GuiGradientTile, GuiGroup, GuiJoin, GuiLayer, GuiPaint,
    GuiPlace, GuiQuad, GuiShadow, GuiShape, GuiShapes,
};
