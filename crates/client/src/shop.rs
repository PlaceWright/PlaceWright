//! What the player is asked to buy, shown on real instances in the client's own `CoreGui`:
//! what it is, its price in real money, and a button to buy it or to close it. The buying
//! itself is the server's; see `.claude/docs/design/purchases.md`.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::build::palette::{LIGHT, PANEL, PART, QUIET};
use placewright_gui::build::{colour, dress, face, place, put, round};
use placewright_gui::INSET;
use placewright_script::{ShopKind, ShopPrompt, ShopState};

use crate::Client;

/// The size of the panel, and the space at its edge, in pixels.
const WIDE: f32 = 420.0;
const HIGH: f32 = 236.0;
/// How much higher it is where there is more to know before the player agrees.
const NOTED: f32 = 70.0;
/// The room a message has with none of that, and how many letters are sure to fit a line, whose
/// height follows.
const SAID: f32 = 50.0;
const LETTERS: usize = 50;
const LINE: f32 = 17.0;
const EDGE: f32 = 20.0;
const BUTTON: f32 = 44.0;

#[derive(Clone, Copy, Debug)]
enum Press {
    Buy,
    Cancel,
    OpenAgain,
    Close,
}

/// The panel, made again for each thing it has to say.
pub(crate) struct Panel {
    says: ShopPrompt,
    top: InstanceId,
    scale: InstanceId,
    /// The room it needs.
    high: f32,
    pressed: Rc<RefCell<Vec<Press>>>,
}

/// The buttons a prompt has: the first stands out.
fn buttons(prompt: &ShopPrompt) -> &'static [(Press, &'static str, &'static str)] {
    match &prompt.state {
        ShopState::Offered if prompt.asks == ShopKind::Subscribe => &[
            (Press::Buy, "Buy", "Subscribe"),
            (Press::Close, "Close", "Not now"),
        ],
        ShopState::Offered if prompt.asks == ShopKind::Cancel => &[
            (Press::Buy, "Buy", "Cancel subscription"),
            (Press::Close, "Close", "Keep it"),
        ],
        ShopState::Told(_) if prompt.can_cancel => &[
            (Press::Close, "Close", "OK"),
            (Press::Cancel, "CancelSubscription", "Cancel subscription"),
        ],
        ShopState::Offered => &[
            (Press::Buy, "Buy", "Buy"),
            (Press::Close, "Close", "Cancel"),
        ],
        ShopState::Pricing | ShopState::Asked => &[(Press::Close, "Close", "Cancel")],
        ShopState::Paying if prompt.in_store => &[(Press::Close, "Close", "Close")],
        ShopState::Paying => &[
            (Press::OpenAgain, "OpenAgain", "Open the page again"),
            (Press::Close, "Close", "Close"),
        ],
        ShopState::Told(_) | ShopState::Ended(_) | ShopState::Bought => {
            &[(Press::Close, "Close", "OK")]
        }
    }
}

fn message(prompt: &ShopPrompt) -> String {
    let pays = match &prompt.state {
        ShopState::Offered if prompt.asks == ShopKind::Cancel => "",
        ShopState::Offered if prompt.is_test => "This is a test. You will not be charged.",
        ShopState::Offered if prompt.in_store => "You pay in the store of this device.",
        _ => "You agree to it on a page that opens in your browser.",
    };
    match &prompt.state {
        ShopState::Offered if !prompt.note.is_empty() => {
            format!("{} {pays}", prompt.note).trim_end().to_owned()
        }
        ShopState::Bought if prompt.asks == ShopKind::Subscribe => {
            "You have it now, for as long as you subscribe.".to_owned()
        }
        ShopState::Paying if prompt.asks == ShopKind::Subscribe && !prompt.in_store => {
            "Agree on the page that has opened in your browser. The game can take a minute to \
             notice. If you close this, what you agree to there still begins."
                .to_owned()
        }
        ShopState::Offered if prompt.is_test => {
            "This is a test purchase. You will not be charged.".to_owned()
        }
        ShopState::Offered if prompt.in_store => "You pay in the store of this device.".to_owned(),
        ShopState::Offered => "You pay on a page that opens in your browser.".to_owned(),
        ShopState::Told(why) | ShopState::Ended(why) => why.clone(),
        ShopState::Pricing | ShopState::Asked => "One moment...".to_owned(),
        ShopState::Paying if prompt.in_store => {
            "Pay in the store that has opened. If you close this, what you pay for is still yours."
                .to_owned()
        }
        ShopState::Paying => {
            "Pay on the page that has opened in your browser. The game can take a \
                              minute to notice. If you close this, what you pay for is still \
                              yours."
                .to_owned()
        }
        ShopState::Bought => "Your purchase is complete.".to_owned(),
    }
}

/// How much higher the panel is for what it has to say, which is never cut off: some of it the
/// player must have read before they pay.
fn extra(prompt: &ShopPrompt, says: &str) -> f32 {
    let least = if prompt.note.is_empty() { 0.0 } else { NOTED };
    let lines = says.chars().count().div_ceil(LETTERS);
    least.max(lines as f32 * LINE - SAID)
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
    fn open(model: &mut DataModel, prompt: ShopPrompt) -> Option<Panel> {
        let core = model.create_service("CoreGui").ok()?;
        let item = Value::enum_item;
        let says = message(&prompt);
        let more = extra(&prompt, &says);
        let layer = [
            ("ResetOnSpawn", Value::Bool(false)),
            ("DisplayOrder", Value::Int(30)),
            ("ZIndexBehavior", item("ZIndexBehavior", 1)),
        ];
        let top = put(model, Some(core), "ScreenGui", "Purchase", &layer)?;
        let ground = [
            ("AnchorPoint", Value::Vector2([0.5; 2])),
            ("Position", place([0.5; 2], [0.0; 2])),
            ("Size", place([0.0; 2], [WIDE, HIGH + more])),
            ("BackgroundColor3", colour(PANEL)),
            ("BorderSizePixel", Value::Int(0)),
            ("Active", Value::Bool(true)),
        ];
        let ground = put(model, Some(top), "Frame", "Panel", &ground)?;
        round(model, ground, 10.0);
        let scale = put(model, Some(ground), "UIScale", "Fits", &[])?;
        let title = match (prompt.asks, &prompt.state) {
            (ShopKind::Cancel, _) => "Cancel subscription",
            (_, ShopState::Bought) => "Thank you",
            (ShopKind::Subscribe, _) => "Subscription",
            (ShopKind::Buy, _) => "Buy item",
        };
        let left = item("TextXAlignment", 0);
        for (name, text, size, weight, tint, from, high) in [
            ("Title", title, 20.0, 700, LIGHT, EDGE, 24.0),
            ("Item", &prompt.name, 18.0, 500, LIGHT, 58.0, 24.0),
            ("Price", &prompt.price, 24.0, 700, LIGHT, 84.0, 30.0),
            ("Message", &says, 14.0, 400, QUIET, 116.0, SAID + more),
        ] {
            let mut line = words(text, size, weight, tint);
            line.extend([
                ("Position", place([0.0; 2], [EDGE, from])),
                ("Size", place([1.0, 0.0], [-EDGE * 2.0, high])),
                ("TextXAlignment", left.clone()),
            ]);
            if name == "Item" {
                line.push(("TextTruncate", item("TextTruncate", 1)));
            }
            put(model, Some(ground), "TextLabel", name, &line)?;
        }
        let pressed: Rc<RefCell<Vec<Press>>> = Rc::default();
        let shown = buttons(&prompt);
        let each = (WIDE - EDGE * 2.0 - 10.0 * (shown.len() - 1) as f32) / shown.len() as f32;
        // What it is for is at the right, where it is on Roblox's own.
        for (at, (press, name, text)) in shown.iter().rev().enumerate() {
            let first = at + 1 == shown.len();
            let (under, over) = if first { (LIGHT, PANEL) } else { (PART, LIGHT) };
            let mut button = words(text, 18.0, 500, over);
            button.extend([
                ("BackgroundTransparency", Value::Number(0.0)),
                ("BackgroundColor3", colour(under)),
                ("AnchorPoint", Value::Vector2([0.0, 1.0])),
                (
                    "Position",
                    place([0.0, 1.0], [EDGE + (each + 10.0) * at as f32, -EDGE]),
                ),
                ("Size", place([0.0; 2], [each, BUTTON])),
            ]);
            let button = put(model, Some(ground), "TextButton", name, &button)?;
            round(model, button, 8.0);
            let (pressed, press) = (pressed.clone(), *press);
            let hear = move |_: &[Value]| pressed.borrow_mut().push(press);
            let _ = model.connect(button, Signal::named("Activated"), Rc::new(hear));
        }
        Some(Panel {
            high: HIGH + more.max(NOTED),
            says: prompt,
            top,
            scale,
            pressed,
        })
    }
}

impl Client {
    /// The page the player is to pay on, once each time it is to be opened, for the host to
    /// open in the player's browser. It is always one of `https://`.
    pub fn take_shop_page(&mut self) -> Option<String> {
        self.runtime.take_shop_page()
    }

    /// One frame of what the player is asked to buy.
    pub(crate) fn show_shop(&mut self) {
        let pressed = self.shop.as_ref().map(|panel| panel.pressed.take());
        for press in pressed.unwrap_or_default() {
            match press {
                Press::Buy => self.runtime.shop_buy(),
                Press::Cancel => self.runtime.shop_cancel(),
                Press::OpenAgain => self.runtime.shop_open_again(),
                Press::Close => self.runtime.shop_close(),
            }
        }
        let prompt = self.runtime.shop_prompt();
        if prompt.is_none() && self.shop.is_none() {
            return;
        }
        let size = {
            let camera = self.runtime.camera();
            let model = self.runtime.model().borrow();
            camera.and_then(|camera| model.read(camera.instance).pair("ViewportSize"))
        };
        let mut model = self.runtime.model().borrow_mut();
        if self.shop.as_ref().map(|panel| &panel.says) != prompt.as_ref() {
            if let Some(panel) = self.shop.take() {
                let _ = model.destroy(panel.top);
            }
            self.shop = prompt.and_then(|prompt| Panel::open(&mut model, prompt));
        }
        let Some(panel) = &self.shop else {
            return;
        };
        // Made smaller where the screen has no room for it under the top bar.
        let screen = size.unwrap_or([1280.0, 720.0]);
        let room = ((screen[0] - 16.0) / WIDE).min((screen[1] - INSET - 16.0) / panel.high);
        let scale = Value::Number(f64::from(room.clamp(0.3, 1.0)));
        dress(&mut model, panel.scale, &[("Scale", scale)]);
    }
}
