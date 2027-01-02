//! Which of our own fonts has a character that another lacks, and the fonts a game may bring
//! for that.

use std::ops::RangeInclusive;

use skrifa::Font;

use crate::families::{Choice, File, FontRef, BOLD};

/// The content id of the list of a game's own fonts for the characters others lack.
pub(crate) const LIST: &str = "placewright://fonts/fallback";

/// The first line of that list.
const HEADING: &str = "placewright-fallback-fonts 1";

/// The fonts a game has of its own for the characters others lack.
#[derive(Default)]
pub(crate) enum Fallback {
    #[default]
    None,
    /// There are some, and the list of them has not been asked for.
    Expected,
    Asked,
    Listed(Vec<Listed>),
}

/// One of them.
pub(crate) struct Listed {
    file: FontRef,
    /// None for a file with every weight.
    weight: Option<u16>,
    italic: bool,
    /// The characters it has, in order.
    has: Vec<RangeInclusive<u32>>,
}

impl Listed {
    pub fn has(&self, character: char) -> bool {
        let code = character as u32;
        let at = self.has.partition_point(|range| *range.end() < code);
        self.has.get(at).is_some_and(|range| range.contains(&code))
    }

    pub fn choice(&self, weight: u16, italic: bool) -> Choice {
        Choice {
            file: self.file,
            weight: self.weight.unwrap_or(weight),
            width: 100,
            slant: italic && !self.italic,
            bold: weight >= BOLD && self.weight.is_some_and(|own| own < BOLD),
            line: None,
        }
    }
}

/// The list of a game's own fonts for the characters others lack, as its pack holds it
/// under [`FALLBACK_LIST`](crate::FALLBACK_LIST): each font's content id and its file. An
/// error is the place of one that is no font.
pub fn fallback_list(fonts: &[(String, Vec<u8>)]) -> Result<String, usize> {
    let mut list = format!("{HEADING}\n");
    for (at, (id, bytes)) in fonts.iter().enumerate() {
        let font = Font::new(bytes.clone(), 0)
            .filter(|font| font.num_glyphs() > 0)
            .ok_or(at)?;
        let mut codes: Vec<u32> = font.charmap().unicodes().map(|(code, _)| code).collect();
        codes.sort_unstable();
        codes.dedup();
        let weight = match font.axes().iter().any(|axis| axis.tag() == "wght") {
            true => "every".to_owned(),
            false => (font.default_attributes().weight.value().round() as u16).to_string(),
        };
        let style = match font.default_attributes().style {
            skrifa::font::attribute::Style::Normal => "normal",
            _ => "italic",
        };
        list.push_str(&format!("font {weight} {style} {id}"));
        for run in codes.chunk_by(|a, b| a + 1 == *b) {
            list.push_str(&format!(" {:x}-{:x}", run[0], run[run.len() - 1]));
        }
        list.push('\n');
    }
    Ok(list)
}

/// Reads that list. `file` gives the font file of a content id.
pub(crate) fn read(bytes: &[u8], mut file: impl FnMut(&str) -> u32) -> Option<Vec<Listed>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let lines = text.strip_prefix(HEADING)?.lines();
    let read = lines.filter_map(|line| {
        let mut words = line.strip_prefix("font ")?.split(' ');
        let weight = words.next()?.parse().ok();
        let italic = words.next()? == "italic";
        let file = FontRef::Game(file(words.next()?));
        let code = |text: &str| u32::from_str_radix(text, 16).ok();
        let has = words
            .filter_map(|range| {
                let (from, to) = range.split_once('-')?;
                Some(code(from)?..=code(to)?)
            })
            .collect();
        Some(Listed {
            file,
            weight,
            italic,
            has,
        })
    });
    Some(read.collect())
}

/// Whether any font of ours may have a character: those of other scripts are not looked
/// through for it.
pub(crate) fn is_of_ours(character: char) -> bool {
    matches!(character, '\0'..='\u{5ff}' | '\u{900}'..='\u{97f}' | '\u{1ab0}'..='\u{1aff}'
        | '\u{1c80}'..='\u{2bff}' | '\u{2c60}'..='\u{2c7f}' | '\u{2de0}'..='\u{2e7f}'
        | '\u{a640}'..='\u{a69f}' | '\u{a700}'..='\u{a7ff}' | '\u{a8e0}'..='\u{a92f}'
        | '\u{ab30}'..='\u{ab6f}' | '\u{e000}'..='\u{f8ff}' | '\u{fb00}'..='\u{fb4f}'
        | '\u{fe20}'..='\u{fe2f}' | '\u{fff0}'..='\u{ffff}')
}

/// The font of ours that is fetched for a character: Kalam for Devanagari, and Arimo for
/// Greek, Cyrillic, Hebrew, the rest of Latin and the symbols it has.
pub(crate) fn ours_for(character: char) -> Option<File> {
    match character {
        '\u{904}' | '\u{90e}' | '\u{912}' | '\u{929}' | '\u{934}' | '\u{93a}' | '\u{93b}'
        | '\u{946}' | '\u{94a}' | '\u{95f}' => None,
        '\u{901}'..='\u{94d}' | '\u{950}' | '\u{958}'..='\u{970}' => Some(File::Kalam),
        ' '..='~'
        | '\u{a0}'..='\u{377}'
        | '\u{37a}'..='\u{37f}'
        | '\u{384}'..='\u{38a}'
        | '\u{38e}'..='\u{3a1}'
        | '\u{3a3}'..='\u{52f}'
        | '\u{591}'..='\u{5c7}'
        | '\u{5d0}'..='\u{5ea}'
        | '\u{5f0}'..='\u{5f4}'
        | '\u{1c80}'..='\u{1c88}'
        | '\u{1d00}'..='\u{1df5}'
        | '\u{1dfb}'..='\u{1f15}'
        | '\u{1f20}'..='\u{1f45}'
        | '\u{1f50}'..='\u{1f57}'
        | '\u{1f5f}'..='\u{1f7d}'
        | '\u{1f80}'..='\u{1fb4}'
        | '\u{1fb6}'..='\u{1fc4}'
        | '\u{1fc6}'..='\u{1fd3}'
        | '\u{1fd6}'..='\u{1fdb}'
        | '\u{1fdd}'..='\u{1fef}'
        | '\u{1ff6}'..='\u{1ffe}'
        | '\u{2000}'..='\u{2064}'
        | '\u{2074}'..='\u{208e}'
        | '\u{2090}'..='\u{209c}'
        | '\u{20a0}'..='\u{20be}'
        | '\u{2100}'..='\u{214f}'
        | '\u{2153}'
        | '\u{2154}'
        | '\u{215b}'..='\u{215e}'
        | '\u{2184}'
        | '\u{2190}'..='\u{2195}'
        | '\u{21a8}'
        | '\u{2202}'
        | '\u{2206}'
        | '\u{220f}'
        | '\u{2211}'
        | '\u{2212}'
        | '\u{2215}'
        | '\u{2219}'
        | '\u{221a}'
        | '\u{221e}'
        | '\u{221f}'
        | '\u{2229}'
        | '\u{222b}'
        | '\u{2248}'
        | '\u{2260}'
        | '\u{2261}'
        | '\u{2264}'
        | '\u{2265}'
        | '\u{2302}'
        | '\u{2310}'
        | '\u{2320}'
        | '\u{2321}'
        | '\u{2500}'
        | '\u{2502}'
        | '\u{250c}'
        | '\u{2510}'
        | '\u{2514}'
        | '\u{2518}'
        | '\u{251c}'
        | '\u{2524}'
        | '\u{252c}'
        | '\u{2534}'
        | '\u{253c}'
        | '\u{2550}'..='\u{256c}'
        | '\u{2580}'
        | '\u{2584}'
        | '\u{2588}'
        | '\u{258c}'
        | '\u{2590}'..='\u{2593}'
        | '\u{25a0}'
        | '\u{25a1}'
        | '\u{25aa}'..='\u{25ac}'
        | '\u{25b2}'
        | '\u{25ba}'
        | '\u{25bc}'
        | '\u{25c4}'
        | '\u{25ca}'..='\u{25cc}'
        | '\u{25cf}'
        | '\u{25d8}'
        | '\u{25d9}'
        | '\u{25e6}'
        | '\u{263a}'..='\u{263c}'
        | '\u{2640}'
        | '\u{2642}'
        | '\u{2660}'
        | '\u{2663}'
        | '\u{2665}'
        | '\u{2666}'
        | '\u{266a}'
        | '\u{266b}'
        | '\u{266f}'
        | '\u{2c60}'..='\u{2c7f}'
        | '\u{2de0}'..='\u{2e42}'
        | '\u{a640}'..='\u{a69f}'
        | '\u{a717}'..='\u{a7ae}'
        | '\u{a7b0}'..='\u{a7b7}'
        | '\u{a7f7}'..='\u{a7ff}'
        | '\u{ab30}'..='\u{ab65}'
        | '\u{fb01}'..='\u{fb04}'
        | '\u{fb1d}'..='\u{fb36}'
        | '\u{fb38}'..='\u{fb3c}'
        | '\u{fb3e}'
        | '\u{fb40}'
        | '\u{fb41}'
        | '\u{fb43}'
        | '\u{fb44}'
        | '\u{fb46}'..='\u{fb4f}'
        | '\u{fe20}'..='\u{fe2f}'
        | '\u{fffc}'
        | '\u{fffd}' => Some(File::Arimo),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
mod tests {
    use super::*;
    use crate::families::FONT_FILES;

    #[test]
    fn a_font_of_ours_has_every_character_it_is_fetched_for() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/");
        let charmap = |file: File| {
            let id = FONT_FILES[file as usize].id;
            let name = id.strip_prefix("placewright://fonts/").unwrap();
            let bytes = std::fs::read(format!("{folder}{name}")).unwrap();
            let font = Font::new(bytes, 0).unwrap();
            let codes: std::collections::HashSet<u32> =
                font.charmap().unicodes().map(|(code, _)| code).collect();
            codes
        };
        let (arimo, kalam) = (charmap(File::Arimo), charmap(File::Kalam));
        let mut lacking = Vec::new();
        for character in '\0'..='\u{ffff}' {
            let has = match ours_for(character) {
                Some(File::Kalam) => &kalam,
                Some(_) => &arimo,
                None => continue,
            };
            if !has.contains(&u32::from(character)) {
                lacking.push(format!("{:x}", u32::from(character)));
            }
        }
        assert!(lacking.is_empty(), "{lacking:?}");
    }
}
