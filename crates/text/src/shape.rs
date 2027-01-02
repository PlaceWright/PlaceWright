//! A font at one weight and width: its measures, which characters it has, and text
//! shaped with it, kept.

use std::collections::HashMap;
use std::rc::Rc;

use harfrust::{unicode, Buffer, Feature, ShapeOptions, ShapePlan, ShapePlanKey, ShaperFont};
use skrifa::font::glyph::outline::PathElement;
use skrifa::{DrawMemory, Font, GlyphId, ScalerFont};

use crate::families::Choice;

/// How many shaped runs are kept before the ones not used of late are let go.
const KEPT: usize = 4096;

/// A line's measures, in ems. Positions are above the baseline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Measures {
    pub ascent: f32,
    /// Below the baseline, as a positive number, with the gap the font asks for between
    /// lines.
    pub descent: f32,
    /// The top of the line drawn under text, and its thickness.
    pub underline: (f32, f32),
    pub strikethrough: (f32, f32),
}

impl Measures {
    /// What a font that has not come is taken to have.
    pub const ESTIMATE: Measures = Measures {
        ascent: 0.95,
        descent: 0.25,
        underline: (-0.1, 0.05),
        strikethrough: (0.3, 0.05),
    };
}

/// A stretch of text shaped: its clusters in the order they are written.
#[derive(Debug, Default)]
pub(crate) struct Shaped {
    pub clusters: Vec<ShapedCluster>,
    pub glyphs: Vec<ShapedGlyph>,
}

/// The least text that is drawn as one: a character with its marks, or a ligature.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapedCluster {
    pub start: usize,
    pub end: usize,
    /// In ems.
    pub advance: f32,
    /// Its glyphs, from `first` to `last`, not included.
    pub first: usize,
    pub last: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapedGlyph {
    pub id: u16,
    /// From the cluster's left edge, in ems.
    pub x: f32,
    /// Above the baseline, in ems.
    pub y: f32,
    /// Whether it is an emoji, and not a glyph of the font.
    pub emoji: bool,
}

/// A font at one weight and width.
pub(crate) struct Cut {
    font: Font,
    scaler: ScalerFont,
    units: f32,
    pub measures: Measures,
    ascii: [bool; 128],
    plans: Vec<ShapePlan>,
    features: Rc<[Feature]>,
    /// Text shaped of late, and text shaped before that, each by direction and capitals.
    recent: [HashMap<Box<str>, Rc<Shaped>>; 4],
    old: [HashMap<Box<str>, Rc<Shaped>>; 4],
}

impl Cut {
    pub fn new(file: &Font, choice: &Choice, features: Rc<[Feature]>) -> Cut {
        let font = file
            .instance_builder()
            .variations([
                ("wght", f32::from(choice.weight)),
                ("wdth", f32::from(choice.width)),
            ])
            .build();
        let line = font.metrics().scaled_f32(1.0).h_line();
        let style = font.style_metrics().scaled_f32(1.0);
        let guess = Measures::ESTIMATE;
        let (ascent, descent) = line
            .map(|line| (line.ascender, line.line_gap.max(0.0) - line.descender))
            .filter(|(ascent, descent)| ascent + descent > 0.1)
            .unwrap_or((guess.ascent, guess.descent));
        let measures = Measures {
            ascent,
            descent,
            underline: style
                .underline()
                .map_or(guess.underline, |line| (line.position, line.thickness)),
            strikethrough: style
                .strike_through()
                .map_or(guess.strikethrough, |line| (line.position, line.thickness)),
        };
        let charmap = font.charmap();
        let ascii = std::array::from_fn(|code| charmap.map_unicode(code as u32).is_some());
        Cut {
            scaler: ScalerFont::unhinted(font.clone(), None),
            units: f32::from(font.units_per_em()),
            measures,
            ascii,
            plans: Vec::new(),
            features,
            recent: Default::default(),
            old: Default::default(),
            font,
        }
    }

    pub fn units(&self) -> f32 {
        self.units
    }

    pub fn has(&self, character: char) -> bool {
        match self.ascii.get(character as usize) {
            Some(has) => *has,
            None => self.font.charmap().map_unicode(character).is_some(),
        }
    }

    /// Whether it has all that a character with its marks is drawn with. A mark it lacks
    /// may be part of a letter it has.
    pub fn draws(&mut self, character: &str) -> bool {
        let mut each = character.chars();
        match (each.next(), each.next()) {
            (Some(one), None) => self.has(one),
            (Some(first), _) => {
                let all = character.chars().all(|c| self.has(c) || is_ignored(c));
                all || (self.has(first) && {
                    let shaped = self.shape(character, false, false);
                    shaped.glyphs.iter().all(|glyph| glyph.id != 0)
                })
            }
            _ => true,
        }
    }

    /// Shapes a stretch of text in one direction, as capitals if asked, or finds it as
    /// it was shaped before.
    pub fn shape(&mut self, text: &str, right_to_left: bool, capitals: bool) -> Rc<Shaped> {
        let slot = usize::from(right_to_left) * 2 + usize::from(capitals);
        if let Some(shaped) = self.recent[slot].get(text) {
            return Rc::clone(shaped);
        }
        let shaped = match self.old[slot].remove(text) {
            Some(shaped) => shaped,
            None => Rc::new(self.shape_new(text, right_to_left, capitals)),
        };
        if self.recent[slot].len() >= KEPT {
            self.old[slot] = std::mem::take(&mut self.recent[slot]);
        }
        self.recent[slot].insert(text.into(), Rc::clone(&shaped));
        shaped
    }

    fn shape_new(&mut self, text: &str, right_to_left: bool, capitals: bool) -> Shaped {
        let mut buffer = Buffer::new();
        let mut script = None;
        for (at, character) in text.char_indices() {
            let mut push = |character: char| {
                script = script.or_else(|| script_of(character));
                buffer.push(character as u32, at as u32);
            };
            if capitals {
                character.to_uppercase().for_each(&mut push);
            } else {
                push(character);
            }
        }
        let direction = if right_to_left {
            harfrust::Direction::RightToLeft
        } else {
            harfrust::Direction::LeftToRight
        };
        buffer.set_direction(direction);
        buffer.set_script(script);
        let features = &self.features;
        let key = ShapePlanKey::new(&self.font, script, direction).features(features);
        let plan = match self.plans.iter().position(|plan| key.matches(plan)) {
            Some(at) => at,
            None => {
                let plan = ShapePlan::new(&self.font, direction, script, None, features);
                self.plans.push(plan);
                self.plans.len() - 1
            }
        };
        let options = ShapeOptions::new()
            .plan(Some(&self.plans[plan]))
            .features(features);
        if harfrust::shape(&ShaperFont::new(&self.font), &mut buffer, options).is_err() {
            return estimate(text);
        }
        self.gather(text, &buffer, right_to_left)
    }

    /// The shaped glyphs by cluster, in the order the text is written.
    fn gather(&self, text: &str, buffer: &Buffer, right_to_left: bool) -> Shaped {
        let mut shaped = Shaped::default();
        let glyphs = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
        for (info, position) in glyphs {
            let start = info.cluster as usize;
            if shaped
                .clusters
                .last()
                .is_none_or(|last| last.start != start)
            {
                let first = shaped.glyphs.len();
                shaped.clusters.push(ShapedCluster {
                    start,
                    end: text.len(),
                    advance: 0.0,
                    first,
                    last: first,
                });
            }
            let Some(cluster) = shaped.clusters.last_mut() else {
                continue;
            };
            shaped.glyphs.push(ShapedGlyph {
                id: u16::try_from(info.glyph_id).unwrap_or(0),
                x: cluster.advance + position.x_offset as f32 / self.units,
                y: position.y_offset as f32 / self.units,
                emoji: false,
            });
            cluster.advance += position.x_advance as f32 / self.units;
            cluster.last += 1;
        }
        if right_to_left {
            shaped.clusters.reverse();
        }
        for at in 1..shaped.clusters.len() {
            shaped.clusters[at - 1].end = shaped.clusters[at].start;
        }
        shaped
    }

    /// A glyph's outline, in font units.
    pub fn outline(&self, glyph: u16) -> Vec<PathElement> {
        let mut path = Vec::new();
        if let Some(outline) = self.scaler.outline(GlyphId::new(u32::from(glyph))) {
            if outline.draw(DrawMemory::Scratch, &mut path).is_err() {
                path.clear();
            }
        }
        path
    }
}

/// Whether a character is never drawn: it only says how those about it are.
pub(crate) fn is_ignored(character: char) -> bool {
    matches!(character, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0000}'..='\u{e0fff}')
}

/// The script a character belongs to, if it is of one alone.
pub(crate) fn script_of(character: char) -> Option<harfrust::Script> {
    if character.is_ascii() {
        return character
            .is_ascii_alphabetic()
            .then_some(harfrust::Script::LATIN);
    }
    let script = unicode::script(character as u32);
    (script != harfrust::Script::COMMON && script != harfrust::Script::INHERITED).then_some(script)
}

/// Text as wide as it is likely to be, with no glyphs, for a font that has not come.
pub(crate) fn estimate(text: &str) -> Shaped {
    use unicode_segmentation::UnicodeSegmentation;
    let clusters = text
        .grapheme_indices(true)
        .map(|(start, grapheme)| ShapedCluster {
            start,
            end: start + grapheme.len(),
            advance: grapheme.chars().next().map_or(0.0, likely_advance),
            first: 0,
            last: 0,
        })
        .collect();
    Shaped {
        clusters,
        glyphs: Vec::new(),
    }
}

fn likely_advance(character: char) -> f32 {
    match character {
        ' ' | '.' | ',' | ':' | ';' | '!' | '\'' | '|' | 'i' | 'j' | 'l' | 'I' => 0.27,
        '(' | ')' | '[' | ']' | '-' | 'f' | 'r' | 't' | '"' => 0.36,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.88,
        'A'..='Z' => 0.68,
        '\u{2e80}'..='\u{ffff}' | '\u{1f000}'.. => 1.0,
        _ => 0.56,
    }
}
