//! Typing in a `TextBox`: the focus, the caret, the selection and the keys.

use placewright_core::input::Key;
use placewright_core::{DataModel, InstanceId, Value};
use unicode_segmentation::UnicodeSegmentation;

use crate::input::{Carries, Fire, Target};
use crate::style::{Kind, Typing};
use crate::{CaretLook, Gui};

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
        if typing.clears && typing.editable && !text.is_empty() {
            let _ = model.set(id, "Text", Value::string(""));
            self.follow(model);
        }
        let end = self.typing_style(id).map_or(0, |(_, text, _)| text.len());
        self.typing = Some(Session {
            id,
            caret: end,
            anchor: None,
            since: 0.0,
            selecting: false,
            told: (0, 0),
        });
        self.typed(model, index);
        fires.push(Fire {
            target: id,
            signal: "Focused",
            carries: Carries::Nothing,
        });
        fires
    }

    /// Stops typing: `TextBox:ReleaseFocus`.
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
        fires.push(Fire {
            target: typing.id,
            signal: "FocusLost",
            carries: Carries::Left { entered },
        });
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
        let read = |name| match model.get(typing.id, name) {
            Ok(Value::Int(n)) => n,
            Ok(Value::Number(n)) => n as i64,
            _ => 0,
        };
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

    /// A press on a text box: typing starts, with the caret where the press is.
    pub(crate) fn press_box(
        &mut self,
        model: &mut DataModel,
        target: Target,
        shift: bool,
        fires: &mut Vec<Fire>,
    ) {
        let was = self.focused() == Some(target.id);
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
    pub(crate) fn select_to(&mut self) {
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
                typing.since = 0.0;
                self.tree.repaint(index);
            }
        }
    }

    pub(crate) fn end_select(&mut self) {
        if let Some(typing) = &mut self.typing {
            typing.selecting = false;
        }
    }

    /// The selection, if anything is selected.
    fn selection(&self) -> Option<std::ops::Range<usize>> {
        let typing = self.typing.as_ref()?;
        let anchor = typing.anchor.filter(|anchor| *anchor != typing.caret)?;
        Some(anchor.min(typing.caret)..anchor.max(typing.caret))
    }

    /// Puts `new` in place of a stretch of the box's text.
    fn replace(&mut self, model: &mut DataModel, range: std::ops::Range<usize>, new: &str) {
        let Some((index, text, _)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return;
        };
        let changed = format!("{}{new}{}", &text[..range.start], &text[range.end..]);
        if let Some(typing) = &mut self.typing {
            typing.caret = range.start + new.len();
            typing.anchor = None;
            let _ = model.set(typing.id, "Text", Value::string(changed));
        }
        self.follow(model);
        self.typed(model, index);
    }

    /// Text was typed. Returns whether a text box took it.
    pub fn type_text(&mut self, model: &mut DataModel, new: &str) -> bool {
        self.follow(model);
        let Some((_, text, style)) = self.focused().and_then(|id| self.typing_style(id)) else {
            return false;
        };
        self.heed(model, &text);
        let new: String = new
            .chars()
            .filter(|c| !c.is_control() || (*c == '\n' && style.multi_line))
            .collect();
        if style.editable && !new.is_empty() {
            let caret = self.typing.as_ref().map_or(0, |typing| typing.caret);
            let range = self.selection().unwrap_or(caret..caret);
            self.replace(model, range, &new);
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
        let Some(typing) = &self.typing else {
            return fires;
        };
        let caret = typing.caret;
        let selected = self.selection();
        let to = match key {
            Key::Escape => {
                self.leave(false, &mut fires);
                return fires;
            }
            Key::Return | Key::KeypadEnter => {
                if style.multi_line {
                    self.type_text(model, "\n");
                } else {
                    self.leave(true, &mut fires);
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
                    self.clipboard = text[range.clone()].to_owned();
                    if key == Key::X && style.editable {
                        self.replace(model, range, "");
                    }
                }
                return fires;
            }
            Key::V if held.control => {
                let new = self.clipboard.clone();
                self.type_text(model, &new);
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
            let caret = words.layout.caret(typing.caret);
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
        let place = |at: usize| {
            if words.placeholder {
                words.layout.caret(0)
            } else {
                words.layout.caret(at.min(words.layout.content.len()))
            }
        };
        let lit = (typing.since / BLINK) as i64 % 2 == 0;
        let at = place(typing.caret);
        let bar = lit.then_some([at.x, at.y, at.x + CARET, at.y + at.height]);
        let mut selected = Vec::new();
        if let Some(range) = self.selection().filter(|_| !words.placeholder) {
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
                    selected.push([
                        from.x.min(right),
                        from.y,
                        from.x.max(right),
                        from.y + from.height,
                    ]);
                }
            }
        }
        Some(CaretLook { bar, selected })
    }
}

/// How wide the caret is, in pixels.
const CARET: f32 = 1.0;

/// Which line a place in the text is on.
fn caret_line(layout: &placewright_text::TextLayout, at: usize) -> usize {
    layout
        .lines
        .iter()
        .rposition(|line| line.start <= at)
        .unwrap_or(0)
}
