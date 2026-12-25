//! What the page does for a text box that is typed in: the clipboard, by the page's own
//! events for copying, cutting and pasting, the input method, by its composition events,
//! and the on-screen keyboard. The page has an unseen box of its own with the focus while
//! the game's is typed in, since a browser has all of these for such a box alone.

use placewright_gui::{Edit, ReturnKey, TextKind, Typing};
use wasm_bindgen::prelude::*;

use crate::{page_display, BrowserClient};

/// What the page's box is to be like for one of the game's: the numbers of its
/// `TextInputType` and its `ReturnKeyType`, whether it has many lines, and whether the
/// player can change it.
fn numbers(kind: TextKind, key: ReturnKey, multi_line: bool, editable: bool) -> Vec<f64> {
    vec![
        f64::from(kind as u32),
        f64::from(key as u32),
        f64::from(u8::from(multi_line)),
        f64::from(u8::from(editable)),
    ]
}

/// How many bytes of `text` its first `units` are, as a page counts characters.
fn bytes(text: &str, units: usize) -> usize {
    let mut left = units;
    let first = text.chars().take_while(|letter| {
        let fits = left >= letter.len_utf16();
        left = left.saturating_sub(letter.len_utf16());
        fits
    });
    first.map(char::len_utf8).sum()
}

impl BrowserClient {
    /// Makes an edit of the text box that is typed in, in its turn among the keys.
    fn edit(&mut self, edit: Edit) {
        let Some(client) = &self.client else { return };
        if self.window.menu_open || !client.runtime.is_typing() {
            return;
        }
        let due = client.runtime.gui().hand(edit);
        self.push(due);
    }
}

#[wasm_bindgen]
impl BrowserClient {
    /// What the text box is like that a finger that taps there begins to type in, if it
    /// does, so that the page brings the keyboard up while it hears the tap: a browser
    /// allows it at no other time. See [`numbers`] for what it holds.
    pub fn text_box_at(&self, x: f32, y: f32) -> Option<Vec<f64>> {
        let runtime = &self.client.as_ref()?.runtime;
        let at = page_display().to_game([x, y]);
        if !runtime.text_box_at(at) {
            return None;
        }
        let style: Typing = runtime.gui().box_at(at, &|_, _| None)?;
        Some(numbers(
            style.kind,
            style.return_key,
            style.multi_line,
            style.editable,
        ))
    }

    /// Whether the player is typing in a text box, so the page keeps its own box focused.
    pub fn typing(&self) -> bool {
        let client = self.client.as_ref();
        client.is_some_and(|client| client.runtime.is_typing())
    }

    /// The text box that is typed in: what [`text_box_at`](Self::text_box_at) holds, the
    /// number of its session, which is another once what was being composed is over, and
    /// then, if the caret is to be seen, its corner and its size in the page's pixels.
    pub fn text_box(&self) -> Option<Vec<f64>> {
        let entry = self.client.as_ref()?.runtime.gui().entry()?;
        let mut told = numbers(
            entry.kind,
            entry.return_key,
            entry.multi_line,
            entry.editable,
        );
        told.push(entry.session as f64);
        // The interface's pixels are the page's.
        told.extend(entry.caret.into_iter().flatten().map(f64::from));
        Some(told)
    }

    /// The text that is selected in it, for the page to copy.
    pub fn copied(&self) -> Option<String> {
        self.client.as_ref()?.runtime.gui().selected()
    }

    /// The same, which is taken out of the box if it can be changed.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.copied()?;
        self.edit(Edit::Cut);
        Some(text)
    }

    pub fn paste(&mut self, text: String) {
        self.edit(Edit::Paste(text));
    }

    /// The input method is composing `text`, with its caret or the part it is choosing
    /// from `start` to `end`, counted as a page counts characters.
    pub fn compose(&mut self, text: String, start: usize, end: usize) {
        let clause = Some((bytes(&text, start), bytes(&text, end)));
        self.edit(Edit::Compose { text, clause });
    }

    /// The input method is done and made `text`, or nothing if it was called off.
    pub fn commit(&mut self, text: String) {
        self.edit(Edit::Commit(text));
    }
}
