//! Where words end in the scripts that put no space between them.

use std::collections::HashMap;
use std::rc::Rc;

use crate::system::System;

/// How many stretches of text are kept before all are let go.
const KEPT: usize = 1024;

/// Tells words apart, and keeps what it told.
#[derive(Default)]
pub(crate) struct Words {
    #[cfg(not(target_arch = "wasm32"))]
    by: Option<icu_segmenter::WordSegmenterBorrowed<'static>>,
    known: HashMap<Box<str>, Rc<[usize]>>,
}

impl Words {
    /// The bytes of a text that a word starts at, in the scripts that have no spaces, but
    /// for the first of each stretch of them. In order.
    pub fn starts(&mut self, text: &str, system: &mut System) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut from = None;
        let ends = text
            .char_indices()
            .chain(std::iter::once((text.len(), '\n')));
        for (at, character) in ends {
            match (from, is_unspaced(character)) {
                (None, true) => from = Some(at),
                (Some(start), false) => {
                    let within = self.within(&text[start..at], system);
                    starts.extend(within.iter().map(|word| start + word));
                    from = None;
                }
                _ => {}
            }
        }
        starts
    }

    fn within(&mut self, text: &str, system: &mut System) -> Rc<[usize]> {
        if let Some(known) = self.known.get(text) {
            return Rc::clone(known);
        }
        let starts = system.words(text).unwrap_or_else(|| self.tell(text));
        let inside = starts.into_iter().filter(|at| *at > 0 && *at < text.len());
        let starts: Rc<[usize]> = inside.collect();
        if self.known.len() >= KEPT {
            self.known.clear();
        }
        self.known.insert(text.into(), Rc::clone(&starts));
        starts
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn tell(&mut self, text: &str) -> Vec<usize> {
        let by = self
            .by
            .get_or_insert_with(|| icu_segmenter::WordSegmenter::new_lstm(Default::default()));
        by.segment_str(text).collect()
    }

    /// A browser tells words apart itself, so its page holds nothing that does.
    #[cfg(target_arch = "wasm32")]
    fn tell(&mut self, _: &str) -> Vec<usize> {
        Vec::new()
    }
}

/// Whether a character is of Thai, Lao, Burmese or Khmer.
pub(crate) fn is_unspaced(character: char) -> bool {
    matches!(character, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
        | '\u{19e0}'..='\u{19ff}' | '\u{a9e0}'..='\u{a9ff}' | '\u{aa60}'..='\u{aa7f}')
}
