//! The subscriptions the player has in this game, in a panel the host's menu opens: what each
//! costs, when it renews or ends, and a button to cancel it. It is shown on real instances in
//! the client's own `CoreGui`, so every host has it. The server says what is in it, and
//! cancelling is a prompt as a script opens it; see `.claude/docs/design/subscriptions.md`.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::build::palette::{LIGHT, PANEL, PART, QUIET};
use placewright_gui::build::{colour, dress, face, place, put, round};
use placewright_gui::INSET;
use placewright_script::{OwnSubscription, OwnSubscriptions};

use crate::Client;

/// The size of the panel but for its list, and the space at its edge, in pixels.
const WIDE: f32 = 520.0;
const TITLE: f32 = 60.0;
const DONE: f32 = 44.0;
const EDGE: f32 = 20.0;
/// How high one of the list is, and how many are seen at once; the list scrolls past that.
const ROW: f32 = 92.0;
const SEEN: usize = 3;
const CANCEL: f32 = 100.0;

#[derive(Clone, Copy, Debug)]
enum Press {
    Cancel(i64),
    Close,
}

#[derive(Default)]
pub(crate) struct Subscribed {
    is_open: bool,
    panel: Option<Panel>,
}

/// The panel, made again for each list it shows.
struct Panel {
    says: OwnSubscriptions,
    top: InstanceId,
    scale: InstanceId,
    high: f32,
    pressed: Rc<RefCell<Vec<Press>>>,
}

fn words(text: &str, size: f64, weight: u16, tint: [u8; 3]) -> Vec<(&'static str, Value)> {
    vec![
        ("BackgroundTransparency", Value::Number(1.0)),
        ("BorderSizePixel", Value::Int(0)),
        ("Text", Value::string(text)),
        ("TextSize", Value::Number(size)),
        ("TextColor3", colour(tint)),
        ("FontFace", face(weight)),
        ("TextWrapped", Value::Bool(true)),
    ]
}

impl Panel {
    fn open(model: &mut DataModel, says: OwnSubscriptions) -> Option<Panel> {
        let core = model.create_service("CoreGui").ok()?;
        let item = Value::enum_item;
        let (list, message): (&[OwnSubscription], _) = match &says {
            OwnSubscriptions::Unknown => (&[], "One moment..."),
            OwnSubscriptions::Failed => (
                &[],
                "Your subscriptions cannot be read now. Try again later.",
            ),
            OwnSubscriptions::Known(list) if list.is_empty() => {
                (&[], "You have no subscriptions in this game.")
            }
            OwnSubscriptions::Known(list) => (list, ""),
        };
        let tall = ROW * list.len().clamp(1, SEEN) as f32;
        let high = TITLE + tall + DONE + EDGE * 2.0;
        let layer = [
            ("ResetOnSpawn", Value::Bool(false)),
            ("DisplayOrder", Value::Int(29)),
            ("ZIndexBehavior", item("ZIndexBehavior", 1)),
        ];
        let top = put(model, Some(core), "ScreenGui", "Subscriptions", &layer)?;
        let ground = [
            ("AnchorPoint", Value::Vector2([0.5; 2])),
            ("Position", place([0.5; 2], [0.0; 2])),
            ("Size", place([0.0; 2], [WIDE, high])),
            ("BackgroundColor3", colour(PANEL)),
            ("BorderSizePixel", Value::Int(0)),
            ("Active", Value::Bool(true)),
        ];
        let ground = put(model, Some(top), "Frame", "Panel", &ground)?;
        round(model, ground, 10.0);
        let scale = put(model, Some(ground), "UIScale", "Fits", &[])?;
        let left = item("TextXAlignment", 0);
        let mut title = words("Your subscriptions", 20.0, 700, LIGHT);
        title.extend([
            ("Position", place([0.0; 2], [EDGE, EDGE])),
            ("Size", place([1.0, 0.0], [-EDGE * 2.0, 24.0])),
            ("TextXAlignment", left.clone()),
        ]);
        put(model, Some(ground), "TextLabel", "Title", &title)?;
        let inside = [
            ("Position", place([0.0; 2], [EDGE, TITLE])),
            ("Size", place([1.0, 0.0], [-EDGE * 2.0, tall])),
        ];
        let pressed: Rc<RefCell<Vec<Press>>> = Rc::default();
        if list.is_empty() {
            let mut line = words(message, 16.0, 400, QUIET);
            line.extend(inside);
            line.push(("TextXAlignment", left));
            put(model, Some(ground), "TextLabel", "Message", &line)?;
        } else {
            let mut pane = inside.to_vec();
            let canvas = ROW * list.len() as f32;
            pane.extend([
                ("BackgroundTransparency", Value::Number(1.0)),
                ("BorderSizePixel", Value::Int(0)),
                ("CanvasSize", place([0.0; 2], [0.0, canvas])),
                ("ScrollBarThickness", Value::Int(4)),
            ]);
            let pane = put(model, Some(ground), "ScrollingFrame", "List", &pane)?;
            for (at, one) in list.iter().enumerate() {
                row(model, pane, at, one, &pressed)?;
            }
        }
        let mut close = words("Close", 18.0, 500, PANEL);
        close.extend([
            ("BackgroundTransparency", Value::Number(0.0)),
            ("BackgroundColor3", colour(LIGHT)),
            ("AnchorPoint", Value::Vector2([1.0; 2])),
            ("Position", place([1.0; 2], [-EDGE, -EDGE])),
            ("Size", place([0.0; 2], [140.0, DONE])),
        ]);
        let close = put(model, Some(ground), "TextButton", "Close", &close)?;
        round(model, close, 8.0);
        hear(model, close, &pressed, Press::Close);
        Some(Panel {
            says,
            top,
            scale,
            high,
            pressed,
        })
    }
}

/// One subscription: what it is, its price, how it stands, and a button if it can be
/// cancelled.
fn row(
    model: &mut DataModel,
    pane: InstanceId,
    at: usize,
    one: &OwnSubscription,
    pressed: &Rc<RefCell<Vec<Press>>>,
) -> Option<()> {
    let item = Value::enum_item;
    let ground = [
        ("Position", place([0.0; 2], [0.0, ROW * at as f32])),
        ("Size", place([1.0, 0.0], [-8.0, ROW - 8.0])),
        ("BackgroundColor3", colour(PART)),
        ("BackgroundTransparency", Value::Number(0.4)),
        ("BorderSizePixel", Value::Int(0)),
    ];
    let name = format!("EXP-{}", one.id);
    let ground = put(model, Some(pane), "Frame", &name, &ground)?;
    round(model, ground, 8.0);
    let right = match one.can_cancel {
        true => CANCEL + 24.0,
        false => 12.0,
    };
    for (name, text, size, weight, tint, from, high) in [
        ("Item", &one.name, 16.0, 700, LIGHT, 8.0, 20.0),
        ("Price", &one.price, 14.0, 400, LIGHT, 28.0, 18.0),
        ("Stands", &one.stands, 13.0, 400, QUIET, 46.0, 34.0),
    ] {
        let mut line = words(text, size, weight, tint);
        line.extend([
            ("Position", place([0.0; 2], [12.0, from])),
            ("Size", place([1.0, 0.0], [-12.0 - right, high])),
            ("TextXAlignment", item("TextXAlignment", 0)),
            ("TextYAlignment", item("TextYAlignment", 0)),
        ]);
        if name != "Stands" {
            line.push(("TextTruncate", item("TextTruncate", 1)));
        }
        put(model, Some(ground), "TextLabel", name, &line)?;
    }
    if one.can_cancel {
        let mut cancel = words("Cancel", 16.0, 500, LIGHT);
        cancel.extend([
            ("BackgroundTransparency", Value::Number(0.0)),
            ("BackgroundColor3", colour(PART)),
            ("AnchorPoint", Value::Vector2([1.0, 0.5])),
            ("Position", place([1.0, 0.5], [-12.0, 0.0])),
            ("Size", place([0.0; 2], [CANCEL, DONE])),
        ]);
        let cancel = put(model, Some(ground), "TextButton", "Cancel", &cancel)?;
        round(model, cancel, 8.0);
        hear(model, cancel, pressed, Press::Cancel(one.id));
    }
    Some(())
}

fn hear(
    model: &mut DataModel,
    button: InstanceId,
    pressed: &Rc<RefCell<Vec<Press>>>,
    press: Press,
) {
    let pressed = pressed.clone();
    let hear = move |_: &[Value]| pressed.borrow_mut().push(press);
    let _ = model.connect(button, Signal::named("Activated"), Rc::new(hear));
}

impl Client {
    /// Whether the host's menu is to have a way to the player's subscriptions: unless the
    /// server has said that there are none.
    pub fn offers_subscriptions(&self) -> bool {
        self.player.is_some() && self.runtime.may_have_subscriptions()
    }

    /// Shows the player which subscriptions they have in this game.
    pub fn show_subscriptions(&mut self) {
        self.runtime.ask_own_subscriptions();
        self.subscribed.is_open = true;
    }

    /// One frame of the panel, which gives way to a prompt, as the one it has opened itself.
    pub(crate) fn show_subscribed(&mut self) {
        let pressed = self.subscribed.panel.as_ref().map(|one| one.pressed.take());
        for press in pressed.unwrap_or_default() {
            match press {
                Press::Cancel(id) => self.runtime.prompt_cancel(id),
                Press::Close => self.subscribed.is_open = false,
            }
        }
        let shows = self.subscribed.is_open && self.shop.is_none();
        if !shows && self.subscribed.panel.is_none() {
            return;
        }
        let says = shows.then(|| self.runtime.own_subscriptions());
        let camera = self.runtime.camera();
        let mut model = self.runtime.model().borrow_mut();
        if self.subscribed.panel.as_ref().map(|panel| &panel.says) != says.as_ref() {
            if let Some(panel) = self.subscribed.panel.take() {
                let _ = model.destroy(panel.top);
            }
            self.subscribed.panel = says.and_then(|says| Panel::open(&mut model, says));
        }
        let Some(panel) = &self.subscribed.panel else {
            return;
        };
        // Made smaller where the screen has no room for it under the top bar.
        let size = camera.and_then(|camera| model.read(camera.instance).pair("ViewportSize"));
        let screen = size.unwrap_or([1280.0, 720.0]);
        let room = ((screen[0] - 16.0) / WIDE).min((screen[1] - INSET - 16.0) / panel.high);
        let scale = Value::Number(f64::from(room.clamp(0.3, 1.0)));
        dress(&mut model, panel.scale, &[("Scale", scale)]);
    }
}
