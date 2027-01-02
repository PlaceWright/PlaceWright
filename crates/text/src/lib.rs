//! Text: the fonts a game is given, rich text, shaping and laying out lines, where a
//! caret stands, and glyphs as coverage.
//!
//! The font files are in `assets/fonts` and are not in this crate. A host puts them in a
//! pack under the ids of [`FONT_FILES`], fetches those [`Fonts::take_wanted`] names and
//! hands their bytes to [`Fonts::supply`]. Until a font comes, text in it is laid out by
//! estimate and has no glyphs.
//!
//! This crate is client-safe: no files, threads, sockets or clock.

mod caret;
mod emoji;
mod face;
mod fallback;
mod families;
mod features;
mod fonts;
mod layout;
mod raster;
mod rich;
mod shape;
mod system;
mod words;

pub use caret::Caret;
pub use emoji::DrawEmoji;
pub use face::Face;
pub use fallback::fallback_list;
pub use families::{family_names, FontFile, FONT_FILES};
pub use features::features_error;
pub use fonts::{FamilyInfo, Fonts};
pub use layout::{
    Align, Direction, Line, PlacedGlyph, Rect, RectKind, Request, Stroke, TextLayout, Truncate,
};
pub use raster::{GlyphImage, GlyphKey, StrokeJoin};
pub use system::{DrawText, FontWish, Look, SystemFont, SystemFonts};

/// A colour as red, green and blue, each from 0 to 1.
pub type Colour = [f32; 3];

/// The content id of the list of a game's own fonts for the characters others lack, which
/// [`fallback_list`] makes.
pub const FALLBACK_LIST: &str = fallback::LIST;
