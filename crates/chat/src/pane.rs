//! A list of messages and a bar to type in, as the chat's own window and each
//! `TextChannelWindow` have them.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use placewright_core::value::Font;
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::build::{colour, dress, pixels, place, put};

use crate::client::line_of;
use crate::shown::own_text;

/// How many messages a list holds. One more drops the first.
const MOST_LINES: usize = 200;
/// The space round what is in a list or a bar, in pixels.
pub const EDGE: f32 = 8.0;

/// What the player did to something shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    /// Left a text box, and whether by the return key.
    Left(bool),
    Pressed,
}

/// What was done, to what, until the next frame.
#[derive(Clone, Default)]
pub struct Doings(Rc<RefCell<Vec<(InstanceId, Did)>>>);

impl Doings {
    pub fn take(&self) -> Vec<(InstanceId, Did)> {
        self.0.take()
    }

    fn on(&self, model: &mut DataModel, id: InstanceId, signal: &str, did: fn(&[Value]) -> Did) {
        let all = self.clone();
        let hear = move |args: &[Value]| all.0.borrow_mut().push((id, did(args)));
        let _ = model.connect(id, Signal::named(signal), Rc::new(hear));
    }

    /// Hears a text box left.
    pub fn of_box(&self, model: &mut DataModel, id: InstanceId) {
        self.on(model, id, "FocusLost", |args| {
            Did::Left(matches!(args, [Value::Bool(true), ..]))
        });
    }

    pub fn of_button(&self, model: &mut DataModel, id: InstanceId) {
        self.on(model, id, "Activated", |_| Did::Pressed);
    }
}

/// How words look.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub font: Value,
    pub size: i64,
    pub color: Value,
    pub stroke: Value,
    pub stroke_transparency: f64,
}

impl Look {
    /// What a configuration says of them.
    pub fn of(model: &DataModel, config: Option<InstanceId>) -> Look {
        let mut look = Look {
            font: placewright_gui::build::face(500),
            size: 14,
            color: colour([255; 3]),
            stroke: colour([0; 3]),
            stroke_transparency: 0.5,
        };
        if let Some(config) = config {
            look.take(model, config, false);
        }
        look
    }

    /// Takes what an instance says of them, or only what a script set on it.
    fn take(&mut self, model: &DataModel, from: InstanceId, set: bool) {
        let get = |name: &str| {
            let has = !set || model.is_modified(from, name) == Ok(true);
            has.then(|| model.get(from, name).ok()).flatten()
        };
        if let Some(font @ Value::Font(_)) = get("FontFace") {
            self.font = font;
        }
        if let Some(color @ Value::Color3(_)) = get("TextColor3") {
            self.color = color;
        }
        if let Some(stroke @ Value::Color3(_)) = get("TextStrokeColor3") {
            self.stroke = stroke;
        }
        if get("TextSize").is_some() {
            self.size = model.read(from).whole("TextSize", self.size).clamp(1, 100);
        }
        if get("TextStrokeTransparency").is_some() {
            let old = self.stroke_transparency;
            self.stroke_transparency = model.read(from).wide_number("TextStrokeTransparency", old);
        }
    }

    /// The properties of a text of this look that is seen so much, from 0 to 1.
    pub fn properties(&self, seen: f32) -> [(&'static str, Value); 6] {
        let left = f64::from(seen);
        [
            ("FontFace", self.font.clone()),
            ("TextSize", Value::Int(self.size)),
            ("TextColor3", self.color.clone()),
            ("TextStrokeColor3", self.stroke.clone()),
            (
                "TextStrokeTransparency",
                Value::Number(1.0 - (1.0 - self.stroke_transparency) * left),
            ),
            ("TextTransparency", Value::Number(1.0 - left)),
        ]
    }

    /// Rich text that looks so within a text that looks another way.
    fn mark(&self, text: &str, within: &Look) -> String {
        let mut tags = String::new();
        let hex = |color: &Value| {
            let Value::Color3(rgb) = color else {
                return String::new();
            };
            let [r, g, b] = rgb.map(|n| (n * 255.0).round() as u8);
            format!("#{r:02X}{g:02X}{b:02X}")
        };
        if self.color != within.color {
            tags.push_str(&format!(" color=\"{}\"", hex(&self.color)));
        }
        if self.size != within.size {
            tags.push_str(&format!(" size=\"{}\"", self.size));
        }
        if let (Value::Font(Font { family, weight, .. }), true) =
            (&self.font, self.font != within.font)
        {
            tags.push_str(&format!(" family=\"{family}\" weight=\"{weight}\""));
        }
        let mut out = if tags.is_empty() {
            text.to_owned()
        } else {
            format!("<font{tags}>{text}</font>")
        };
        let strokes = |look: &Look| (look.stroke.clone(), look.stroke_transparency);
        if strokes(self) != strokes(within) {
            out = format!(
                "<stroke color=\"{}\" transparency=\"{}\">{out}</stroke>",
                hex(&self.stroke),
                self.stroke_transparency.clamp(0.0, 1.0)
            );
        }
        out
    }
}

/// One message shown.
struct Line {
    message: InstanceId,
    channel: Option<InstanceId>,
    label: InstanceId,
    /// Who said it, written over the rest where the two have gradients of their own.
    over: Option<InstanceId>,
    look: Look,
}

/// A list of messages.
pub struct Pane {
    pub list: InstanceId,
    lines: VecDeque<Line>,
    /// Whether it is at its foot and stays there as messages come.
    follows: bool,
    /// The canvas position it was last given.
    at: f32,
    dressed: Option<(Look, f32)>,
}

/// What `TextLabel` a message is in.
const LABEL: [(&str, Value); 4] = [
    ("BackgroundTransparency", Value::Number(1.0)),
    ("TextWrapped", Value::Bool(true)),
    ("RichText", Value::Bool(true)),
    ("BorderSizePixel", Value::Int(0)),
];

/// Copies the gradient that is in one instance into another, in place of what is there.
fn gradient(model: &mut DataModel, from: Option<InstanceId>, to: InstanceId) -> bool {
    if let Ok(Some(old)) = model.find_first_child_of_class(to, "UIGradient") {
        let _ = model.destroy(old);
    }
    let from = from.and_then(|from| model.find_first_child_of_class(from, "UIGradient").ok()?);
    let Some(copy) = from.and_then(|from| model.copy_alone(from).ok()) else {
        return false;
    };
    model.set_parent(copy, Some(to)).is_ok()
}

impl Pane {
    pub fn make(model: &mut DataModel, parent: InstanceId) -> Option<Pane> {
        let list = [
            ("BackgroundTransparency", Value::Number(1.0)),
            ("BorderSizePixel", Value::Int(0)),
            ("Size", place([1.0; 2], [0.0; 2])),
            ("CanvasSize", place([0.0; 2], [0.0; 2])),
            ("AutomaticCanvasSize", Value::enum_item("AutomaticSize", 2)),
            (
                "ScrollingDirection",
                Value::enum_item("ScrollingDirection", 2),
            ),
            ("ScrollBarThickness", Value::Int(4)),
            ("Selectable", Value::Bool(false)),
        ];
        let list = put(model, Some(parent), "ScrollingFrame", "Messages", &list)?;
        let column = [
            ("SortOrder", Value::enum_item("SortOrder", 2)),
            (
                "VerticalAlignment",
                Value::enum_item("VerticalAlignment", 2),
            ),
            ("Padding", pixels(4.0)),
        ];
        put(model, Some(list), "UIListLayout", "Column", &column)?;
        let edge = ["PaddingLeft", "PaddingRight", "PaddingTop", "PaddingBottom"]
            .map(|side| (side, pixels(EDGE)));
        put(model, Some(list), "UIPadding", "Edge", &edge)?;
        Some(Pane {
            list,
            lines: VecDeque::new(),
            follows: true,
            at: 0.0,
            dressed: None,
        })
    }

    /// Shows a message, or shows it again as it is now.
    pub fn write(&mut self, model: &mut DataModel, message: InstanceId, look: &Look, seen: f32) {
        let own = model.read(message).instance("ChatWindowMessageProperties");
        let mut text = look.clone();
        if let Some(own) = own {
            text.take(model, own, true);
        }
        let first = own.and_then(|own| model.read(own).instance("PrefixTextProperties"));
        let mut before = text.clone();
        if let Some(first) = first {
            before.take(model, first, true);
        }
        let (mut prefix, mut says) = line_of(model, message);
        if let Some(own) = own {
            says = own_text(model, own, "Text").unwrap_or(says);
            prefix = own_text(model, own, "PrefixText").unwrap_or(prefix);
        }
        let prefix = match &*prefix {
            "" => prefix,
            prefix => format!("{} ", before.mark(prefix, &text)),
        };

        let at = self.lines.iter().position(|line| line.message == message);
        let label = match at {
            Some(at) => self.lines[at].label,
            None => {
                let label = put(model, None, "TextLabel", "Message", &LABEL);
                let Some(label) = label else {
                    return;
                };
                let place = [
                    ("Size", place([1.0, 0.0], [0.0; 2])),
                    ("AutomaticSize", Value::enum_item("AutomaticSize", 2)),
                    ("TextXAlignment", Value::enum_item("TextXAlignment", 0)),
                    ("TextYAlignment", Value::enum_item("TextYAlignment", 0)),
                ];
                dress(model, label, &place);
                let _ = model.set_parent(label, Some(self.list));
                self.lines.push_back(Line {
                    message,
                    channel: model.read(message).instance("TextChannel"),
                    label,
                    over: None,
                    look: text.clone(),
                });
                label
            }
        };
        let at = at.unwrap_or(self.lines.len() - 1);
        gradient(model, own, label);
        // The two are written over each other, each with the other's words unseen.
        let apart = first.is_some_and(|first| {
            matches!(
                model.find_first_child_of_class(first, "UIGradient"),
                Ok(Some(_))
            )
        });
        let unseen = |text: &str| format!("<font transparency=\"1\">{text}</font>");
        let over = self.lines[at].over.take();
        if let Some(over) = over {
            let _ = model.destroy(over);
        }
        let words = if apart {
            let over = put(model, Some(label), "TextLabel", "Prefix", &LABEL);
            if let Some(over) = over {
                let words = format!("{prefix}{}", unseen(&says));
                let whole = [
                    ("Size", place([1.0; 2], [0.0; 2])),
                    ("TextXAlignment", Value::enum_item("TextXAlignment", 0)),
                    ("TextYAlignment", Value::enum_item("TextYAlignment", 0)),
                    ("Text", Value::string(words)),
                ];
                dress(model, over, &whole);
                dress(model, over, &text.properties(seen));
                gradient(model, first, over);
            }
            self.lines[at].over = over;
            format!("{}{says}", unseen(&prefix))
        } else {
            format!("{prefix}{says}")
        };
        dress(model, label, &text.properties(seen));
        dress(model, label, &[("Text", Value::string(words))]);
        self.lines[at].look = text;
        if self.lines.len() > MOST_LINES {
            if let Some(first) = self.lines.pop_front() {
                let _ = model.destroy(first.label);
            }
        }
    }

    pub fn clear(&mut self, model: &mut DataModel) {
        for line in self.lines.drain(..) {
            let _ = model.destroy(line.label);
        }
        self.follows = true;
    }

    /// Writes every message again if what they look like by default is another.
    pub fn dress(&mut self, model: &mut DataModel, look: &Look, seen: f32) {
        let now = (look.clone(), seen);
        if self.dressed.as_ref() == Some(&now) {
            return;
        }
        let same = self.dressed.as_ref().is_some_and(|(old, _)| old == look);
        self.dressed = Some(now);
        if same {
            for line in &self.lines {
                for label in [Some(line.label), line.over].into_iter().flatten() {
                    dress(model, label, &line.look.properties(seen)[4..]);
                }
            }
            return;
        }
        let all: Vec<InstanceId> = self.lines.iter().map(|line| line.message).collect();
        for message in all {
            self.write(model, message, look, seen);
        }
    }

    /// Shows only the messages of the channels `shows` says.
    pub fn only(&self, model: &mut DataModel, shows: &dyn Fn(Option<InstanceId>) -> bool) {
        for line in &self.lines {
            let visible = Value::Bool(shows(line.channel));
            dress(model, line.label, &[("Visible", visible)]);
        }
    }

    /// Keeps the list at its foot, unless the player scrolled up.
    pub fn follow(&mut self, model: &mut DataModel) {
        let read = model.read(self.list);
        let tall = |name| read.pair(name).map_or(0.0, |[_, y]| y);
        let last = (tall("AbsoluteCanvasSize") - tall("AbsoluteWindowSize")).max(0.0);
        let at = tall("CanvasPosition");
        if (at - self.at).abs() > 0.5 {
            self.follows = at >= last - 2.0;
        }
        if self.follows && (at - last).abs() > 0.5 {
            let _ = model.set(self.list, "CanvasPosition", Value::Vector2([0.0, last]));
        }
        let read = model.read(self.list).pair("CanvasPosition");
        self.at = read.map_or(0.0, |[_, y]| y);
    }
}

/// The bar the player types in.
pub struct Bar {
    pub frame: InstanceId,
    pub entry: InstanceId,
    pub send: InstanceId,
    /// Names who the player speaks to, but for everyone. A press goes back to everyone.
    pub whom: InstanceId,
}

/// How a bar looks.
pub struct BarLook {
    pub look: Look,
    pub placeholder: Value,
    pub hint: Value,
}

impl Bar {
    pub fn make(model: &mut DataModel, parent: InstanceId, doings: &Doings) -> Option<Bar> {
        let clear = ("BackgroundTransparency", Value::Number(1.0));
        let line = ("BorderSizePixel", Value::Int(0));
        let active = ("Active", Value::Bool(true));
        let frame = put(model, Some(parent), "Frame", "Bar", &[line.clone(), active])?;
        let button = [
            clear.clone(),
            line.clone(),
            ("AutoButtonColor", Value::Bool(false)),
            ("Selectable", Value::Bool(false)),
        ];
        let whom = put(model, Some(frame), "TextButton", "To", &button)?;
        let entry = [
            clear,
            line,
            ("ClearTextOnFocus", Value::Bool(false)),
            ("TextWrapped", Value::Bool(true)),
            ("TextXAlignment", Value::enum_item("TextXAlignment", 0)),
            ("Text", Value::string("")),
        ];
        let entry = put(model, Some(frame), "TextBox", "Entry", &entry)?;
        let send = put(model, Some(frame), "TextButton", "Send", &button)?;
        doings.of_box(model, entry);
        doings.of_button(model, send);
        doings.of_button(model, whom);
        Some(Bar {
            frame,
            entry,
            send,
            whom,
        })
    }

    /// Lays the bar out within its width, and gives how tall it is to be.
    pub fn dress(
        &self,
        model: &mut DataModel,
        how: &BarLook,
        whom: &str,
        writing: bool,
        seen: f32,
    ) -> f32 {
        const SEND: f32 = 40.0;
        let says = !text_in(model, self.entry).trim().is_empty();
        let words = how.look.properties(seen);
        dress(model, self.whom, &words);
        let name = [
            ("Text", Value::string(whom)),
            ("Visible", Value::Bool(!whom.is_empty())),
            ("AutomaticSize", Value::enum_item("AutomaticSize", 1)),
            ("Size", place([0.0, 1.0], [0.0; 2])),
            ("Position", place([0.0; 2], [EDGE, 0.0])),
        ];
        dress(model, self.whom, &name);
        let wide = model
            .read(self.whom)
            .pair("TextBounds")
            .filter(|_| !whom.is_empty());
        let left = wide.map_or(EDGE, |[wide, _]| EDGE * 2.0 + wide.ceil());
        // In full while it is written in.
        let seen = if writing || says { 1.0 } else { seen };
        dress(model, self.entry, &how.look.properties(seen));
        let entry = [
            ("PlaceholderText", how.hint.clone()),
            ("PlaceholderColor3", how.placeholder.clone()),
            ("Position", place([0.0; 2], [left, 0.0])),
            ("Size", place([1.0; 2], [-left - SEND, 0.0])),
        ];
        dress(model, self.entry, &entry);
        let send = [
            ("Text", Value::string("Send")),
            ("AnchorPoint", Value::Vector2([1.0, 0.0])),
            ("Position", place([1.0, 0.0], [-EDGE, 0.0])),
            ("Size", place([0.0, 1.0], [SEND - EDGE, 0.0])),
            ("Visible", Value::Bool(says)),
            ("FontFace", placewright_gui::build::face(700)),
            ("TextSize", Value::Int(14)),
            ("TextColor3", how.look.color.clone()),
        ];
        dress(model, self.send, &send);
        let tall = model.read(self.entry).pair("TextBounds");
        let line = how.look.size as f32 * 1.2;
        let tall = tall.map_or(line, |[_, tall]| tall).clamp(line, line * 5.0);
        (tall + 24.0).ceil()
    }
}

pub fn text_in(model: &DataModel, entry: InstanceId) -> String {
    crate::tree::text(model, entry, "Text")
}
