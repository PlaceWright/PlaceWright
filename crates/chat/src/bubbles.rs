//! The bubbles over who speaks.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use placewright_core::value::vector::{length, sub};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::build::{colour, dress, face, pixels, place, put};
use placewright_gui::Camera;

use crate::shown::own_text;
use crate::tree::{config, is_older, local_player, player_with, text, user_of};
use crate::window::may_speak;

/// How wide a bubble may be, and how tall all of one speaker's are.
const WIDEST: f32 = 300.0;
const ROOM: [f32; 2] = [340.0, 600.0];
/// How far above a speaker the bubbles begin, in studs.
const ABOVE: f32 = 1.5;
/// How long a bubble takes to come and to go, in seconds.
const FADES: f32 = 0.25;
const TAIL: f32 = 12.0;

struct Bubble {
    message: InstanceId,
    frame: InstanceId,
    label: InstanceId,
    age: f32,
    /// What it is seen through when it is all there: its ground.
    ground: f64,
    tail: bool,
}

/// The bubbles of one speaker, the oldest first.
struct Speaker {
    layer: InstanceId,
    column: InstanceId,
    tail: InstanceId,
    /// The one bubble with dots that stands for all from afar.
    dots: InstanceId,
    adornee: InstanceId,
    bubbles: Vec<Bubble>,
}

#[derive(Default)]
pub struct Bubbles(BTreeMap<InstanceId, Speaker>);

fn item(name: &str, value: u32) -> Value {
    Value::enum_item(name, value)
}

/// What bubbles over something are fastened to: in a character, what the configuration
/// names.
fn adornee(model: &DataModel, over: InstanceId, named: &str) -> Option<InstanceId> {
    if model.read(over).is("BasePart") || model.read(over).is("Attachment") {
        return Some(over);
    }
    let all = model.descendants(over).ok()?;
    let part = |id: &InstanceId| {
        let read = model.read(*id);
        read.is("BasePart") || read.is("Attachment")
    };
    let is_named = |id: &InstanceId| part(id) && model.name(*id).is_ok_and(|own| &*own == named);
    let found = all.iter().copied().find(is_named);
    found
        .or_else(|| model.find_first_child(over, "HumanoidRootPart").ok()?)
        .or_else(|| all.into_iter().find(|id| model.read(*id).is("BasePart")))
}

/// How far the top of a speaker is above what its bubbles are fastened to.
fn height(model: &DataModel, over: InstanceId, adornee: InstanceId) -> f32 {
    let top_of = |part: InstanceId| {
        let read = model.read(part);
        let size = read.vector("Size").unwrap_or_default();
        read.cframe("CFrame")
            .map(|at| (at.position[1] + size[1] / 2.0, at.position[1]))
    };
    let holds = model.find_first_child(over, "Head").ok().flatten();
    let own = top_of(adornee);
    match (holds.and_then(top_of), own) {
        (Some((top, _)), Some((_, middle))) => (top - middle).max(0.0),
        (None, Some((top, middle))) => top - middle,
        _ => 0.0,
    }
}

/// Whether there are bubbles. A place of the older chat says so with
/// `Chat.BubbleChatEnabled`.
fn are_on(model: &DataModel, config: Option<InstanceId>) -> bool {
    let older = is_older(model) && {
        let chat = model.service("Chat");
        !chat.is_some_and(|chat| model.read(chat).flag("BubbleChatEnabled", false))
    };
    !older && config.is_some_and(|config| model.read(config).flag("Enabled", true))
}

impl Bubbles {
    /// Shows a message in a bubble, over a part or a character or over the character of
    /// who said it. One that has a bubble has it changed.
    pub fn add(
        &mut self,
        model: &mut DataModel,
        message: InstanceId,
        over: Option<InstanceId>,
        again: bool,
    ) {
        let config = config(model, "BubbleChatConfiguration");
        let on = are_on(model, config);
        let speaker = over.or_else(|| {
            let source = model.read(message).instance("TextSource")?;
            let player = player_with(model, user_of(model, source))?;
            model.read(player).instance("Character")
        });
        let Some(over) = speaker.filter(|over| on && may_speak(model, *over)) else {
            return;
        };
        let had = self.0.values().any(|speaker| {
            let mut all = speaker.bubbles.iter();
            all.any(|bubble| bubble.message == message)
        });
        // One that is gone by now does not come back.
        if again && !had {
            return;
        }
        let speaker = match self.0.entry(over) {
            Entry::Occupied(there) => there.into_mut(),
            Entry::Vacant(place) => match Speaker::make(model, over, config) {
                Some(made) => place.insert(made),
                None => return,
            },
        };
        speaker.write(model, message, config);
        let most = config.map_or(3.0, |config| model.read(config).number("MaxBubbles", 3.0));
        while speaker.bubbles.len() > most.max(1.0) as usize {
            let gone = speaker.bubbles.remove(0);
            let _ = model.destroy(gone.frame);
        }
    }

    pub fn frame(&mut self, model: &mut DataModel, camera: Option<Camera>, passed: f32) {
        if self.0.is_empty() {
            return;
        }
        let config = config(model, "BubbleChatConfiguration");
        let own = local_player(model).and_then(|own| model.read(own).instance("Character"));
        self.0.retain(|over, speaker| {
            let there = model.contains(*over) && model.contains(speaker.adornee);
            let shown = there && are_on(model, config);
            if !shown || !speaker.frame(model, config, camera, passed, Some(*over) == own) {
                let _ = model.destroy(speaker.layer);
                return false;
            }
            true
        });
    }
}

impl Speaker {
    fn make(
        model: &mut DataModel,
        over: InstanceId,
        config: Option<InstanceId>,
    ) -> Option<Speaker> {
        let named = config.map_or(String::new(), |config| text(model, config, "AdorneeName"));
        let adornee = adornee(model, over, &named)?;
        let up = height(model, over, adornee);
        let core = model.create_service("CoreGui").ok()?;
        let clear = ("BackgroundTransparency", Value::Number(1.0));
        let line = ("BorderSizePixel", Value::Int(0));
        let layer = [
            ("Adornee", Value::Instance(Some(adornee))),
            ("Size", place([0.0; 2], ROOM)),
            // Its foot is where it is fastened.
            ("SizeOffset", Value::Vector2([0.0, 0.5])),
            (
                "StudsOffsetWorldSpace",
                Value::Vector3([0.0, up + ABOVE, 0.0]),
            ),
            ("AlwaysOnTop", Value::Bool(true)),
            ("LightInfluence", Value::Number(0.0)),
            ("ResetOnSpawn", Value::Bool(false)),
            ("Active", Value::Bool(false)),
        ];
        let layer = put(model, Some(core), "BillboardGui", "Bubbles", &layer)?;
        let tail = [
            line.clone(),
            ("AnchorPoint", Value::Vector2([0.5; 2])),
            ("Size", place([0.0; 2], [TAIL; 2])),
            ("Position", place([0.5, 1.0], [0.0, -TAIL])),
            ("Rotation", Value::Number(45.0)),
        ];
        let tail = put(model, Some(layer), "Frame", "Tail", &tail)?;
        let column = [
            clear.clone(),
            line.clone(),
            ("Size", place([1.0; 2], [0.0, -TAIL])),
        ];
        let column = put(model, Some(layer), "Frame", "Column", &column)?;
        let stack = [
            ("SortOrder", item("SortOrder", 2)),
            ("VerticalAlignment", item("VerticalAlignment", 2)),
            ("HorizontalAlignment", item("HorizontalAlignment", 0)),
        ];
        put(model, Some(column), "UIListLayout", "Stack", &stack)?;
        let dots = [
            line,
            ("AnchorPoint", Value::Vector2([0.5, 1.0])),
            ("Position", place([0.5, 1.0], [0.0, -TAIL])),
            ("Size", place([0.0; 2], [44.0, 28.0])),
            ("Text", Value::string("...")),
            ("FontFace", face(700)),
            ("TextSize", Value::Int(20)),
            ("Visible", Value::Bool(false)),
        ];
        let dots = put(model, Some(layer), "TextLabel", "Dots", &dots)?;
        let corner = [("CornerRadius", pixels(12.0))];
        put(model, Some(dots), "UICorner", "Corner", &corner)?;
        Some(Speaker {
            layer,
            column,
            tail,
            dots,
            adornee,
            bubbles: Vec::new(),
        })
    }

    /// Puts a message in its bubble, a new one if it has none.
    fn write(&mut self, model: &mut DataModel, message: InstanceId, config: Option<InstanceId>) {
        let own = model.read(message).instance("BubbleChatMessageProperties");
        // What the message says of its bubble goes before what they all are.
        let get = |model: &DataModel, name: &str| {
            let set = own.filter(|own| model.is_modified(*own, name) == Ok(true));
            set.or(config).and_then(|from| model.get(from, name).ok())
        };
        let ground = match get(model, "BackgroundTransparency") {
            Some(Value::Number(clear)) => clear,
            _ => 0.1,
        };
        let tail = !matches!(get(model, "TailVisible"), Some(Value::Bool(false)));
        let fill = get(model, "BackgroundColor3").unwrap_or_else(|| colour([250; 3]));
        let ink = get(model, "TextColor3").unwrap_or_else(|| colour([57, 59, 61]));
        let font = get(model, "FontFace").unwrap_or_else(|| face(500));
        let size = match get(model, "TextSize") {
            Some(Value::Int(size)) => size.clamp(1, 100),
            _ => 16,
        };
        let says = own
            .and_then(|own| own_text(model, own, "Text"))
            .unwrap_or_else(|| text(model, message, "Text"));

        let at = self.bubbles.iter().position(|one| one.message == message);
        if let Some(at) = at {
            // Made again, for what is in it may be other things now.
            let label = self.bubbles[at].label;
            let _ = model.destroy(label);
        }
        let frame = match at {
            Some(at) => self.bubbles[at].frame,
            None => {
                let seat = [
                    ("BackgroundTransparency", Value::Number(1.0)),
                    ("BorderSizePixel", Value::Int(0)),
                    ("AutomaticSize", item("AutomaticSize", 3)),
                    ("Size", place([0.0; 2], [0.0; 2])),
                ];
                let made = put(model, Some(self.column), "Frame", "Bubble", &seat);
                let Some(made) = made else {
                    return;
                };
                made
            }
        };
        let label = [
            ("AutomaticSize", item("AutomaticSize", 3)),
            ("Size", place([0.0; 2], [0.0; 2])),
            ("BorderSizePixel", Value::Int(0)),
            ("BackgroundColor3", fill),
            ("BackgroundTransparency", Value::Number(ground)),
            ("RichText", Value::Bool(true)),
            ("TextWrapped", Value::Bool(true)),
            ("Text", Value::string(says)),
            ("TextColor3", ink),
            ("TextSize", Value::Int(size)),
            ("FontFace", font),
        ];
        let Some(label) = put(model, Some(frame), "TextLabel", "Text", &label) else {
            return;
        };
        let most = [("MaxSize", Value::Vector2([WIDEST, f32::INFINITY]))];
        put(model, Some(label), "UISizeConstraint", "Most", &most);
        // Those the place put in the configuration, or gave with the message.
        for class in ["UICorner", "UIPadding", "UIGradient", "ImageLabel"] {
            let of = |from: Option<InstanceId>| {
                let from = from?;
                model.find_first_child_of_class(from, class).ok()?
            };
            let given = of(own).or_else(|| of(config));
            if let Some(copy) = given.and_then(|given| model.copy_alone(given).ok()) {
                if class == "ImageLabel" {
                    let whole = [
                        ("Size", place([1.0; 2], [0.0; 2])),
                        ("Position", place([0.0; 2], [0.0; 2])),
                        ("BackgroundTransparency", Value::Number(1.0)),
                        ("ZIndex", Value::Int(0)),
                    ];
                    dress(model, copy, &whole);
                }
                let _ = model.set_parent(copy, Some(label));
                continue;
            }
            match class {
                "UICorner" => {
                    let corner = [("CornerRadius", pixels(12.0))];
                    put(model, Some(label), class, "Corner", &corner);
                }
                "UIPadding" => {
                    let edge = ["PaddingLeft", "PaddingRight", "PaddingTop", "PaddingBottom"]
                        .map(|side| (side, pixels(8.0)));
                    put(model, Some(label), class, "Edge", &edge);
                }
                _ => {}
            }
        }
        match at {
            Some(at) => {
                let bubble = &mut self.bubbles[at];
                (bubble.label, bubble.ground, bubble.tail) = (label, ground, tail);
            }
            None => self.bubbles.push(Bubble {
                message,
                frame,
                label,
                age: 0.0,
                ground,
                tail,
            }),
        }
    }

    /// One frame. Whether any bubble is left.
    fn frame(
        &mut self,
        model: &mut DataModel,
        config: Option<InstanceId>,
        camera: Option<Camera>,
        passed: f32,
        own: bool,
    ) -> bool {
        let number = |model: &DataModel, name: &str, otherwise: f32| {
            config.map_or(otherwise, |config| {
                model.read(config).number(name, otherwise)
            })
        };
        let lasts = number(model, "BubbleDuration", 15.0);
        self.bubbles.retain_mut(|bubble| {
            bubble.age += passed;
            if bubble.age >= lasts + FADES {
                let _ = model.destroy(bubble.frame);
                return false;
            }
            let seen = (bubble.age / FADES).min((lasts + FADES - bubble.age) / FADES);
            let seen = f64::from(seen.clamp(0.0, 1.0));
            let looks = [
                (
                    "BackgroundTransparency",
                    Value::Number(1.0 - (1.0 - bubble.ground) * seen),
                ),
                ("TextTransparency", Value::Number(1.0 - seen)),
            ];
            dress(model, bubble.label, &looks);
            true
        });
        let Some(last) = self.bubbles.last() else {
            return false;
        };
        let stack = model.find_first_child(self.column, "Stack").ok().flatten();
        let apart = number(model, "BubblesSpacing", 6.0);
        if let Some(stack) = stack {
            dress(model, stack, &[("Padding", pixels(apart))]);
        }

        // From afar one with dots stands for them all.
        let at = model.read(self.adornee).cframe("CFrame");
        let away = match (camera, at) {
            (Some(camera), Some(at)) => length(sub(camera.cframe.position, at.position)),
            _ => 0.0,
        };
        let small = away > number(model, "MinimizeDistance", 40.0);
        let read = model.read(last.label);
        let fill = read.value("BackgroundColor3").unwrap_or(Value::Nil);
        let clear = read.value("BackgroundTransparency").unwrap_or(Value::Nil);
        let ink = read.value("TextColor3").unwrap_or(Value::Nil);
        let tail = last.tail;
        dress(model, self.column, &[("Visible", Value::Bool(!small))]);
        let dots = [
            ("Visible", Value::Bool(small)),
            ("BackgroundColor3", fill.clone()),
            ("BackgroundTransparency", clear.clone()),
            ("TextColor3", ink),
        ];
        dress(model, self.dots, &dots);
        let looks = [
            ("Visible", Value::Bool(tail)),
            ("BackgroundColor3", fill),
            ("BackgroundTransparency", clear),
        ];
        dress(model, self.tail, &looks);

        let farthest = number(model, "MaxDistance", 100.0);
        let up = number(model, "VerticalStudsOffset", 0.0);
        let aside = config
            .filter(|_| own)
            .and_then(|config| model.read(config).vector("LocalPlayerStudsOffset"));
        let mut aside = aside.unwrap_or_default();
        aside[1] += up;
        let layer = [
            ("MaxDistance", Value::Number(f64::from(farthest))),
            ("StudsOffset", Value::Vector3(aside)),
        ];
        dress(model, self.layer, &layer);
        true
    }
}
