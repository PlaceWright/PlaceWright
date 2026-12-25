//! Typing in a `TextBox`: the focus, the caret, the selection and the keys.

use std::ops::Range;
use std::rc::Rc;

use placewright_core::input::{InputEvent, Key};
use placewright_core::{DataModel, InstanceId, Value};
use unicode_segmentation::UnicodeSegmentation;

use crate::entry::{Edit, Entry};
use crate::input::{Carries, Fire, Target};
use crate::style::{Kind, Typing};
use crate::tree::{Where, Words};
use crate::{turn, Blocked, CaretLook, Gui};

/// Seconds the caret is lit, and then dark.
const BLINK: f32 = 0.5;

/// The text box being typed in. Offsets are in bytes of its text.
#[derive(Debug)]
pub(crate) struct Session {
    pub id: InstanceId,
    caret: usize,
    /// The other end of the selection, if anything is selected.
    anchor: Option<usize>,
    /// Seconds since the caret was last moved.
    since: f32,
    /// Whether the pointer is drawing a selection.
    selecting: bool,
    /// What `CursorPosition` and `SelectionStart` were last set to from here.
    told: (i64, i64),
    composed: Option<Composed>,
    /// Which session it is, and how many times a finger asked for the keyboard in it.
    session: u64,
    taps: u32,
}

/// What an input method is composing at the caret.
#[derive(Debug)]
struct Composed {
    text: String,
    clause: Option<(usize, usize)>,
    /// The box's text with it.
    whole: Rc<str>,
}

impl Session {
    /// The box's text with what is being composed in it, if anything is.
    pub fn whole(&self) -> Option<Rc<str>> {
        Some(self.composed.as_ref()?.whole.clone())
    }

    /// Where the caret is in what is shown, unless the input method hides it.
    fn shown_caret(&self) -> Option<usize> {
        match &self.composed {
            None => Some(self.caret),
            Some(composed) => Some(self.caret + composed.clause?.1),
        }
    }
}

/// A box that was left, and the text it is left with if something was being composed.
#[derive(Debug)]
pub(crate) struct Left {
    id: InstanceId,
    text: Option<Rc<str>>,
}

/// The keys held with one that is typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub control: bool,
}

fn before(text: &str, at: usize) -> usize {
    text[..at]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(at, _)| at)
}

fn after(text: &str, at: usize) -> usize {
    text[at..]
        .graphemes(true)
        .next()
        .map_or(at, |grapheme| at + grapheme.len())
}

/// The start of the word before a place.
fn word_before(text: &str, at: usize) -> usize {
    text[..at]
        .unicode_word_indices()
        .next_back()
        .map_or(0, |(at, _)| at)
}

/// The end of the word after a place.
fn word_after(text: &str, at: usize) -> usize {
    text[at..]
        .unicode_word_indices()
        .next()
        .map_or(text.len(), |(from, word)| at + from + word.len())
}

/// The nearest place a caret can stand at or before `at`.
fn settled(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn with(text: &str, range: Range<usize>, new: &str) -> String {
    format!("{}{new}{}", &text[..range.start], &text[range.end..])
}

/// Text from elsewhere as a box takes it: with one kind of line break, which a box of
/// one line has a space for, but for one at the very end.
fn fitted(new: &str, multi_line: bool) -> String {
    let new = new.replace("\r\n", "\n").replace('\r', "\n");
    let new = if multi_line {
        new
    } else {
        new.strip_suffix('\n').unwrap_or(&new).replace('\n', " ")
    };
    new.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

impl Gui {
    /// The text box being typed in: `UserInputService:GetFocusedTextBox`.
    pub fn focused(&self) -> Option<InstanceId> {
        self.typing.as_ref().map(|typing| typing.id)
    }

    fn typing_style(&self, id: InstanceId) -> Option<(usize, std::rc::Rc<str>, Typing)> {
        let index = self.tree.find(id)?;
        let text = self.tree.object(index)?.text.as_deref()?;
        Some((index, text.text.clone(), text.typing.clone()?))
    }

    /// Starts typing in a text box: `TextBox:CaptureFocus`.
    pub fn capture(&mut self, model: &mut DataModel, id: InstanceId) -> Vec<Fire> {
        let mut fires = Vec::new();
        self.follow(model);
        if self.focused() == Some(id) {
            return fires;
        }
        self.leave(false, &mut fires);
        let Some((index, text, typing)) = self.typing_style(id) else {
            return fires;
        };
        if typing.clears && !text.is_empty() {
            let _ = model.set(id, "Text", Value::string(""));
            self.follow(model);
        }
        let end = self.typing_style(id).map_or(0, |(_, text, _)| text.len());
        self.sessions += 1;
        self.typing = Some(Session {
            id,
            caret: end,
            anchor: None,
            since: 0.0,
            selecting: false,
            told: (0, 0),
            composed: None,
            session: self.sessions,
            taps: u32::from(self.by_finger),
        });
        self.typed(model, index);
        fires.push(Fire {
            target: id,
            signal: "Focused",
            carries: Carries::Nothing,
        });
        fires
    }

    /// Stops typing, and tells the box so at once: `TextBox:ReleaseFocus`.
    pub fn release_now(&mut self, model: &mut DataModel, entered: bool) -> Vec<Fire> {
        let fires = self.release(entered);
        self.tell_left(model);
        fires
    }

    /// Stops typing. The box has its `CursorPosition` of -1, and what was being composed,
    /// from the next time anything is asked of the interface.
    pub fn release(&mut self, entered: bool) -> Vec<Fire> {
        let mut fires = Vec::new();
        self.leave(entered, &mut fires);
        fires
    }

    pub(crate) fn leave(&mut self, entered: bool, fires: &mut Vec<Fire>) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        if let Some(index) = self.tree.find(typing.id) {
            let node = self.tree.get_mut(index);
            node.shift = 0.0;
            node.words = None;
            self.tree.disturb(index);
        }
        self.left.push(Left {
            id: typing.id,
            text: typing.whole(),
        });
        fires.push(Fire {
            target: typing.id,
            signal: "FocusLost",
            carries: Carries::Left { entered },
        });
    }

    /// Writes into the tree that boxes were left. What was being composed stays as text.
    pub(crate) fn tell_left(&mut self, model: &mut DataModel) {
        for left in std::mem::take(&mut self.left) {
            if let Some(text) = left.text {
                let _ = model.set(left.id, "Text", Value::String(text));
            }
            for name in ["CursorPosition", "SelectionStart"] {
                let _ = model.set(left.id, name, Value::Int(-1));
            }
        }
    }

    /// A finger asked for the keyboard of the box being typed in.
    pub(crate) fn tapped(&mut self) {
        if let Some(typing) = &mut self.typing {
            typing.taps += 1;
        }
    }

    /// Something about the session changed: the box is laid out and drawn again and
    /// scripts can read where the caret is.
    fn typed(&mut self, model: &mut DataModel, index: usize) {
        let Some(typing) = &mut self.typing else {
            return;
        };
        typing.since = 0.0;
        // Scripts count from 1, and -1 is for none.
        let caret = typing.caret as i64 + 1;
        let anchor = typing.anchor.map_or(-1, |anchor| anchor as i64 + 1);
        typing.told = (caret, anchor);
        let _ = model.set(typing.id, "CursorPosition", Value::Int(caret));
        let _ = model.set(typing.id, "SelectionStart", Value::Int(anchor));
        self.tree.get_mut(index).words = None;
        self.tree.disturb(index);
    }

    /// Takes in what scripts did to the text and the caret meanwhile.
    fn heed(&mut self, model: &DataModel, text: &str) {
        let Some(typing) = &mut self.typing else {
            return;
        };
        let read = |name| model.read(typing.id).whole(name, 0);
        let place = |n: i64| usize::try_from(n - 1).ok().map(|at| settled(text, at));
        let caret = read("CursorPosition");
        if caret != typing.told.0 {
            typing.caret = place(caret).unwrap_or(typing.caret);
        }
        let anchor = read("SelectionStart");
        if anchor != typing.told.1 {
            typing.anchor = place(anchor);
        }
        typing.caret = settled(text, typing.caret);
        typing.anchor = typing.anchor.map(|anchor| settled(text, anchor));
    }

    /// Shows at once what scripts did to the text and the caret of the box.
    pub(crate) fn heed_scripts(&mut self, model: &mut DataModel) {
        let Some((index, text, style)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return;
        };
        self.heed(model, &text);
        let Some(typing) = &mut self.typing else {
            return;
        };
        let mut changed = false;
        if let Some(composed) = &mut typing.composed {
            let whole = with(&text, typing.caret..typing.caret, &composed.text);
            changed = *composed.whole != *whole;
            composed.whole = whole.into();
        }
        if !style.editable {
            changed |= typing.composed.take().is_some();
        }
        let now = (
            typing.caret as i64 + 1,
            typing.anchor.map_or(-1, |anchor| anchor as i64 + 1),
        );
        let read = |name| model.read(typing.id).whole(name, 0);
        if changed || now != (read("CursorPosition"), read("SelectionStart")) || now != typing.told
        {
            self.typed(model, index);
        }
    }

    /// A press on a text box: typing starts, with the caret where the press is.
    pub(crate) fn press_box(
        &mut self,
        model: &mut DataModel,
        target: Target,
        shift: bool,
        fires: &mut Vec<Fire>,
    ) {
        let was = self.focused() == Some(target.id);
        self.finish(model);
        let found = self.capture(model, target.id);
        fires.extend(found);
        let Some(at) = self.offset_at(target.index, target.point) else {
            return;
        };
        if let Some(typing) = &mut self.typing {
            if shift && was {
                typing.anchor = typing.anchor.or(Some(typing.caret));
            } else {
                typing.anchor = None;
            }
            typing.caret = at;
            typing.selecting = true;
        }
        self.typed(model, target.index);
    }

    /// The place in a box's text nearest to a point of its layer.
    fn offset_at(&mut self, index: usize, point: [f32; 2]) -> Option<usize> {
        let node = self.tree.get(index);
        let (place, shift) = (node.place, node.shift);
        let edges = crate::solve::padding(&node.parts, place.size, place.scale);
        let inside = crate::solve::within(place.size, edges);
        let text = self.tree.object(index)?.text.as_deref()?;
        if text.text.is_empty() {
            return Some(0);
        }
        let mut solver = crate::solve::Solver {
            tree: &mut self.tree,
            fonts: &mut self.fonts,
            pages: &mut self.pages,
            focus: Some(index),
            composed: None,
            placed: Vec::new(),
        };
        let words = solver.words(index, inside, place.scale, false)?;
        let own = crate::turn(point, place.centre(), -place.rotation);
        Some(words.offset_at(
            own[0] - place.position[0] - edges[0] + shift,
            own[1] - place.position[1] - edges[1],
        ))
    }

    /// The pointer moved while it draws a selection.
    pub(crate) fn select_to(&mut self, model: &mut DataModel) {
        let Some(typing) = self.typing.as_ref().filter(|typing| typing.selecting) else {
            return;
        };
        let Some(index) = self.tree.find(typing.id) else {
            return;
        };
        let layer = self.tree.get(index).layer;
        let at = self
            .point_in(layer)
            .and_then(|point| self.offset_at(index, point));
        if let (Some(at), Some(typing)) = (at, &mut self.typing) {
            if at != typing.caret {
                typing.anchor = typing.anchor.or(Some(typing.caret));
                typing.caret = at;
                self.typed(model, index);
            }
        }
    }

    pub(crate) fn end_select(&mut self) {
        if let Some(typing) = &mut self.typing {
            typing.selecting = false;
        }
    }

    /// The selection, if anything is selected.
    fn selection(&self) -> Option<Range<usize>> {
        let typing = self.typing.as_ref()?;
        let anchor = typing.anchor.filter(|anchor| *anchor != typing.caret)?;
        Some(anchor.min(typing.caret)..anchor.max(typing.caret))
    }

    /// Puts `new` in place of a stretch of the box's text.
    fn replace(&mut self, model: &mut DataModel, range: Range<usize>, new: &str) {
        let Some((index, text, _)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return;
        };
        let changed = with(&text, range.clone(), new);
        if let Some(typing) = &mut self.typing {
            typing.caret = range.start + new.len();
            typing.anchor = None;
            let _ = model.set(typing.id, "Text", Value::string(changed));
        }
        self.follow(model);
        self.typed(model, index);
    }

    /// Puts text at the caret, in place of what is selected.
    fn insert(&mut self, model: &mut DataModel, new: &str) {
        let caret = self.typing.as_ref().map_or(0, |typing| typing.caret);
        let range = self.selection().unwrap_or(caret..caret);
        if !new.is_empty() || !range.is_empty() {
            self.replace(model, range, new);
        }
    }

    /// Makes the next edit the host handed over. Returns whether a text box took it.
    fn make_edit(&mut self, model: &mut DataModel) -> bool {
        let Some(edit) = self.edits.pop_front() else {
            return false;
        };
        let Some((index, text, style)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return false;
        };
        self.heed(model, &text);
        if !style.editable {
            return true;
        }
        match edit {
            Edit::Compose { text: new, clause } => {
                self.compose(model, index, &fitted(&new, false), clause);
            }
            Edit::Commit(new) => {
                self.compose(model, index, "", None);
                let new = fitted(&new, style.multi_line);
                if !new.is_empty() {
                    self.insert(model, &new);
                }
            }
            Edit::Paste(new) => {
                self.finish(model);
                let new = fitted(&new, style.multi_line);
                if !new.is_empty() {
                    self.insert(model, &new);
                }
            }
            Edit::Cut => {
                if let Some(range) = self.selection() {
                    self.replace(model, range, "");
                }
            }
        }
        true
    }

    /// Shows what an input method is composing, in place of what is selected.
    fn compose(
        &mut self,
        model: &mut DataModel,
        index: usize,
        new: &str,
        clause: Option<(usize, usize)>,
    ) {
        if new.is_empty() {
            let composed = self
                .typing
                .as_mut()
                .and_then(|typing| typing.composed.take());
            if composed.is_some() {
                self.typed(model, index);
            }
            return;
        }
        if self.selection().is_some() {
            self.insert(model, "");
        }
        let Some((_, text, _)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return;
        };
        if let Some(typing) = &mut self.typing {
            typing.anchor = None;
            typing.composed = Some(Composed {
                text: new.to_owned(),
                clause: clause.map(|(from, to)| {
                    let (from, to) = (settled(new, from), settled(new, to));
                    (from.min(to), from.max(to))
                }),
                whole: with(&text, typing.caret..typing.caret, new).into(),
            });
        }
        self.typed(model, index);
    }

    /// Takes what is being composed as text as it stands.
    fn finish(&mut self, model: &mut DataModel) {
        let Some(typing) = &mut self.typing else {
            return;
        };
        if let Some(composed) = typing.composed.take() {
            self.sessions += 1;
            typing.session = self.sessions;
            self.insert(model, &composed.text);
        }
    }

    /// Whether an input method is composing something in the box being typed in, so that
    /// the keys are its own.
    pub fn is_composing(&self) -> bool {
        let typing = self.typing.as_ref();
        typing.is_some_and(|typing| typing.composed.is_some())
    }

    /// The text that is selected in the box being typed in, for a host that copies it.
    pub fn selected(&self) -> Option<String> {
        let (_, text, _) = self.typing_style(self.focused()?)?;
        Some(text.get(self.selection()?)?.to_owned())
    }

    /// The text box being typed in, as the host is to serve it: whether to have an input
    /// method and an on-screen keyboard, of which kind, and where the caret is.
    pub fn entry(&self) -> Option<Entry> {
        let typing = self.typing.as_ref()?;
        let (index, _, style) = self.typing_style(typing.id)?;
        Some(Entry {
            id: typing.id,
            session: typing.session,
            taps: typing.taps,
            kind: style.kind,
            return_key: style.return_key,
            multi_line: style.multi_line,
            editable: style.editable,
            caret: self.caret_in_window(index, typing),
        })
    }

    fn caret_in_window(&self, index: usize, typing: &Session) -> Option<[f32; 4]> {
        let look = self.look(index)?;
        let words = self.tree.get(index).words.as_ref()?;
        let caret = words.layout.caret(shown_at(words, typing.shown_caret()?));
        let place = look.place;
        let within = |n: f32, axis: usize| {
            let from = place.position[axis];
            n.clamp(from, from + place.size[axis])
        };
        let x = within(look.words_box[0] + caret.x, 0);
        let y = look.words_box[1] + caret.y;
        let ends = [y, y + caret.height].map(|y| {
            let own = [x, within(y, 1)];
            self.window_pixel(
                self.tree.get(index).layer,
                turn(own, place.centre(), place.rotation),
            )
        });
        let [Some(top), Some(bottom)] = ends else {
            return None;
        };
        Some([
            top[0].min(bottom[0]),
            top[1].min(bottom[1]),
            CARET.max((bottom[0] - top[0]).abs()),
            CARET.max((bottom[1] - top[1]).abs()),
        ])
    }

    /// Where in the window a pixel of a layer is.
    fn window_pixel(&self, layer: usize, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
        match self.tree.layer(layer).place {
            Where::Screen { offset } => Some([x + offset[0], y + offset[1]]),
            Where::World {
                origin,
                right,
                down,
                ..
            } => self
                .view
                .pixel([0, 1, 2].map(|k| origin[k] + x * right[k] + y * down[k])),
            Where::Nowhere => None,
        }
    }

    /// What the text box is like that a press at a pixel of the window would type in, for
    /// a host that must bring its keyboard up before the press is delivered.
    pub fn box_at(&mut self, pixel: [f32; 2], blocked: Blocked) -> Option<Typing> {
        let (reached, _) = self.pressed_at(pixel, blocked);
        let (_, _, style) = self.typing_style(*reached.last()?)?;
        Some(style)
    }

    /// Text was typed. Returns whether a text box took it.
    pub fn type_text(&mut self, model: &mut DataModel, new: &str) -> bool {
        self.follow(model);
        if matches!(InputEvent::EDIT, InputEvent::Text(edit) if new.chars().eq([edit])) {
            return self.make_edit(model);
        }
        let Some((_, text, style)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return false;
        };
        self.heed(model, &text);
        let new: String = new
            .chars()
            .filter(|c| !c.is_control() || (*c == '\n' && style.multi_line))
            .collect();
        if style.editable && !new.is_empty() {
            self.finish(model);
            self.insert(model, &new);
        }
        true
    }

    /// A key went down, or repeats, while a text box is typed in. Returns what to fire.
    pub fn type_key(&mut self, model: &mut DataModel, key: Key, held: Held) -> Vec<Fire> {
        let mut fires = Vec::new();
        self.follow(model);
        let Some((index, text, style)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return fires;
        };
        self.heed(model, &text);
        // The keys are the input method's while it composes.
        let Some(typing) = self.typing.as_ref().filter(|_| !self.is_composing()) else {
            return fires;
        };
        let caret = typing.caret;
        let selected = self.selection();
        let to = match key {
            Key::Escape => {
                self.leave(false, &mut fires);
                self.tell_left(model);
                return fires;
            }
            Key::Return | Key::KeypadEnter => {
                if self.screen_keyboard {
                    fires.push(Fire {
                        target: typing.id,
                        signal: "ReturnPressedFromOnScreenKeyboard",
                        carries: Carries::Nothing,
                    });
                }
                if style.multi_line {
                    self.type_text(model, "\n");
                } else {
                    self.leave(true, &mut fires);
                    self.tell_left(model);
                }
                return fires;
            }
            Key::Backspace | Key::Delete => {
                if !style.editable {
                    return fires;
                }
                let range = selected.unwrap_or_else(|| match (key, held.control) {
                    (Key::Backspace, false) => before(&text, caret)..caret,
                    (Key::Backspace, true) => word_before(&text, caret)..caret,
                    (_, false) => caret..after(&text, caret),
                    (_, true) => caret..word_after(&text, caret),
                });
                if !range.is_empty() {
                    self.replace(model, range, "");
                }
                return fires;
            }
            Key::A if held.control => {
                if let Some(typing) = &mut self.typing {
                    typing.anchor = Some(0);
                    typing.caret = text.len();
                }
                self.typed(model, index);
                return fires;
            }
            Key::C | Key::X if held.control => {
                if let Some(range) = selected {
                    let Some(clipboard) = &mut self.clipboard else {
                        return fires;
                    };
                    clipboard.put(&text[range.clone()]);
                    if key == Key::X && style.editable {
                        self.replace(model, range, "");
                    }
                }
                return fires;
            }
            Key::V if held.control => {
                let pasted = self.clipboard.as_mut().and_then(|board| board.text());
                let new = fitted(&pasted.unwrap_or_default(), style.multi_line);
                if style.editable && !new.is_empty() {
                    self.insert(model, &new);
                }
                return fires;
            }
            Key::Left => match (&selected, held) {
                (Some(range), Held { shift: false, .. }) => range.start,
                (_, Held { control: true, .. }) => word_before(&text, caret),
                _ => before(&text, caret),
            },
            Key::Right => match (&selected, held) {
                (Some(range), Held { shift: false, .. }) => range.end,
                (_, Held { control: true, .. }) => word_after(&text, caret),
                _ => after(&text, caret),
            },
            Key::Home if held.control => 0,
            Key::End if held.control => text.len(),
            Key::Home | Key::End | Key::Up | Key::Down => self.along(index, key, caret, &text),
            _ => return fires,
        };
        if let Some(typing) = &mut self.typing {
            typing.anchor = if held.shift {
                typing.anchor.or(Some(caret))
            } else {
                None
            };
            typing.caret = to;
        }
        self.typed(model, index);
        fires
    }

    /// Where the keys that go by lines take the caret.
    fn along(&self, index: usize, key: Key, caret: usize, text: &str) -> usize {
        let Some(words) = &self.tree.get(index).words else {
            // Not laid out since it last changed: by the text's own lines.
            let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
            let end = text[caret..].find('\n').map_or(text.len(), |at| caret + at);
            return match key {
                Key::Home | Key::Up => start,
                _ => end,
            };
        };
        let at = words.layout.caret(caret);
        let middle = at.y + at.height / 2.0;
        let to = match key {
            Key::Home => [-1e6, middle],
            Key::End => [1e6, middle],
            Key::Up if middle - at.height < 0.0 && caret_line(&words.layout, caret) == 0 => {
                return 0
            }
            Key::Up => [at.x, middle - at.height],
            _ if caret_line(&words.layout, caret) + 1 >= words.layout.lines.len() => {
                return text.len()
            }
            _ => [at.x, middle + at.height],
        };
        words.layout.offset_at(to[0], to[1])
    }

    pub(crate) fn blink(&mut self, seconds: f32) {
        let Some(typing) = &mut self.typing else {
            return;
        };
        let lit = |since: f32| (since / BLINK) as i64 % 2 == 0;
        let before = lit(typing.since);
        typing.since += seconds;
        if lit(typing.since) != before {
            if let Some(index) = self.tree.find(typing.id) {
                self.tree.repaint(index);
            }
        }
    }

    /// Moves the words of a box that is typed in and wider than it so that the caret
    /// shows, and forgets a box that is gone.
    pub(crate) fn follow_caret(&mut self) {
        let Some(typing) = &self.typing else {
            return;
        };
        let Some(index) = self.tree.find(typing.id) else {
            self.typing = None;
            return;
        };
        let node = self.tree.get(index);
        let Some(words) = &node.words else {
            return;
        };
        let edges = crate::solve::padding(&node.parts, node.place.size, node.place.scale);
        let width = crate::solve::within(node.place.size, edges)[0];
        let mut shift = 0.0;
        if words.layout.size[0] > width && !words.placeholder {
            let caret = typing.shown_caret().unwrap_or(typing.caret);
            let caret = words.layout.caret(caret);
            let first = words
                .layout
                .lines
                .iter()
                .fold(f32::INFINITY, |l, line| l.min(line.x));
            let least = first;
            let most = first + words.layout.size[0] - width + CARET;
            shift = node
                .shift
                .clamp(
                    caret.x + CARET - width,
                    caret.x.max(caret.x + CARET - width),
                )
                .clamp(least.min(most), most.max(least));
        }
        if shift != node.shift {
            self.tree.get_mut(index).shift = shift;
            self.tree.repaint(index);
        }
    }

    pub(crate) fn caret_look(&self, index: usize) -> Option<CaretLook> {
        let node = self.tree.get(index);
        let typing = self.typing.as_ref().filter(|typing| typing.id == node.id)?;
        let object = self.tree.object(index)?;
        if object.kind != Kind::Box {
            return None;
        }
        let words = node.words.as_ref()?;
        let place = |at: usize| words.layout.caret(shown_at(words, at));
        let lit = (typing.since / BLINK) as i64 % 2 == 0;
        let at = typing.shown_caret().filter(|_| lit).map(place);
        let bar = at.map(|at| [at.x, at.y, at.x + CARET, at.y + at.height]);
        // Where a stretch of the text is, a box for each line.
        let stretch = |range: Range<usize>| {
            let mut found = Vec::new();
            for line in &words.layout.lines {
                let start = range.start.max(line.start);
                let end = range.end.min(line.end);
                if start < end {
                    let (from, to) = (place(start), place(end));
                    // The end of a line that was broken is also the next one's start.
                    let right = if to.y > from.y {
                        line.x + line.width
                    } else {
                        to.x
                    };
                    found.push([
                        from.x.min(right),
                        from.y,
                        from.x.max(right),
                        from.y + from.height,
                    ]);
                }
            }
            found
        };
        let selected = self.selection().filter(|_| !words.placeholder);
        let mut composed = Vec::new();
        if let Some(own) = &typing.composed {
            let from = typing.caret;
            let mut under = |range: Range<usize>, thick: f32| {
                let lines = stretch(range).into_iter();
                composed.extend(lines.map(|[l, _, r, b]| [l, b - thick, r, b]));
            };
            under(from..from + own.text.len(), CARET);
            if let Some((start, end)) = own.clause.filter(|(start, end)| start < end) {
                under(from + start..from + end, 2.0 * CARET);
            }
        }
        Some(CaretLook {
            bar,
            selected: selected.map(stretch).unwrap_or_default(),
            composed,
        })
    }
}

/// How wide the caret is, in pixels.
const CARET: f32 = 1.0;

/// A place in a box's text as one in the words it shows, which may be a placeholder.
fn shown_at(words: &Words, at: usize) -> usize {
    if words.placeholder {
        0
    } else {
        at.min(words.layout.content.len())
    }
}

/// Which line a place in the text is on.
fn caret_line(layout: &placewright_text::TextLayout, at: usize) -> usize {
    layout
        .lines
        .iter()
        .rposition(|line| line.start <= at)
        .unwrap_or(0)
}
