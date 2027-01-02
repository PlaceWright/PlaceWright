//! The fonts of the player's own system, for the characters no font of ours has.
//!
//! A host gives one of two things. A native one finds [font files](SystemFonts), which are
//! read where they are and drawn from as ours are. A browser lets no page read its fonts,
//! so it [draws the words](DrawText) itself.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use harfrust::Script;
use skrifa::Font;
use unicode_segmentation::UnicodeSegmentation;

use crate::families::{Choice, FontRef, BOLD};
use crate::fonts::Fonts;
use crate::raster::{self, GlyphImage, GlyphKey, StrokeJoin, STEPS};
use crate::shape::script_of;

/// The height of a line, in ems, that decides how large the system's letters are beside
/// ours, whatever font it has: as Roblox was seen to draw them. Chinese, Japanese and
/// Korean have one of their own.
const LINE: f32 = 1.368;
const LINE_OF_HAN: f32 = 1.48;

/// What a font is looked for with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontWish {
    /// What it is to draw: a character, with any marks on it.
    pub text: String,
    /// The language that is in, as `ja` or `zh-Hant`, by which the characters that Chinese,
    /// Japanese and Korean share are drawn. Empty where nothing tells.
    pub language: String,
    pub weight: u16,
    pub italic: bool,
}

/// A font of the system's.
pub struct SystemFont {
    /// Its own among the system's fonts: two with one name are the same font.
    pub name: String,
    /// The file, which may be mapped rather than read.
    pub data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Which font of a collection it is.
    pub index: u32,
    pub weight: u16,
    pub italic: bool,
}

/// Finds fonts of the system's. Looking takes a while, so it is asked and answers later.
pub trait SystemFonts {
    fn look_for(&mut self, wish: FontWish);

    /// What has been found since the last call, each with what it was looked for with:
    /// none where the system has no font for it.
    fn found(&mut self) -> Vec<(FontWish, Option<SystemFont>)>;
}

/// How words are to look that the system draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look<'a> {
    /// As [`FontWish::language`].
    pub language: &'a str,
    pub weight: u16,
    pub italic: bool,
    pub right_to_left: bool,
}

/// Draws words with the system's fonts, for a host that cannot give the fonts themselves.
pub trait DrawText {
    /// How wide the text is up to the end of each of its characters, with the marks on
    /// it: `ends` says where in bytes each ends. In ems.
    fn measure(&mut self, text: &str, ends: &[usize], look: &Look) -> Vec<f32>;

    /// Draws it with letters `em` pixels large, its left edge `x` pixels right of the pen,
    /// and grown outwards by `stroke` pixels where that is more than none.
    fn draw(
        &mut self,
        text: &str,
        look: &Look,
        em: f32,
        x: f32,
        stroke: (f32, StrokeJoin),
    ) -> GlyphImage;

    /// The bytes a word starts at in text of a script that puts no space between words.
    /// None where the host cannot tell.
    fn words(&mut self, text: &str) -> Option<Vec<usize>>;
}

/// What one font may be found for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Group {
    script: Option<Script>,
    language: Rc<str>,
    weight: u16,
    italic: bool,
}

/// What has been found for a group.
#[derive(Default)]
struct Found {
    /// Fonts, by their places in [`System::files`], the first found first.
    files: Vec<u16>,
    /// What is being looked for.
    asked: Option<String>,
    /// What no font of the system's has.
    missing: HashSet<String>,
}

pub(crate) struct SystemFile {
    name: String,
    pub font: Font,
    weight: u16,
    italic: bool,
    /// Whether it has every weight.
    varies: bool,
}

/// Text that the system draws as one.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Piece {
    text: Rc<str>,
    language: Rc<str>,
    right_to_left: bool,
}

/// What widths a piece has, by its number, its weight and whether it is italic.
type Widths = HashMap<(u16, u16, bool), Rc<[f32]>>;

/// The system's fonts, and what is known of them.
#[derive(Default)]
pub(crate) struct System {
    finds: Option<Box<dyn SystemFonts>>,
    draws: Option<Box<dyn DrawText>>,
    /// The language of the player's system.
    pub language: Rc<str>,
    pub files: Vec<SystemFile>,
    groups: HashMap<Group, Found>,
    pieces: Vec<Piece>,
    numbers: HashMap<Piece, u16>,
    widths: Widths,
}

/// What draws a character that the text's own font lacks.
#[derive(Clone, Copy, Debug)]
pub(crate) enum StandIn {
    Font(Choice, usize),
    /// It is being looked for: its room is kept, and nothing is drawn.
    Coming,
    /// The system draws it, with no font of ours.
    Drawn,
    /// Nothing has it.
    None,
}

impl Fonts {
    /// Has the characters no font of ours has drawn with the system's fonts. Text laid out
    /// before is to be laid out again.
    pub fn find_system_fonts_with(&mut self, by: Box<dyn SystemFonts>) {
        self.system.finds = Some(by);
        self.system.draws = None;
        self.changed();
    }

    /// Has the characters no font of ours has drawn by the system itself.
    pub fn draw_text_with(&mut self, by: Box<dyn DrawText>) {
        self.system.draws = Some(by);
        self.system.finds = None;
        self.changed();
    }

    /// Says which language the player's system is in, as `ja` or `zh-TW`: how characters
    /// are drawn that Chinese, Japanese and Korean share, where the words do not tell.
    pub fn set_language(&mut self, language: &str) {
        if *self.system.language != *language {
            self.system.language = language.into();
            self.changed();
        }
    }

    /// Takes the fonts the system has found.
    pub(crate) fn take_found(&mut self) {
        let Some(by) = &mut self.system.finds else {
            return;
        };
        for (wish, font) in by.found() {
            let group = Group {
                script: script_in(&wish.text),
                language: wish.language.as_str().into(),
                weight: wish.weight,
                italic: wish.italic,
            };
            let file = font.and_then(|font| self.system.take(font));
            let drawn = file.is_some_and(|file| {
                let choice = self.system.choice(file, wish.weight, wish.italic);
                let cut = self.cut(&choice);
                cut.is_some_and(|cut| self.at_mut(cut).draws(&wish.text))
            });
            let found = self.system.groups.entry(group).or_default();
            found.asked = None;
            match file.filter(|_| drawn) {
                Some(file) if !found.files.contains(&file) => found.files.push(file),
                Some(_) => {}
                None => {
                    found.missing.insert(wish.text);
                }
            }
            self.changed();
        }
    }

    /// What of the system's draws a character with the marks on it.
    pub(crate) fn of_system(
        &mut self,
        text: &str,
        language: &Rc<str>,
        weight: u16,
        italic: bool,
    ) -> StandIn {
        // What a character for private use looks like, only the font it was made for knows.
        let private = |c| matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}');
        if text.chars().all(private) {
            return StandIn::None;
        }
        if self.system.draws.is_some() {
            return StandIn::Drawn;
        }
        if self.system.finds.is_none() {
            return StandIn::None;
        }
        let weight = (weight.clamp(100, 900) + 50) / 100 * 100;
        let group = Group {
            script: script_in(text),
            language: Rc::clone(language),
            weight,
            italic,
        };
        let files = self.system.groups.entry(group.clone()).or_default();
        if files.missing.contains(text) {
            return StandIn::None;
        }
        for file in files.files.clone() {
            let choice = self.system.choice(file, weight, italic);
            if let Some(cut) = self.cut(&choice) {
                if self.at_mut(cut).draws(text) {
                    return StandIn::Font(choice, cut);
                }
            }
        }
        // One at a time for a group: what comes is likely to have the others too.
        let found = self.system.groups.entry(group).or_default();
        if let (None, Some(by)) = (&found.asked, &mut self.system.finds) {
            found.asked = Some(text.to_owned());
            by.look_for(FontWish {
                text: text.to_owned(),
                language: language.to_string(),
                weight,
                italic,
            });
        }
        StandIn::Coming
    }

    /// Notes text that the system draws as one. Gives its number, and how wide it is up to
    /// the end of each of its characters, in ems.
    pub(crate) fn piece(
        &mut self,
        text: &str,
        language: &Rc<str>,
        (weight, italic): (u16, bool),
        right_to_left: bool,
    ) -> Option<(u16, Rc<[f32]>)> {
        let by = self.system.draws.as_mut()?;
        let piece = Piece {
            text: text.into(),
            language: Rc::clone(language),
            right_to_left,
        };
        let number = match self.system.numbers.get(&piece) {
            Some(number) => *number,
            None => {
                let number = u16::try_from(self.system.pieces.len()).ok()?;
                self.system.pieces.push(piece.clone());
                self.system.numbers.insert(piece, number);
                number
            }
        };
        let widths = &mut self.system.widths;
        let widths = widths.entry((number, weight, italic)).or_insert_with(|| {
            let look = Look {
                language,
                weight,
                italic,
                right_to_left,
            };
            let ends: Vec<usize> = text
                .grapheme_indices(true)
                .map(|(at, character)| at + character.len())
                .collect();
            let mut widths = by.measure(text, &ends, &look);
            widths.resize(ends.len(), widths.last().copied().unwrap_or(0.0));
            // A letter may be narrower joined to the next than it is at the end: none ends
            // before the one in front of it, or after them all.
            let good = |width: f32| {
                if width.is_finite() {
                    width.max(0.0)
                } else {
                    0.0
                }
            };
            let all = good(widths.last().copied().unwrap_or(0.0));
            let mut before = 0.0f32;
            for width in &mut widths {
                before = before.max(good(*width)).min(all);
                *width = before;
            }
            widths.into()
        });
        Some((number, Rc::clone(widths)))
    }

    /// The picture of a piece the system draws.
    pub(crate) fn drawn(&mut self, key: &GlyphKey) -> GlyphImage {
        let (Some(by), Some(piece)) = (
            &mut self.system.draws,
            self.system.pieces.get(usize::from(key.glyph)),
        ) else {
            return GlyphImage::default();
        };
        let look = Look {
            language: &piece.language,
            weight: key.weight,
            italic: key.slant,
            right_to_left: piece.right_to_left,
        };
        let (em, x) = (key.em as f32 / 64.0, f32::from(key.step) / STEPS);
        let stroke = (f32::from(key.stroke) / 4.0, key.join);
        let image = by.draw(&piece.text, &look, em, x, stroke);
        if image.coverage.len() != image.width as usize * image.height as usize {
            return GlyphImage::default();
        }
        raster::blurred(image, key.blur)
    }
}

impl System {
    pub fn words(&mut self, text: &str) -> Option<Vec<usize>> {
        let starts = self.draws.as_mut()?.words(text)?;
        let good = |at: &usize| text.is_char_boundary(*at);
        let mut starts: Vec<usize> = starts.into_iter().filter(good).collect();
        starts.sort_unstable();
        Some(starts)
    }

    /// Keeps a font, if it is one that can be read.
    fn take(&mut self, given: SystemFont) -> Option<u16> {
        let known = self.files.iter().position(|file| file.name == given.name);
        if let Some(at) = known {
            return u16::try_from(at).ok();
        }
        let at = u16::try_from(self.files.len()).ok()?;
        let font = Font::new(given.data, given.index).filter(|font| font.num_glyphs() > 0)?;
        let varies = font.axes().iter().any(|axis| axis.tag() == "wght");
        self.files.push(SystemFile {
            name: given.name,
            font,
            weight: given.weight,
            italic: given.italic,
            varies,
        });
        Some(at)
    }

    fn choice(&self, file: u16, weight: u16, italic: bool) -> Choice {
        let known = &self.files[usize::from(file)];
        Choice {
            file: FontRef::System(file),
            weight,
            width: 100,
            slant: italic && !known.italic,
            bold: weight >= BOLD && !known.varies && known.weight < BOLD,
            line: None,
        }
    }
}

/// The height of a line of the system's letters, in ems.
pub(crate) fn line_of(text: &str) -> f32 {
    let han = |character: char| {
        is_of_han(character)
            || matches!(character, '\u{1100}'..='\u{11ff}' | '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7ff}')
    };
    if text.chars().next().is_some_and(han) {
        LINE_OF_HAN
    } else {
        LINE
    }
}

fn script_in(text: &str) -> Option<Script> {
    text.chars().find_map(script_of)
}

/// Whether Chinese, Japanese and Korean share a character, or may: an ideograph, or a mark
/// that goes with them.
fn is_of_han(character: char) -> bool {
    matches!(character, '\u{2e80}'..='\u{33ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe4f}' | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}')
}

/// The language a character is of by itself.
fn told_by(character: char) -> Option<&'static str> {
    match character {
        '\u{3041}'..='\u{30fa}'
        | '\u{30fd}'..='\u{30ff}'
        | '\u{31f0}'..='\u{31ff}'
        | '\u{ff66}'..='\u{ff9f}' => Some("ja"),
        '\u{1100}'..='\u{11ff}'
        | '\u{3131}'..='\u{318e}'
        | '\u{a960}'..='\u{a97f}'
        | '\u{ac00}'..='\u{d7ff}' => Some("ko"),
        '\u{3105}'..='\u{312f}' | '\u{31a0}'..='\u{31bf}' => Some("zh-Hant"),
        _ => None,
    }
}

/// The language a player's system is in, as one the shared characters are drawn for.
fn of_locale(locale: &str) -> Option<&'static str> {
    let locale = locale.to_ascii_lowercase().replace('_', "-");
    let mut parts = locale.split('-');
    match parts.next()? {
        "ja" => Some("ja"),
        "ko" => Some("ko"),
        "zh" | "yue" => {
            let parts: Vec<&str> = parts.collect();
            let has = |of: &[&str]| parts.iter().any(|part| of.contains(part));
            let older = has(&["hant"]) || (!has(&["hans"]) && has(&["tw", "hk", "mo"]));
            Some(if older { "zh-Hant" } else { "zh-Hans" })
        }
        _ => None,
    }
}

/// Tells which language each character of a text is in.
pub(crate) struct Tongue<'a> {
    pub text: &'a str,
    locale: Rc<str>,
    /// The line last asked about, the one language its letters tell, and whether they tell
    /// of several.
    line: std::ops::Range<usize>,
    told: Option<&'static str>,
    several: bool,
    /// Those handed out.
    known: Vec<Rc<str>>,
}

impl<'a> Tongue<'a> {
    pub fn new(text: &'a str, locale: &Rc<str>) -> Tongue<'a> {
        Tongue {
            text,
            locale: Rc::clone(locale),
            line: 0..0,
            told: None,
            several: false,
            known: Vec::new(),
        }
    }

    /// The language of what is at a byte of the text. For what Chinese, Japanese and Korean
    /// share it is that of the nearest kana, hangul or bopomofo on the line, then the
    /// system's, then Simplified Chinese.
    pub fn at(&mut self, at: usize) -> Rc<str> {
        let Some(character) = self.text[at..].chars().next() else {
            return Rc::clone(&self.locale);
        };
        let language = match told_by(character) {
            Some(language) => language,
            None if is_of_han(character) => self
                .near(at)
                .or_else(|| of_locale(&self.locale))
                .unwrap_or("zh-Hans"),
            None => return Rc::clone(&self.locale),
        };
        if let Some(known) = self.known.iter().find(|known| ***known == *language) {
            return Rc::clone(known);
        }
        self.known.push(language.into());
        Rc::from(language)
    }

    fn near(&mut self, at: usize) -> Option<&'static str> {
        if !self.line.contains(&at) {
            let start = self.text[..at].rfind('\n').map_or(0, |line| line + 1);
            let end = self.text[at..]
                .find('\n')
                .map_or(self.text.len(), |n| at + n);
            self.line = start..end;
            let mut told = self.text[start..end].chars().filter_map(told_by);
            self.told = told.next();
            self.several = told.any(|other| Some(other) != self.told);
        }
        if !self.several {
            return self.told;
        }
        let (before, after) = (
            &self.text[self.line.start..at],
            &self.text[at..self.line.end],
        );
        let found = |(away, character): (usize, char)| Some((away, told_by(character)?));
        let before = before.chars().rev().enumerate().find_map(found);
        let after = after.chars().enumerate().find_map(found);
        let nearest = match (before, after) {
            (Some(before), Some(after)) if before.0 + 1 > after.0 => Some(after),
            (before, after) => before.or(after),
        };
        nearest.map(|(_, language)| language)
    }
}

/// How much of a text that starts with a character none of our fonts has the system is to
/// draw as one: a whole word of a script whose letters join, and else a character with what
/// is written on it, below it or after a mark that kills its vowel.
pub(crate) fn piece_of(text: &str) -> usize {
    let script = script_in(text);
    let joined = text
        .chars()
        .find(|character| script_of(*character).is_some())
        .is_some_and(joins_up);
    let mut end = 0;
    let mut stacks = false;
    for character in text.graphemes(true) {
        let own = script_in(character);
        let clings = character.chars().next().is_some_and(clings);
        let goes_on = end == 0 || ((joined || stacks || clings) && own.is_some() && own == script);
        if !goes_on {
            break;
        }
        end += character.len();
        let mut letters = character
            .chars()
            .rev()
            .filter(|c| !matches!(c, '\u{200c}' | '\u{200d}'));
        stacks = letters.next().is_some_and(is_virama);
    }
    end
}

/// Whether the letters of a character's script are written joined.
fn joins_up(character: char) -> bool {
    matches!(character, '\u{600}'..='\u{8ff}' | '\u{1800}'..='\u{18af}' | '\u{fb50}'..='\u{fdff}'
        | '\u{fe70}'..='\u{fefc}' | '\u{10ac0}'..='\u{10aff}' | '\u{10d00}'..='\u{10d3f}'
        | '\u{1e900}'..='\u{1e95f}')
        && !matches!(character, '\u{780}'..='\u{7bf}')
}

/// Whether a vowel or a mark belongs to the letter before it, though Unicode counts it a
/// character by itself.
pub(crate) fn clings(character: char) -> bool {
    matches!(character, '\u{102b}' | '\u{102c}' | '\u{1038}' | '\u{1062}'..='\u{1064}'
        | '\u{1067}'..='\u{106d}' | '\u{1083}' | '\u{1087}'..='\u{108c}' | '\u{108f}'
        | '\u{109a}'..='\u{109c}' | '\u{1a61}' | '\u{1a63}' | '\u{1a64}' | '\u{aa7b}'
        | '\u{aa7d}' | '\u{11720}' | '\u{11721}')
}

/// Whether a mark stacks the next letter under this one.
pub(crate) fn is_virama(character: char) -> bool {
    matches!(
        character,
        '\u{94d}'
            | '\u{9cd}'
            | '\u{a4d}'
            | '\u{acd}'
            | '\u{b4d}'
            | '\u{c4d}'
            | '\u{ccd}'
            | '\u{d4d}'
            | '\u{dca}'
            | '\u{1039}'
            | '\u{17d2}'
            | '\u{1a60}'
            | '\u{1b44}'
            | '\u{a9c0}'
            | '\u{aaf6}'
            | '\u{11133}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tongues(text: &str, locale: &str) -> Vec<String> {
        let mut tongue = Tongue::new(text, &locale.into());
        text.char_indices()
            .map(|(at, _)| tongue.at(at).to_string())
            .collect()
    }

    #[test]
    fn shared_characters_are_of_the_language_beside_them_or_the_systems() {
        assert_eq!(tongues("直の", "zh-CN"), ["ja", "ja"]);
        assert_eq!(tongues("直한", "ja-JP"), ["ko", "ko"]);
        // Each goes by the nearest, and a line of its own by none.
        let near = tongues("直の 한直\n直", "en-us");
        assert_eq!([&*near[0], &*near[4], &*near[6]], ["ja", "ko", "zh-Hans"]);
        for (locale, language) in [
            ("zh-tw", "zh-Hant"),
            ("zh_HK", "zh-Hant"),
            ("zh-Hans-HK", "zh-Hans"),
            ("zh-cn", "zh-Hans"),
            ("ja", "ja"),
            ("ko-kr", "ko"),
            ("de", "zh-Hans"),
            ("", "zh-Hans"),
        ] {
            assert_eq!(tongues("直", locale), [language], "{locale}");
        }
        assert_eq!(tongues("ไ", "th-th"), ["th-th"]);
    }

    #[test]
    fn a_word_whose_letters_join_is_drawn_as_one_and_others_by_the_character() {
        for (text, piece) in [
            ("مرحبا بالعالم", "مرحبا"),
            ("می\u{200c}خواهم.", "می\u{200c}خواهم"),
            ("漢字", "漢"),
            ("ที่นี่", "ที่"),
            ("ក្រុម", "ក្រុ"),
            ("မြန္မာ", "မြ"),
            ("န္မာ", "န္မာ"),
            ("ಕ್ಷಮೆ", "ಕ್ಷ"),
            ("★★", "★"),
        ] {
            assert_eq!(&text[..piece_of(text)], piece);
        }
    }
}
