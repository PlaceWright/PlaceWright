//! The letters of a wireframe's labels: each an image the renderer is given once.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_render::{Image, Renderer};
use placewright_text::{Face, Fonts, GlyphKey, Request};

/// What the name of a letter's image begins with. No asset's does.
const PREFIX: &str = "letter:";

/// The font of a label.
const FONT: &str = "SourceSans";

/// The largest a label is drawn, in pixels, as for text of the interface.
const LARGEST: f32 = 100.0;

pub(crate) fn is_letter(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// A letter's image and where it is from the pen, right and down, with its size, in
/// pixels.
#[derive(Clone)]
struct Letter {
    image: Rc<str>,
    offset: [f32; 2],
    size: [f32; 2],
}

/// A letter of a label laid out: its image, its left top corner from the label's own,
/// right and down, and its size, in pixels.
pub(super) struct Laid {
    pub image: Rc<str>,
    pub at: [f32; 2],
    pub size: [f32; 2],
}

/// Every letter drawn so far.
#[derive(Default)]
pub(super) struct Letters {
    known: HashMap<GlyphKey, Option<Letter>>,
    /// Those the renderer has not been given.
    fresh: Vec<(Rc<str>, Image)>,
}

impl Letters {
    /// Lays out a label of lines `size` pixels high. Also gives the label's own size. A
    /// label whose font has not come has no letters yet.
    pub fn lay(&mut self, fonts: &mut Fonts, text: &str, size: f32) -> (Vec<Laid>, [f32; 2]) {
        if size.is_nan() || size <= 0.0 {
            return Default::default();
        }
        let face = Face::from_legacy(FONT).unwrap_or_else(|| Face::new(FONT, 400, false));
        let layout = fonts.layout(&Request::new(text, &face, size.min(LARGEST)));
        let mut laid = Vec::new();
        for glyph in &layout.glyphs {
            let next = self.known.len();
            let letter = self.known.entry(glyph.key).or_insert_with(|| {
                let drawn = fonts.raster(&glyph.key);
                let white = |covered: &u8| [255, 255, 255, *covered];
                let rgba = drawn.coverage.iter().flat_map(white).collect();
                let image = Image::new(drawn.width, drawn.height, rgba)?;
                let name: Rc<str> = format!("{PREFIX}{next}").into();
                self.fresh.push((name.clone(), image));
                Some(Letter {
                    image: name,
                    offset: [drawn.left as f32, drawn.top as f32],
                    size: [drawn.width as f32, drawn.height as f32],
                })
            });
            if let Some(letter) = letter {
                laid.push(Laid {
                    image: letter.image.clone(),
                    at: [glyph.x + letter.offset[0], glyph.y + letter.offset[1]],
                    size: letter.size,
                });
            }
        }
        (laid, layout.size)
    }

    /// Gives the renderer the letters it has not been given.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        for (name, image) in self.fresh.drain(..) {
            renderer.set_image(&name, &image);
        }
    }
}
