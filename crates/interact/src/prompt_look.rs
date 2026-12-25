//! The prompt a player sees when a `ProximityPrompt` has no look of its own: a dark card
//! with the button's picture and what it does. It looks as Studio's does, by observation,
//! and is made of real instances in the client's own `CoreGui`.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::NumberSequenceKeypoint;
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::build::{colour, dress, face, pixels, place, put};

use crate::prompt::{GAMEPAD, TOUCH};

/// The presses of the prompts' own buttons: which, and whether it went down.
#[derive(Clone, Default)]
pub struct Pressed(Rc<RefCell<Vec<(InstanceId, bool)>>>);

impl Pressed {
    pub fn take(&self) -> Vec<(InstanceId, bool)> {
        self.0.take()
    }
}

const TALL: f32 = 72.0;
const KEY: f32 = 48.0;

pub struct Look {
    top: InstanceId,
    parts: Option<Parts>,
}

struct Parts {
    card: InstanceId,
    action: InstanceId,
    object: InstanceId,
    key: InstanceId,
    ring: InstanceId,
    sweep: InstanceId,
    button: InstanceId,
}

/// What a key says on its cap.
fn cap(model: &DataModel, code: u32) -> String {
    match code {
        8 => "Back".to_owned(),
        9 => "Tab".to_owned(),
        13 => "Enter".to_owned(),
        27 => "Esc".to_owned(),
        32 => "Space".to_owned(),
        303 | 304 => "Shift".to_owned(),
        305 | 306 => "Ctrl".to_owned(),
        307 | 308 => "Alt".to_owned(),
        33..=126 => char::from(code as u8).to_uppercase().collect(),
        _ => name_of(model, code),
    }
}

fn name_of(model: &DataModel, code: u32) -> String {
    let item = model.class_db().enum_item("KeyCode", code);
    item.map_or(String::new(), |item| item.name.to_string())
}

fn enumerated(name: &str, value: u32) -> Value {
    Value::enum_item(name, value)
}

/// A layer that faces the player at what a prompt is in.
fn layer(model: &mut DataModel, prompt: InstanceId, size: [f32; 2]) -> Option<InstanceId> {
    let core = model.create_service("CoreGui").ok()?;
    let holder = model.parent(prompt).ok()?;
    let properties = [
        ("Adornee", Value::Instance(holder)),
        ("Size", place([0.0; 2], size)),
        ("AlwaysOnTop", Value::Bool(true)),
        ("LightInfluence", Value::Number(0.0)),
        ("ResetOnSpawn", Value::Bool(false)),
        ("Active", Value::Bool(true)),
    ];
    put(model, Some(core), "BillboardGui", "Prompt", &properties)
}

impl Look {
    pub fn make(
        model: &mut DataModel,
        prompt: InstanceId,
        kind: u32,
        pressed: &Pressed,
    ) -> Option<Look> {
        let top = layer(model, prompt, [420.0, 200.0])?;
        let clear = ("BackgroundTransparency", Value::Number(1.0));
        let line = ("BorderSizePixel", Value::Int(0));
        let white = colour([255; 3]);
        let card = [
            ("AnchorPoint", Value::Vector2([0.5; 2])),
            ("Position", place([0.5; 2], [0.0; 2])),
            ("Size", place([0.0; 2], [TALL, TALL])),
            ("AutomaticSize", enumerated("AutomaticSize", 1)),
            ("BackgroundColor3", colour([18, 18, 21])),
            ("BackgroundTransparency", Value::Number(0.2)),
            line.clone(),
        ];
        let card = put(model, Some(top), "Frame", "Card", &card)?;
        put(
            model,
            Some(card),
            "UICorner",
            "Corner",
            &[("CornerRadius", pixels(8.0))],
        )?;
        let row = [
            ("FillDirection", enumerated("FillDirection", 0)),
            ("VerticalAlignment", enumerated("VerticalAlignment", 0)),
            ("SortOrder", enumerated("SortOrder", 2)),
            ("Padding", pixels(12.0)),
        ];
        put(model, Some(card), "UIListLayout", "Row", &row)?;
        let edge = [
            ("PaddingLeft", pixels(12.0)),
            ("PaddingRight", pixels(12.0)),
        ];
        put(model, Some(card), "UIPadding", "Edge", &edge)?;

        // The button's picture, with the ring that fills as it is held.
        let square = ("Size", place([0.0; 2], [KEY, KEY]));
        let seat = put(
            model,
            Some(card),
            "Frame",
            "Input",
            &[square.clone(), clear.clone()],
        )?;
        let ring = [
            ("Size", place([1.0; 2], [-4.0, -4.0])),
            ("Position", place([0.0; 2], [2.0, 2.0])),
            clear.clone(),
            ("Visible", Value::Bool(false)),
        ];
        let ring = put(model, Some(seat), "Frame", "Hold", &ring)?;
        put(
            model,
            Some(ring),
            "UICorner",
            "Corner",
            &[("CornerRadius", pixels(KEY))],
        )?;
        let stroke = [("Color", white.clone()), ("Thickness", Value::Number(3.0))];
        let stroke = put(model, Some(ring), "UIStroke", "Ring", &stroke)?;
        let sweep = [
            ("Type", enumerated("GradientType", 2)),
            ("Rotation", Value::Number(-90.0)),
        ];
        let sweep = put(model, Some(stroke), "UIGradient", "Sweep", &sweep)?;
        let key = picture(model, seat, prompt, kind, &white)?;

        let words = [
            ("AutomaticSize", enumerated("AutomaticSize", 1)),
            ("Size", place([0.0, 1.0], [0.0; 2])),
            ("LayoutOrder", Value::Int(1)),
            clear.clone(),
        ];
        let words = put(model, Some(card), "Frame", "Words", &words)?;
        let column = [
            ("VerticalAlignment", enumerated("VerticalAlignment", 0)),
            ("SortOrder", enumerated("SortOrder", 2)),
        ];
        put(model, Some(words), "UIListLayout", "Column", &column)?;
        let mut label = |name: &str, size: i64, order: i64, tone: [u8; 3]| {
            let label = [
                ("AutomaticSize", enumerated("AutomaticSize", 1)),
                ("Size", place([0.0; 2], [0.0, size as f32 + 4.0])),
                ("FontFace", face(500)),
                ("TextSize", Value::Int(size)),
                ("TextColor3", colour(tone)),
                ("TextXAlignment", enumerated("TextXAlignment", 0)),
                ("LayoutOrder", Value::Int(order)),
                clear.clone(),
            ];
            put(model, Some(words), "TextLabel", name, &label)
        };
        let object = label("ObjectText", 14, 0, [178; 3])?;
        let action = label("ActionText", 19, 1, [255; 3])?;

        // Over all of it, and outside the row.
        let button = [
            ("Size", place([1.0; 2], [0.0; 2])),
            ("Text", Value::string("")),
            ("AutoButtonColor", Value::Bool(false)),
            ("Selectable", Value::Bool(false)),
            ("ZIndex", Value::Int(5)),
            clear,
        ];
        let button = put(model, Some(top), "TextButton", "Button", &button)?;
        for (signal, down) in [("MouseButton1Down", true), ("MouseButton1Up", false)] {
            let pressed = pressed.clone();
            let hear = move |_: &[Value]| pressed.0.borrow_mut().push((prompt, down));
            let _ = model.connect(button, Signal::named(signal), Rc::new(hear));
        }
        let parts = Parts {
            card,
            action,
            object,
            key,
            ring,
            sweep,
            button,
        };
        Some(Look {
            top,
            parts: Some(parts),
        })
    }
    /// The dot that hints at a prompt farther away.
    pub fn hint(model: &mut DataModel, prompt: InstanceId) -> Option<Look> {
        let top = layer(model, prompt, [24.0, 24.0])?;
        let dot = [
            ("AnchorPoint", Value::Vector2([0.5; 2])),
            ("Position", place([0.5; 2], [0.0; 2])),
            ("Size", place([0.0; 2], [12.0; 2])),
            ("BackgroundColor3", colour([255; 3])),
            ("BackgroundTransparency", Value::Number(0.2)),
            ("BorderSizePixel", Value::Int(0)),
        ];
        let dot = put(model, Some(top), "Frame", "Dot", &dot)?;
        put(
            model,
            Some(dot),
            "UICorner",
            "Corner",
            &[("CornerRadius", pixels(6.0))],
        )?;
        let edge = [
            ("Color", colour([18, 18, 21])),
            ("Thickness", Value::Number(2.0)),
        ];
        put(model, Some(dot), "UIStroke", "Edge", &edge)?;
        Some(Look { top, parts: None })
    }

    /// Brings it to what the prompt now says, and to how much of its hold is done.
    pub fn dress(
        &self,
        model: &mut DataModel,
        prompt: InstanceId,
        kind: u32,
        share: f32,
        held: bool,
    ) {
        let Some(parts) = &self.parts else {
            return;
        };
        let read = model.read(prompt);
        let text = |name| read.text(name).unwrap_or_else(|| "".into());
        let (action, object) = (text("ActionText"), text("ObjectText"));
        let table = Value::Instance(read.instance("RootLocalizationTable"));
        let localised = Value::Bool(read.flag("AutoLocalize", true));
        let offset = read.pair("UIOffset").unwrap_or_default();
        // Without a mouse to click it, a finger still may.
        let clickable = read.flag("ClickablePrompt", true) || kind == TOUCH;
        let long = read.number("HoldDuration", 0.0) > 0.0;
        let code = read.item("KeyboardKeyCode", 0);
        for (label, text) in [(parts.action, action), (parts.object, object)] {
            let shown = Value::Bool(!text.is_empty());
            let now = [
                ("Text", Value::String(text)),
                ("Visible", shown),
                ("AutoLocalize", localised.clone()),
                ("RootLocalizationTable", table.clone()),
            ];
            dress(model, label, &now);
        }
        if kind != TOUCH && kind != GAMEPAD {
            dress(
                model,
                parts.key,
                &[("Text", Value::string(cap(model, code)))],
            );
        }
        let middle = ("Position", place([0.5; 2], offset));
        dress(model, parts.card, std::slice::from_ref(&middle));
        let size = model
            .read(parts.card)
            .pair("AbsoluteSize")
            .unwrap_or_default();
        let button = [
            middle,
            ("AnchorPoint", Value::Vector2([0.5; 2])),
            ("Size", place([0.0; 2], size)),
            ("Visible", Value::Bool(clickable)),
        ];
        dress(model, parts.button, &button);
        dress(model, parts.ring, &[("Visible", Value::Bool(long && held))]);
        let _ = model.set(parts.sweep, "Transparency", swept(share));
    }

    pub fn remove(self, model: &mut DataModel) {
        let _ = model.destroy(self.top);
    }
}

/// Clear from a share of the way round on.
fn swept(share: f32) -> Value {
    let point = |time: f32, value: f32| NumberSequenceKeypoint {
        time,
        value,
        envelope: 0.0,
    };
    let share = share.clamp(0.001, 0.998);
    let points = [
        point(0.0, 0.0),
        point(share, 0.0),
        point(share + 0.001, 1.0),
        point(1.0, 1.0),
    ];
    Value::NumberSequence(Rc::new(points))
}

/// The picture of what is pressed: a key's cap, a gamepad's button, or a finger's tap.
/// Returns what holds a key's words, or the picture itself.
fn picture(
    model: &mut DataModel,
    seat: InstanceId,
    prompt: InstanceId,
    kind: u32,
    white: &Value,
) -> Option<InstanceId> {
    let middle = [
        ("AnchorPoint", Value::Vector2([0.5; 2])),
        ("Position", place([0.5; 2], [0.0; 2])),
        ("BackgroundTransparency", Value::Number(1.0)),
        ("BorderSizePixel", Value::Int(0)),
    ];
    let with = |more: &[(&'static str, Value)]| [&middle[..], more].concat();
    let line = [
        ("Color", white.clone()),
        ("Thickness", Value::Number(1.5)),
        ("ApplyStrokeMode", enumerated("ApplyStrokeMode", 1)),
    ];
    match kind {
        GAMEPAD => {
            let code = model.read(prompt).item("GamepadKeyCode", 0);
            let image = format!("placewright://keys/{}", name_of(model, code).to_lowercase());
            let image = [
                ("Size", place([0.0; 2], [32.0; 2])),
                ("Image", Value::string(image)),
            ];
            put(model, Some(seat), "ImageLabel", "Key", &with(&image))
        }
        TOUCH => {
            let round = |model: &mut DataModel, name, size: f32, filled: bool| {
                let clear = if filled { 0.0 } else { 1.0 };
                let mut properties = with(&[
                    ("Size", place([0.0; 2], [size; 2])),
                    ("BackgroundColor3", white.clone()),
                ]);
                properties.push(("BackgroundTransparency", Value::Number(clear)));
                let made = put(model, Some(seat), "Frame", name, &properties)?;
                put(
                    model,
                    Some(made),
                    "UICorner",
                    "Corner",
                    &[("CornerRadius", pixels(size))],
                )?;
                Some(made)
            };
            let ring = round(model, "Ring", 30.0, false)?;
            put(model, Some(ring), "UIStroke", "Line", &line)?;
            round(model, "Key", 14.0, true)
        }
        _ => {
            let code = model.read(prompt).item("KeyboardKeyCode", 0);
            let words = Value::string(cap(model, code));
            let key = with(&[
                ("AutomaticSize", enumerated("AutomaticSize", 1)),
                ("Size", place([0.0; 2], [30.0; 2])),
                ("Text", words),
                ("TextColor3", white.clone()),
                ("TextSize", Value::Int(14)),
                ("FontFace", face(700)),
            ]);
            let key = put(model, Some(seat), "TextLabel", "Key", &key)?;
            put(
                model,
                Some(key),
                "UICorner",
                "Corner",
                &[("CornerRadius", pixels(6.0))],
            )?;
            let edge = [("PaddingLeft", pixels(6.0)), ("PaddingRight", pixels(6.0))];
            put(model, Some(key), "UIPadding", "Edge", &edge)?;
            put(model, Some(key), "UIStroke", "Line", &line)?;
            Some(key)
        }
    }
}
