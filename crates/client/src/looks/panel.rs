//! The panel a player chooses its look in, of real instances in the client's own
//! `CoreGui`: the character at the left and a row for each thing at the right, with an
//! arrow on each side of what is chosen.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::build::{colour, dress, face, pixels, place, put};
use placewright_gui::INSET;
use placewright_players::appearance::choice::{Choice, Item, Offer, SIZES, STEP};

/// The sizes of the panel, in pixels: its width, the picture's, a row's height, and the
/// space round them.
const WIDE: f32 = 520.0;
const PICTURE: f32 = 190.0;
const ROW: f32 = 38.0;
const EDGE: f32 = 14.0;
const TITLE: f32 = 40.0;
const DONE: f32 = 40.0;

const BACK: [u8; 3] = [31, 32, 37];
const PART: [u8; 3] = [57, 59, 66];
const LIGHT: [u8; 3] = [247, 247, 248];
const QUIET: [u8; 3] = [188, 190, 200];

/// What a row chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Hair,
    Face,
    Shirt,
    Pants,
    Accessory,
    Skin,
    Height,
    Width,
}

const ROWS: [(Kind, &str); 8] = [
    (Kind::Skin, "Skin"),
    (Kind::Hair, "Hair"),
    (Kind::Face, "Face"),
    (Kind::Shirt, "Shirt"),
    (Kind::Pants, "Trousers"),
    (Kind::Accessory, "Accessory"),
    (Kind::Height, "Height"),
    (Kind::Width, "Width"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Did {
    Changed,
    Finished,
}

#[derive(Clone, Copy, Debug)]
enum Press {
    Step(Kind, bool),
    Done,
}

struct Row {
    kind: Kind,
    value: InstanceId,
    swatch: InstanceId,
}

pub(super) struct Panel {
    top: InstanceId,
    scale: InstanceId,
    high: f32,
    rows: Vec<Row>,
    pressed: Rc<RefCell<Vec<Press>>>,
    world: InstanceId,
    camera: InstanceId,
    /// The character and the description it wore when its picture was last made.
    shown: Option<(InstanceId, Option<InstanceId>)>,
}

/// The items a row steps through, for one that has some.
fn items(kind: Kind, offer: &Offer) -> &[Item] {
    match kind {
        Kind::Hair => &offer.hair,
        Kind::Face => &offer.faces,
        Kind::Shirt => &offer.shirts,
        Kind::Pants => &offer.pants,
        Kind::Accessory => &offer.accessories,
        _ => &[],
    }
}

fn is_offered(kind: Kind, offer: &Offer) -> bool {
    match kind {
        Kind::Skin => !offer.colors.is_empty(),
        Kind::Height | Kind::Width => offer.size,
        _ => !items(kind, offer).is_empty(),
    }
}

/// The next of so many, or the last before; `None` stands before the first and after the
/// last.
fn beside(at: Option<usize>, count: usize, up: bool) -> Option<usize> {
    let ring = count + 1;
    let now = at.map_or(0, |at| at + 1);
    let next = (now + if up { 1 } else { ring - 1 }) % ring;
    next.checked_sub(1)
}

/// Where the choice holds the id of what a row chooses.
fn picked(kind: Kind, choice: &mut Choice) -> Option<&mut Option<i64>> {
    Some(match kind {
        Kind::Hair => &mut choice.hair,
        Kind::Face => &mut choice.face,
        Kind::Shirt => &mut choice.shirt,
        Kind::Pants => &mut choice.pants,
        Kind::Accessory => &mut choice.accessory,
        _ => return None,
    })
}

/// Steps what a row chooses. Whether that changed anything.
fn step(kind: Kind, up: bool, offer: &Offer, choice: &mut Choice) -> bool {
    let before = choice.clone();
    if let Some(id) = picked(kind, choice) {
        let all = items(kind, offer);
        let at = id.and_then(|id| all.iter().position(|item| item.id == id));
        *id = beside(at, all.len(), up).map(|at| all[at].id);
    } else if kind == Kind::Skin {
        choice.color = beside(choice.color, offer.colors.len(), up);
    } else {
        let size = if kind == Kind::Height {
            &mut choice.height
        } else {
            &mut choice.width
        };
        let by = if up { STEP } else { -STEP };
        let next = (size.unwrap_or(1.0) + by).clamp(SIZES[0], SIZES[1]);
        let next = (next * 100.0).round() / 100.0;
        *size = (next != 1.0).then_some(next);
    }
    *choice != before
}

/// What a row says of what is chosen.
fn says(kind: Kind, offer: &Offer, choice: &mut Choice) -> String {
    let usual = || "Usual".to_owned();
    if let Some(id) = picked(kind, choice) {
        let item = id.and_then(|id| items(kind, offer).iter().find(|item| item.id == id));
        return item.map_or_else(usual, |item| item.name.clone());
    }
    let size = match kind {
        Kind::Height => choice.height,
        Kind::Width => choice.width,
        _ if choice.color.is_some() => return String::new(),
        _ => return usual(),
    };
    format!("{:.0}%", size.unwrap_or(1.0) * 100.0)
}

fn round(model: &mut DataModel, id: InstanceId, by: f32) {
    let by = [("CornerRadius", pixels(by))];
    put(model, Some(id), "UICorner", "Corner", &by);
}

fn words(text: &str, size: f64, tint: [u8; 3]) -> Vec<(&'static str, Value)> {
    vec![
        ("BackgroundTransparency", Value::Number(1.0)),
        ("BorderSizePixel", Value::Int(0)),
        ("Text", Value::string(text)),
        ("TextSize", Value::Number(size)),
        ("TextColor3", colour(tint)),
        ("FontFace", face(500)),
    ]
}

impl Panel {
    pub fn open(model: &mut DataModel, offer: &Offer) -> Option<Panel> {
        let core = model.create_service("CoreGui").ok()?;
        let shown: Vec<_> = ROWS
            .into_iter()
            .filter(|(kind, _)| is_offered(*kind, offer))
            .collect();
        // Room for a picture of the character, however few the rows.
        let tall = (ROW * shown.len() as f32).max(260.0);
        let high = TITLE + tall + DONE + EDGE * 2.0;
        let item = Value::enum_item;
        let layer = [
            ("ResetOnSpawn", Value::Bool(false)),
            ("DisplayOrder", Value::Int(20)),
            ("ZIndexBehavior", item("ZIndexBehavior", 1)),
        ];
        let top = put(model, Some(core), "ScreenGui", "Look", &layer)?;
        let ground = [
            ("AnchorPoint", Value::Vector2([0.5; 2])),
            ("Position", place([0.5; 2], [0.0; 2])),
            ("Size", place([0.0; 2], [WIDE, high])),
            ("BackgroundColor3", colour(BACK)),
            ("BackgroundTransparency", Value::Number(0.08)),
            ("BorderSizePixel", Value::Int(0)),
            ("Active", Value::Bool(true)),
        ];
        let ground = put(model, Some(top), "Frame", "Panel", &ground)?;
        round(model, ground, 10.0);
        let scale = put(model, Some(ground), "UIScale", "Fits", &[])?;
        let mut title = words("How do you want to look?", 20.0, LIGHT);
        title.push(("Size", place([1.0, 0.0], [0.0, TITLE + EDGE])));
        put(model, Some(ground), "TextLabel", "Title", &title)?;

        let view = [
            ("Position", place([0.0; 2], [EDGE, TITLE + EDGE])),
            ("Size", place([0.0; 2], [PICTURE, tall])),
            ("BackgroundColor3", colour(PART)),
            ("BackgroundTransparency", Value::Number(0.4)),
            ("BorderSizePixel", Value::Int(0)),
            ("Ambient", colour([170; 3])),
            ("LightColor", colour([230; 3])),
            ("LightDirection", Value::Vector3([0.5, -0.8, 0.6])),
        ];
        let view = put(model, Some(ground), "ViewportFrame", "Picture", &view)?;
        round(model, view, 8.0);
        let world = put(model, Some(view), "WorldModel", "World", &[])?;
        let camera = [("FieldOfView", Value::Number(30.0))];
        let camera = put(model, Some(view), "Camera", "Camera", &camera)?;
        let _ = model.set(view, "CurrentCamera", Value::Instance(Some(camera)));

        let pressed: Rc<RefCell<Vec<Press>>> = Rc::default();
        let mut rows = Vec::new();
        for (index, (kind, name)) in shown.into_iter().enumerate() {
            let from = TITLE + EDGE + ROW * index as f32;
            let left = PICTURE + EDGE * 2.0;
            let row = [
                ("Position", place([0.0; 2], [left, from])),
                ("Size", place([1.0, 0.0], [-left - EDGE, ROW - 6.0])),
                ("BackgroundTransparency", Value::Number(1.0)),
            ];
            let row = put(model, Some(ground), "Frame", name, &row)?;
            let mut called = words(name, 16.0, QUIET);
            called.extend([
                ("Size", place([0.0, 1.0], [84.0, 0.0])),
                ("TextXAlignment", item("TextXAlignment", 0)),
            ]);
            put(model, Some(row), "TextLabel", "Name", &called)?;
            for up in [false, true] {
                let (name, sign, side, at) = if up {
                    ("Next", ">", 1.0, 0.0)
                } else {
                    ("Previous", "<", 0.0, 84.0)
                };
                let mut arrow = words(sign, 18.0, LIGHT);
                arrow.extend([
                    ("BackgroundTransparency", Value::Number(0.0)),
                    ("BackgroundColor3", colour(PART)),
                    ("Size", place([0.0, 1.0], [34.0, 0.0])),
                    ("AnchorPoint", Value::Vector2([side, 0.0])),
                    ("Position", place([side, 0.0], [at, 0.0])),
                ]);
                let arrow = put(model, Some(row), "TextButton", name, &arrow)?;
                round(model, arrow, 6.0);
                hear(model, arrow, &pressed, Press::Step(kind, up));
            }
            let middle = |more: f32| {
                [
                    ("Position", place([0.0; 2], [120.0 + more, more])),
                    ("Size", place([1.0; 2], [-156.0 - more * 2.0, -more * 2.0])),
                ]
            };
            let mut value = words("", 16.0, LIGHT);
            value.extend(middle(0.0));
            value.push(("TextTruncate", item("TextTruncate", 1)));
            let value = put(model, Some(row), "TextLabel", "Value", &value)?;
            let mut swatch = middle(4.0).to_vec();
            swatch.push(("Visible", Value::Bool(false)));
            swatch.push(("BorderSizePixel", Value::Int(0)));
            let swatch = put(model, Some(row), "Frame", "Swatch", &swatch)?;
            round(model, swatch, 6.0);
            rows.push(Row {
                kind,
                value,
                swatch,
            });
        }
        let mut done = words("Done", 18.0, BACK);
        done.extend([
            ("BackgroundTransparency", Value::Number(0.0)),
            ("BackgroundColor3", colour(LIGHT)),
            ("AnchorPoint", Value::Vector2([1.0; 2])),
            ("Position", place([1.0; 2], [-EDGE, -EDGE])),
            ("Size", place([0.0; 2], [140.0, DONE - 6.0])),
        ]);
        let done = put(model, Some(ground), "TextButton", "Done", &done)?;
        round(model, done, 8.0);
        hear(model, done, &pressed, Press::Done);
        Some(Panel {
            top,
            scale,
            high,
            rows,
            pressed,
            world,
            camera,
            shown: None,
        })
    }

    pub fn close(self, model: &mut DataModel) {
        let _ = model.destroy(self.top);
    }

    /// Does what was pressed since the last frame to the choice, and shows it and the
    /// character as they are now. Says what was done.
    pub fn frame(
        &mut self,
        model: &mut DataModel,
        player: InstanceId,
        offer: &Offer,
        choice: &mut Choice,
        screen: [f32; 2],
    ) -> Option<Did> {
        let mut did = None;
        for press in self.pressed.take() {
            match press {
                Press::Done => return Some(Did::Finished),
                Press::Step(kind, up) if step(kind, up, offer, choice) => {
                    did = Some(Did::Changed);
                }
                Press::Step(..) => {}
            }
        }
        for row in &self.rows {
            let says = Value::string(says(row.kind, offer, choice));
            dress(model, row.value, &[("Text", says)]);
            let color = choice.color.filter(|_| row.kind == Kind::Skin);
            let color = color.and_then(|color| offer.colors.get(color));
            let visible = Value::Bool(color.is_some());
            dress(model, row.swatch, &[("Visible", visible)]);
            if let Some(color) = color {
                let color = Value::Color3(*color);
                dress(model, row.swatch, &[("BackgroundColor3", color)]);
            }
        }
        // Made smaller where the screen has no room for it under the top bar.
        let room = ((screen[0] - 16.0) / WIDE).min((screen[1] - INSET - 16.0) / self.high);
        let scale = Value::Number(f64::from(room.clamp(0.3, 1.0)));
        dress(model, self.scale, &[("Scale", scale)]);
        self.picture(model, player);
        did
    }

    /// Makes the picture again if the character is another or is dressed otherwise.
    fn picture(&mut self, model: &mut DataModel, player: InstanceId) -> Option<()> {
        let character = model.read(player).instance("Character")?;
        let humanoid = model.find_first_child_of_class(character, "Humanoid");
        let humanoid = humanoid.ok().flatten()?;
        let worn = model.find_first_child_of_class(humanoid, "HumanoidDescription");
        let now = (character, worn.ok().flatten());
        if self.shown == Some(now) {
            return None;
        }
        let root = model
            .find_first_child(character, "HumanoidRootPart")
            .ok()??;
        let at = model.read(root).cframe("CFrame")?;
        self.shown = Some(now);
        for old in model.children(self.world).ok()? {
            let _ = model.destroy(old);
        }
        let copy = model.clone_tree(character).ok()?;
        for inside in model.descendants(copy).ok()? {
            // What does something, or is no part of the look.
            let goes = ["LuaSourceContainer", "Sound", "ForceField", "Tool"];
            let goes = goes
                .iter()
                .any(|class| model.is_a(inside, class) == Ok(true));
            if goes {
                let _ = model.destroy(inside);
            }
        }
        let _ = model.set_parent(copy, Some(self.world));
        // From before it and a little to its side.
        let turned = CFrame::from_euler_xyz([0.0, 160.0, 0.0]);
        let from = at * turned * CFrame::from_position([0.0, 0.2, 14.0]);
        let _ = model.set(self.camera, "CFrame", Value::CFrame(from));
        Some(())
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_goes_round_through_what_is_usual() {
        let item = |id: i64| Item {
            id,
            name: format!("Hat {id}"),
        };
        let offer = Offer {
            accessories: vec![item(4), item(5)],
            size: true,
            ..Offer::default()
        };
        let mut choice = Choice::default();
        let mut seen = Vec::new();
        for up in [true, true, true, false] {
            assert!(step(Kind::Accessory, up, &offer, &mut choice));
            seen.push(says(Kind::Accessory, &offer, &mut choice));
        }
        assert_eq!(seen, ["Hat 4", "Hat 5", "Usual", "Hat 5"]);
        for _ in 0..4 {
            assert!(step(Kind::Height, true, &offer, &mut choice));
        }
        assert_eq!(says(Kind::Height, &offer, &mut choice), "120%");
        assert!(!step(Kind::Height, true, &offer, &mut choice));
        for _ in 0..4 {
            step(Kind::Height, false, &offer, &mut choice);
        }
        assert_eq!(choice.height, None);
    }
}
