//! The fonts held: which have come, which are wanted, and the cuts made of them.

use std::collections::HashMap;
use std::rc::Rc;

use skrifa::Font;

use crate::families::{self, Choice, File, FONT_FILES};
use crate::raster::{self, GlyphImage, GlyphKey};
use crate::shape::Cut;

/// The fonts a game has been given, and what is worked out from them.
#[derive(Default)]
pub struct Fonts {
    files: HashMap<File, State>,
    wanted: Vec<File>,
    generation: u64,
    cuts: Vec<Cut>,
    by_choice: HashMap<(File, u16, u16), usize>,
}

enum State {
    /// Named by [`Fonts::take_wanted`], or about to be.
    Asked,
    Held(Font),
    /// Never to come.
    Refused,
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts::default()
    }

    /// Takes a font file's bytes, by the content id [`Fonts::take_wanted`] named it by.
    /// Text laid out before it came is to be laid out again.
    pub fn supply(&mut self, content_id: &str, bytes: Rc<[u8]>) -> Result<(), String> {
        let file = File::of_id(content_id)
            .ok_or_else(|| format!("{content_id} is not a font the engine knows"))?;
        let Some(font) = Font::new(bytes.to_vec(), 0).filter(|font| font.num_glyphs() > 0) else {
            self.refuse(content_id);
            return Err(format!("{content_id} is not a font file"));
        };
        self.files.insert(file, State::Held(font));
        self.changed();
        Ok(())
    }

    /// Notes that a font cannot be had: text in it is drawn with another held font.
    pub fn refuse(&mut self, content_id: &str) {
        if let Some(file) = File::of_id(content_id) {
            self.files.insert(file, State::Refused);
            self.changed();
        }
    }

    fn changed(&mut self) {
        self.cuts.clear();
        self.by_choice.clear();
        self.generation += 1;
    }

    /// The content ids of the font files that text laid out so far needed and that have
    /// not been supplied, each told once.
    pub fn take_wanted(&mut self) -> Vec<Rc<str>> {
        self.wanted
            .drain(..)
            .map(|file| Rc::from(file.info().id))
            .collect()
    }

    /// Rises with each font supplied or refused. A layout made at another generation is
    /// to be made again.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Draws a glyph of a layout, without colour. Nothing is kept: the caller keeps it.
    pub fn raster(&mut self, key: &GlyphKey) -> GlyphImage {
        let choice = Choice {
            file: key.file,
            weight: key.weight,
            width: key.width,
            slant: key.slant,
            line: None,
        };
        let Some(cut) = self.cut(&choice) else {
            return GlyphImage::default();
        };
        let cut = &self.cuts[cut];
        raster::draw(&cut.outline(key.glyph), cut.units(), key)
    }

    pub(crate) fn at(&self, cut: usize) -> &Cut {
        &self.cuts[cut]
    }

    pub(crate) fn at_mut(&mut self, cut: usize) -> &mut Cut {
        &mut self.cuts[cut]
    }

    /// The cut a choice asks for, if its file is held; if not, the file is wanted.
    fn cut(&mut self, choice: &Choice) -> Option<usize> {
        let key = (choice.file, choice.weight, choice.width);
        if let Some(at) = self.by_choice.get(&key) {
            return Some(*at);
        }
        let State::Held(font) = self.files.get(&choice.file)? else {
            return None;
        };
        self.cuts.push(Cut::new(font, choice));
        self.by_choice.insert(key, self.cuts.len() - 1);
        Some(self.cuts.len() - 1)
    }

    fn want(&mut self, file: File) {
        self.files.entry(file).or_insert_with(|| {
            self.wanted.push(file);
            State::Asked
        });
    }

    /// The cut that draws a face, and the choice it was made for. None while its file is
    /// on its way; a file that cannot be had is stood in for by one that is held.
    pub(crate) fn primary(
        &mut self,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> (Choice, Option<usize>) {
        let choice = families::choose(family, weight, italic);
        self.want(choice.file);
        if matches!(self.files.get(&choice.file), Some(State::Refused)) {
            let other = self.held().next();
            if let Some(file) = other {
                let choice = Choice {
                    file,
                    line: None,
                    ..choice
                };
                return (choice, self.cut(&choice));
            }
        }
        (choice, self.cut(&choice))
    }

    /// The files held: the ones with the most scripts first.
    fn held(&self) -> impl Iterator<Item = File> + '_ {
        let rest = File::ALL.iter().filter(|file| !SPARE.contains(file));
        SPARE
            .iter()
            .chain(rest)
            .copied()
            .filter(|file| matches!(self.files.get(file), Some(State::Held(_))))
    }

    /// A held font with a character the text's own font lacks. When none has it, the
    /// file that is likely to is wanted.
    pub(crate) fn stand_in(&mut self, character: char, choice: &Choice) -> Option<(Choice, usize)> {
        let held: Vec<File> = self.held().filter(|file| *file != choice.file).collect();
        for file in held {
            let other = Choice {
                file,
                line: None,
                ..*choice
            };
            if let Some(cut) = self.cut(&other) {
                if self.cuts[cut].has(character) {
                    return Some((other, cut));
                }
            }
        }
        match character {
            '\u{900}'..='\u{97f}' => self.want(File::Kalam),
            '\0'..='\u{2bff}' | '\u{fb00}'..='\u{fb4f}' => {
                SPARE.iter().for_each(|file| self.want(*file));
            }
            _ => {}
        }
        None
    }
}

/// The fonts looked in first for a character a text's own font lacks: Arimo has Greek,
/// Cyrillic and Hebrew.
const SPARE: [File; 1] = [File::Arimo];

const _: () = assert!(FONT_FILES.len() == File::ALL.len());
