//! Emoji, which no font held has: the system draws them, where a host has it do so.

use unicode_segmentation::UnicodeSegmentation;

use crate::families::FontRef;
use crate::fonts::Fonts;
use crate::raster::GlyphKey;

/// How wide and how high an emoji is, and how much of that is above the baseline, in ems.
pub(crate) const SIDE: f32 = 1.25;
const ABOVE: f32 = 0.97;

/// Draws emoji with the system's own font.
pub trait DrawEmoji {
    /// Whether it has this one: an emoji with all that is joined to it, such as the colour
    /// of its skin.
    fn has(&mut self, emoji: &str) -> bool;

    /// Draws one in a square `side` pixels a side, clear about it: red, green, blue and
    /// alpha, a row at a time from the top, with no colour multiplied by its alpha.
    fn draw(&mut self, emoji: &str, side: u32) -> Option<Vec<u8>>;
}

/// The emoji that text laid out had, and what draws them.
#[derive(Default)]
pub(crate) struct Emoji {
    by: Option<Box<dyn DrawEmoji>>,
    /// Each that was looked for, and whether it can be drawn. A glyph's number is its place.
    known: Vec<(Box<str>, bool)>,
}

impl Emoji {
    /// The glyph of the emoji `text` starts with, and its length in bytes.
    pub fn at(&mut self, text: &str) -> Option<(u16, usize)> {
        let by = self.by.as_mut()?;
        let first = text.chars().next().filter(|first| may_start(*first))?;
        let emoji = text.graphemes(true).next()?;
        // One that is drawn as text unless it is asked for in colour is let be where it is
        // not: a font may have it.
        if !(is_picture(first) || emoji.contains(['\u{fe0f}', '\u{20e3}'])) {
            return None;
        }
        let known = self.known.iter().position(|(known, _)| **known == *emoji);
        let at = match known {
            Some(at) => at,
            None => {
                let has = by.has(emoji);
                self.known.push((emoji.into(), has));
                self.known.len() - 1
            }
        };
        let glyph = u16::try_from(at).ok()?;
        self.known[at].1.then_some((glyph, emoji.len()))
    }
}

/// Whether a character may be the first of an emoji.
fn may_start(character: char) -> bool {
    matches!(character, '#' | '*' | '0'..='9' | '\u{a9}' | '\u{ae}' | '\u{203c}'..='\u{3299}' | '\u{1f000}'..='\u{1faff}')
}

/// Whether a character is an emoji with nothing after it that says so, by Unicode's
/// `Emoji_Presentation`.
fn is_picture(character: char) -> bool {
    matches!(character, '\u{231a}' | '\u{231b}' | '\u{23e9}'..='\u{23ec}' | '\u{23f0}' | '\u{23f3}'
        | '\u{25fd}' | '\u{25fe}' | '\u{2614}' | '\u{2615}' | '\u{2648}'..='\u{2653}' | '\u{267f}'
        | '\u{2693}' | '\u{26a1}' | '\u{26aa}' | '\u{26ab}' | '\u{26bd}' | '\u{26be}' | '\u{26c4}'
        | '\u{26c5}' | '\u{26ce}' | '\u{26d4}' | '\u{26ea}' | '\u{26f2}' | '\u{26f3}' | '\u{26f5}'
        | '\u{26fa}' | '\u{26fd}' | '\u{2705}' | '\u{270a}' | '\u{270b}' | '\u{2728}' | '\u{274c}'
        | '\u{274e}' | '\u{2753}'..='\u{2755}' | '\u{2757}' | '\u{2795}'..='\u{2797}' | '\u{27b0}'
        | '\u{27bf}' | '\u{2b1b}' | '\u{2b1c}' | '\u{2b50}' | '\u{2b55}' | '\u{1f000}'..='\u{1faff}')
}

/// Whether a character, with what follows it, is shown as an emoji wherever there are any.
pub(crate) fn is_emoji(text: &str) -> bool {
    let first = text.chars().next();
    first.is_some_and(|first| may_start(first) && is_picture(first))
        || (text.contains(['\u{fe0f}', '\u{20e3}']) && first.is_some_and(may_start))
}

impl Fonts {
    /// Has emoji drawn by `by`. Text laid out before is to be laid out again. Where there
    /// is none, an emoji is what the fonts held make of it, which is an empty box.
    pub fn draw_emoji_with(&mut self, by: Box<dyn DrawEmoji>) {
        self.emoji = Emoji {
            by: Some(by),
            known: Vec::new(),
        };
        self.changed();
    }

    /// Draws the emoji of a layout's glyph in a square `side` pixels a side, as
    /// [`DrawEmoji::draw`] does. Nothing is kept: the caller keeps it.
    pub fn emoji(&mut self, key: &GlyphKey, side: u32) -> Option<Vec<u8>> {
        let (emoji, _) = self.emoji.known.get(usize::from(key.emoji()?))?;
        let drawn = self.emoji.by.as_mut()?.draw(emoji, side)?;
        (drawn.len() == side as usize * side as usize * 4).then_some(drawn)
    }
}

impl GlyphKey {
    /// Its number, if it is an emoji: [`Fonts::emoji`] draws it, and it has no coverage.
    pub fn emoji(&self) -> Option<u16> {
        (self.file == FontRef::Emoji).then_some(self.glyph)
    }

    /// Whether it is what is drawn round a letter or beneath it: its stroke or its shadow.
    pub fn is_round(&self) -> bool {
        self.stroke > 0 || self.blur > 0
    }

    /// The sides of the square an emoji is drawn in, in pixels, whose left edge is at its
    /// pen, and how far above the baseline its top is.
    pub fn emoji_square(&self) -> (f32, f32) {
        let em = self.em as f32 / 64.0;
        (em * SIDE, em * ABOVE)
    }
}
