//! The renderer interface, and the renderer behind it built on `wgpu`.
//!
//! The rest of the engine draws through [`Renderer`] and never sees `wgpu`. A frame is
//! described by a [`Frame`]: plain data, filled in by whoever owns the scene.
//!
//! This crate is client-safe: it does not open windows, read files or keep time. The
//! host makes the window or canvas and hands it over as a surface target.

mod wgpu_renderer;

pub use wgpu_renderer::WgpuRenderer;

/// A colour with red, green and blue from 0 to 1, in sRGB as a script would write it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Color {
    pub const fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }
}

/// Everything the renderer needs to draw one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// What the picture is cleared to before anything is drawn.
    pub clear: Color,
}

/// Why a renderer could not be made.
#[derive(Debug)]
pub enum RenderError {
    /// The window or canvas could not be drawn to.
    Surface(String),
    /// No graphics adapter fits the surface.
    NoAdapter(String),
    /// The adapter would not give a device.
    Device(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Surface(why) => write!(f, "cannot draw to the window: {why}"),
            RenderError::NoAdapter(why) => write!(f, "no graphics adapter: {why}"),
            RenderError::Device(why) => write!(f, "cannot open the graphics device: {why}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// What became of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    /// The frame is on screen.
    Yes,
    /// The surface was not ready (resized, hidden or lost) and has been set up again.
    /// Nothing was shown; draw the next frame as usual.
    Skipped,
}

/// A renderer. One implementation exists, [`WgpuRenderer`]; the interface is what
/// leaves room for others.
pub trait Renderer {
    /// The picture is now this many pixels. A zero size is ignored.
    fn resize(&mut self, width: u32, height: u32);

    /// Draws a frame and shows it.
    fn render(&mut self, frame: &Frame) -> Presented;

    /// The adapter and backend in use, for logs.
    fn description(&self) -> String;
}
