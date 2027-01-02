//! The fonts held: which have come, which are wanted, and the cuts made of them.

use std::collections::HashMap;
use std::rc::Rc;

use harfrust::Feature;
use skrifa::Font;

use crate::emoji::{self, Emoji};
use crate::fallback::{self, Fallback};
use crate::families::{self, Choice, File, FontRef, FONT_FILES};
use crate::raster::{self, GlyphImage, GlyphKey};
use crate::shape::Cut;
use crate::system::{StandIn, System};
use crate::words::Words;

/// The fonts a game has been given, and what is worked out from them.
#[derive(Default)]
pub struct Fonts {
    files: HashMap<FontRef, State>,
    /// The game's own families, by the address text names each by.
    game: HashMap<Rc<str>, GameFamily>,
    /// The font files those name, by [`FontRef::Game`].
    game_files: Vec<Rc<str>>,
    wanted: Vec<Rc<str>>,
    generation: u64,
    /// Whether a host has ever asked what is wanted, and so brings the fonts.
    fed: bool,
    cuts: Vec<Cut>,
    by_choice: HashMap<(FontRef, u16, u16, usize), usize>,
    /// The lists of features asked for, and which of them, counted from 1, the text being
    /// laid out is shaped with: 0 for none.
    features: Vec<(Box<str>, Rc<[Feature]>)>,
    featured: usize,
    pub(crate) emoji: Emoji,
    pub(crate) system: System,
    pub(crate) words: Words,
    /// The game's own fonts for what others lack.
    fallback: Fallback,
}

/// What a font family has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FamilyInfo {
    /// It is one of the game's own, and has not come yet.
    Coming,
    Known {
        name: String,
        /// The weight of each face, and whether it is italic.
        faces: Vec<(u16, bool)>,
    },
    /// There is none at the address.
    Missing,
}

/// A font family of the game's own, by asset id.
enum GameFamily {
    Asked,
    /// Its faces: the weight, whether it is italic, and the font file.
    Faces(Vec<(u16, bool, u32)>),
    /// Never to come: text in it is drawn in the font an unknown family is.
    Refused,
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
        if content_id == fallback::LIST {
            let listed = fallback::read(&bytes, |id| self.game_file(id));
            self.fallback = Fallback::Listed(listed.unwrap_or_default());
            self.changed();
            return Ok(());
        }
        let is_family = self.game.contains_key(content_id);
        if let Some(faces) = is_family.then(|| families::game_family(&bytes)).flatten() {
            let faces = faces
                .into_iter()
                .map(|face| (face.weight, face.italic, self.game_file(&face.file)))
                .collect();
            self.game
                .insert(content_id.into(), GameFamily::Faces(faces));
            self.changed();
            return Ok(());
        }
        let file = match self.file_of(content_id) {
            Some(file) => file,
            // A font file given as a family is its one face.
            None if is_family => FontRef::Game(self.game_file(content_id)),
            None => return Err(format!("{content_id} is not a font the engine knows")),
        };
        let Some(font) = Font::new(bytes.to_vec(), 0).filter(|font| font.num_glyphs() > 0) else {
            self.refuse(content_id);
            return Err(format!("{content_id} is not a font file"));
        };
        if let (true, FontRef::Game(file)) = (is_family, file) {
            let one = vec![(400, false, file)];
            self.game.insert(content_id.into(), GameFamily::Faces(one));
        }
        let before = self.files.insert(file, State::Held(font));
        if matches!(before, Some(State::Held(_))) {
            self.forget();
        }
        self.changed();
        Ok(())
    }

    /// Notes that a font cannot be had: text in it is drawn with another held font.
    pub fn refuse(&mut self, content_id: &str) {
        let mut known = content_id == fallback::LIST;
        if known {
            self.fallback = Fallback::None;
        }
        if let Some(family) = self.game.get_mut(content_id) {
            *family = GameFamily::Refused;
            known = true;
        }
        if let Some(file) = self.file_of(content_id) {
            self.files.insert(file, State::Refused);
            self.forget();
            known = true;
        }
        if known {
            self.changed();
        }
    }

    fn file_of(&self, content_id: &str) -> Option<FontRef> {
        let game = || self.game_files.iter().position(|id| **id == *content_id);
        File::of_id(content_id)
            .map(FontRef::Ours)
            .or_else(|| Some(FontRef::Game(game()? as u32)))
    }

    /// The game's own font file of a reference, noted if it is new.
    fn game_file(&mut self, reference: &str) -> u32 {
        let known = self.game_files.iter().position(|id| **id == *reference);
        known.unwrap_or_else(|| {
            self.game_files.push(reference.into());
            self.game_files.len() - 1
        }) as u32
    }

    /// Has text laid out again.
    pub(crate) fn changed(&mut self) {
        self.generation += 1;
    }

    /// Forgets what was made of the files held, as one is another now.
    fn forget(&mut self) {
        self.cuts.clear();
        self.by_choice.clear();
    }

    /// Says what the game's pack has. If that is a [list](crate::FALLBACK_LIST) of fonts of
    /// its own for the characters others lack, it is asked for when one is first missing.
    pub fn expect_fallback(&mut self, has: impl FnOnce(&str) -> bool) {
        if matches!(self.fallback, Fallback::None) && has(fallback::LIST) {
            self.fallback = Fallback::Expected;
            self.changed();
        }
    }

    /// The content ids of the font files that text laid out so far needed and that have
    /// not been supplied, each told once.
    pub fn take_wanted(&mut self) -> Vec<Rc<str>> {
        self.fed = true;
        self.take_found();
        std::mem::take(&mut self.wanted)
    }

    /// Whether anything has ever asked which fonts are wanted. Where nothing has, as on a
    /// server, none will come.
    pub fn is_fed(&self) -> bool {
        self.fed
    }

    /// What the family at an address has, asking for it if it is one of the game's own.
    pub fn family_info(&mut self, address: &str) -> FamilyInfo {
        if !families::is_asset(address) {
            return match families::describe(address) {
                Some((name, faces)) => FamilyInfo::Known { name, faces },
                None => FamilyInfo::Missing,
            };
        }
        match self.game.get(address) {
            None => {
                self.game.insert(address.into(), GameFamily::Asked);
                self.wanted.push(address.into());
                FamilyInfo::Coming
            }
            Some(GameFamily::Asked) => FamilyInfo::Coming,
            Some(GameFamily::Refused) => FamilyInfo::Missing,
            Some(GameFamily::Faces(faces)) => FamilyInfo::Known {
                name: address.rsplit('/').next().unwrap_or(address).to_owned(),
                faces: faces.iter().map(|face| (face.0, face.1)).collect(),
            },
        }
    }

    /// Rises with each font supplied or refused. A layout made at another generation is
    /// to be made again.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Draws a glyph of a layout, without colour. Nothing is kept: the caller keeps it.
    pub fn raster(&mut self, key: &GlyphKey) -> GlyphImage {
        if key.file == FontRef::Drawn {
            return self.drawn(key);
        }
        let choice = Choice {
            file: key.file,
            weight: key.weight,
            width: key.width,
            slant: key.slant,
            bold: key.bold,
            line: None,
        };
        self.featured = 0;
        let Some(cut) = self.cut(&choice) else {
            return GlyphImage::default();
        };
        let cut = &self.cuts[cut];
        raster::draw(&cut.outline(key.glyph), cut.units(), key)
    }

    /// Shapes what is laid out from now on with a list of features. One that is wrong
    /// asks for none.
    pub(crate) fn feature(&mut self, list: &str) {
        self.featured = 0;
        if list.is_empty() {
            return;
        }
        let known = self.features.iter().position(|(known, _)| **known == *list);
        self.featured = match known {
            Some(at) => at + 1,
            None => match crate::features::parse(list) {
                Ok(features) if !features.is_empty() => {
                    self.features.push((list.into(), features.into()));
                    self.features.len()
                }
                _ => 0,
            },
        };
    }

    pub(crate) fn at(&self, cut: usize) -> &Cut {
        &self.cuts[cut]
    }

    pub(crate) fn at_mut(&mut self, cut: usize) -> &mut Cut {
        &mut self.cuts[cut]
    }

    /// The cut a choice asks for, if its file is held; if not, the file is wanted.
    pub(crate) fn cut(&mut self, choice: &Choice) -> Option<usize> {
        let key = (choice.file, choice.weight, choice.width, self.featured);
        if let Some(at) = self.by_choice.get(&key) {
            return Some(*at);
        }
        let font = match choice.file {
            FontRef::System(file) => &self.system.files.get(usize::from(file))?.font,
            file => match self.files.get(&file)? {
                State::Held(font) => font,
                _ => return None,
            },
        };
        let features = self
            .featured
            .checked_sub(1)
            .and_then(|at| self.features.get(at))
            .map(|(_, features)| Rc::clone(features));
        self.cuts
            .push(Cut::new(font, choice, features.unwrap_or_default()));
        self.by_choice.insert(key, self.cuts.len() - 1);
        Some(self.cuts.len() - 1)
    }

    fn want(&mut self, file: FontRef) {
        self.files.entry(file).or_insert_with(|| {
            self.wanted.push(match file {
                FontRef::Ours(file) => Rc::from(file.info().id),
                FontRef::Game(file) => Rc::clone(&self.game_files[file as usize]),
                FontRef::System(_) | FontRef::Drawn | FontRef::Emoji => return State::Refused,
            });
            State::Asked
        });
    }

    /// What draws a face of one of the game's own families, the nearest it has: `None`
    /// where the family, or the file, cannot be had, and an inner `None` while it is on
    /// its way.
    fn of_game(&mut self, family: &str, weight: u16, italic: bool) -> Option<Option<Choice>> {
        let Some(known) = self.game.get(family) else {
            self.game.insert(family.into(), GameFamily::Asked);
            self.wanted.push(family.into());
            return Some(None);
        };
        let faces = match known {
            GameFamily::Asked => return Some(None),
            GameFamily::Refused => return None,
            GameFamily::Faces(faces) => faces,
        };
        let has_style = faces.iter().any(|face| face.1 == italic);
        let (_, is_italic, file) = *faces
            .iter()
            .filter(|face| !has_style || face.1 == italic)
            .min_by_key(|face| face.0.abs_diff(weight))?;
        let choice = Choice {
            file: FontRef::Game(file),
            // Where the file has a weight axis, it is asked for the weight itself.
            weight,
            width: 100,
            slant: italic && !is_italic,
            bold: false,
            line: None,
        };
        self.want(choice.file);
        let refused = matches!(self.files.get(&choice.file), Some(State::Refused));
        (!refused).then_some(Some(choice))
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
        if families::is_asset(family) {
            match self.of_game(family, weight, italic) {
                Some(None) => return (choice, None),
                Some(Some(choice)) => return (choice, self.cut(&choice)),
                None => {}
            }
        }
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

    /// The engine's files held: the ones with the most scripts first.
    fn held(&self) -> impl Iterator<Item = FontRef> + '_ {
        let rest = File::ALL.iter().filter(|file| !SPARE.contains(file));
        SPARE
            .iter()
            .chain(rest)
            .map(|file| FontRef::Ours(*file))
            .filter(|file| matches!(self.files.get(file), Some(State::Held(_))))
    }

    /// What draws a character, with the marks on it, that the text's own font lacks: a font
    /// of the game's own for that, one of ours that is held, the one of ours that has it, and
    /// last the system's. A file that is likely to have it and is not held is wanted.
    pub(crate) fn stand_in(
        &mut self,
        text: &str,
        own: &Choice,
        (weight, italic): (u16, bool),
        language: &Rc<str>,
    ) -> StandIn {
        let Some(character) = text.chars().next() else {
            return StandIn::None;
        };
        if emoji::is_emoji(text) {
            return StandIn::None;
        }
        match self.of_fallback(text, character, weight, italic) {
            StandIn::None => {}
            found => return found,
        }
        if matches!(character, '\u{900}'..='\u{97f}') {
            // Ours for Devanagari is as written by hand, so the system's own goes before it.
            match self.of_system(text, language, weight, italic) {
                StandIn::None => {}
                found => return found,
            }
        }
        if fallback::is_of_ours(character) {
            let held: Vec<FontRef> = self.held().filter(|file| *file != own.file).collect();
            for file in held {
                let FontRef::Ours(file) = file else { continue };
                let other = families::stand_in(file, weight, italic);
                if let Some(cut) = self.cut(&other) {
                    if self.cuts[cut].draws(text) {
                        return StandIn::Font(other, cut);
                    }
                }
            }
            if let Some(file) = fallback::ours_for(character).map(FontRef::Ours) {
                if file != own.file {
                    self.want(file);
                    if matches!(self.files.get(&file), Some(State::Asked)) {
                        return StandIn::Coming;
                    }
                }
            }
        }
        self.of_system(text, language, weight, italic)
    }

    /// What of the game's own fonts for that draws a character others lack: the nearest
    /// weight of those that have it.
    fn of_fallback(&mut self, text: &str, character: char, weight: u16, italic: bool) -> StandIn {
        let listed = match &self.fallback {
            Fallback::None => return StandIn::None,
            Fallback::Asked => return StandIn::Coming,
            Fallback::Expected => {
                self.fallback = Fallback::Asked;
                self.wanted.push(fallback::LIST.into());
                return StandIn::Coming;
            }
            Fallback::Listed(listed) => listed,
        };
        let mut choices: Vec<Choice> = listed
            .iter()
            .filter(|font| font.has(character))
            .map(|font| font.choice(weight, italic))
            .collect();
        // The sort keeps the project's order among those that are as near.
        choices.sort_by_key(|choice| (choice.bold, choice.slant, choice.weight.abs_diff(weight)));
        for choice in choices {
            self.want(choice.file);
            match self.files.get(&choice.file) {
                Some(State::Asked) => return StandIn::Coming,
                Some(State::Held(_)) => {
                    if let Some(cut) = self.cut(&choice) {
                        if self.cuts[cut].draws(text) {
                            return StandIn::Font(choice, cut);
                        }
                    }
                }
                _ => {}
            }
        }
        StandIn::None
    }
}

/// The fonts looked in first for a character a text's own font lacks: Arimo has Greek,
/// Cyrillic and Hebrew.
const SPARE: [File; 1] = [File::Arimo];

const _: () = assert!(FONT_FILES.len() == File::ALL.len());
