//! The open window with what draws to it, and a picture written to a file.

use std::sync::Arc;

use placewright_pack::image::{encode_png_with, Effort};
use placewright_render::{Frame, Image, Renderer};
use placewright_view::Display;
use winit::dpi::PhysicalPosition;
use winit::event_loop::ActiveEventLoop;
use winit::window::{CustomCursor, Window};

use crate::screens::ui::Ui;

/// The window and what draws to it. The renderer is declared first so that it is
/// dropped before the window it draws to.
pub struct View {
    pub renderer: Box<dyn Renderer>,
    pub window: Arc<Window>,
    /// How large the display is set to show things.
    pub display: Display,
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

    /// Its middle, in the game's pixels from its top left.
    pub fn middle(&self) -> [f32; 2] {
        let [width, height] = self.size();
        let size = self.display.to_game([width as f32, height as f32]);
        size.map(|side| side / 2.0)
    }

    /// Puts the pointer at a place in it, in the game's pixels from its top left.
    pub fn put_pointer(&self, at: [f32; 2]) {
        let at = self.display.to_picture(at);
        let _ = self
            .window
            .set_cursor_position(PhysicalPosition::new(f64::from(at[0]), f64::from(at[1])));
    }
}

/// One pointer as the window system shows it.
pub struct Cursor {
    /// Its content name.
    pub name: &'static str,
    pub system: CustomCursor,
}

impl Cursor {
    /// Every one of ours, as large as `display` shows things.
    pub fn all(event_loop: &ActiveEventLoop, display: Display) -> Vec<Cursor> {
        placewright_scene::cursors::all(display.scale())
            .into_iter()
            .filter_map(|(name, image, hot)| {
                let source = CustomCursor::from_rgba(
                    image.rgba().to_vec(),
                    u16::try_from(image.width()).ok()?,
                    u16::try_from(image.height()).ok()?,
                    u16::try_from(hot[0]).ok()?,
                    u16::try_from(hot[1]).ok()?,
                )
                .ok()?;
                Some(Cursor {
                    name,
                    system: event_loop.create_custom_cursor(source),
                })
            })
            .collect()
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
    let (width, height) = (picture.width(), picture.height());
    let png = encode_png_with(width, height, picture.rgba(), Effort::Quick)?;
    std::fs::write(path, png).map_err(|error| error.to_string())
}
