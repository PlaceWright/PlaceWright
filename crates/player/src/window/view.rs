//! The open window with what draws to it, and a picture written to a file.

use std::sync::Arc;

use placewright_render::{Color, Frame, Image, Renderer};
use winit::dpi::PhysicalPosition;
use winit::window::{CustomCursor, Window};

use crate::screens::ui::Ui;

/// What the window shows until there is a sky to draw, and behind the loading
/// screen.
pub const BACKGROUND: Color = Color::new(0.45, 0.62, 0.84);

/// The window and what draws to it. The renderer is declared first so that it is
/// dropped before the window it draws to.
pub struct View {
    pub renderer: Box<dyn Renderer>,
    pub window: Arc<Window>,
    /// The pointers a script may ask for.
    pub cursors: Vec<Cursor>,
    /// Lays out the screens drawn over the picture.
    pub ui: Ui,
}

impl View {
    pub fn size(&self) -> [u32; 2] {
        let size = self.window.inner_size();
        [size.width, size.height]
    }

    /// Its middle, in pixels from its top left.
    pub fn middle(&self) -> [f32; 2] {
        let size = self.window.inner_size();
        [size.width as f32 / 2.0, size.height as f32 / 2.0]
    }

    /// Puts the pointer at a place in it, in pixels from its top left.
    pub fn put_pointer(&self, at: [f32; 2]) {
        let _ = self
            .window
            .set_cursor_position(PhysicalPosition::new(f64::from(at[0]), f64::from(at[1])));
    }
}

/// One pointer: as the window system shows it, and what the picture needs to draw it.
pub struct Cursor {
    /// Its content name.
    pub name: &'static str,
    pub system: CustomCursor,
    /// The pixel that is the point, from the image's top left.
    pub hot: [f32; 2],
    /// The image's width and height in pixels.
    pub size: [f32; 2],
}

/// What the window shows behind the loading screen.
pub fn empty_frame() -> Frame {
    Frame {
        clear: BACKGROUND,
        camera: Default::default(),
        lighting: Default::default(),
        blocks: Vec::new(),
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        effects: None,
        post: Default::default(),
        gui: Vec::new(),
        pointer: None,
    }
}

/// Draws `frame` off screen, with the overlay, and writes it to `path`.
pub fn capture(renderer: &mut dyn Renderer, frame: &Frame, path: &str) -> Result<(), String> {
    renderer
        .capture(frame)
        .map_err(|error| error.to_string())
        .and_then(|picture| save_png(path, &picture))
        .map_err(|error| format!("cannot save `{path}`: {error}"))
}

/// Writes a picture as a PNG file.
fn save_png(path: &str, picture: &Image) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        picture.width(),
        picture.height(),
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer
        .write_image_data(picture.rgba())
        .map_err(|error| error.to_string())?;
    writer.finish().map_err(|error| error.to_string())
}
