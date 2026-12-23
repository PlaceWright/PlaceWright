//! The buttons on the screen of the actions that want one, for a player that plays by
//! touch.

use std::cell::{Cell, RefCell};

use placewright_core::value::{UDim, UDim2};
use placewright_core::{DataModel, Error, InstanceId, Value};
use placewright_gui::Fire;

use super::actions::Action;
use super::devices::local_player;
use super::report::{Report, Source};
use crate::runtime::Shared;

/// The most buttons there are at once.
const MOST: usize = 7;

/// How large a button is, in pixels.
const SIZE: i32 = 52;

/// Where the middle of each button is, from the lower right corner of the screen: around
/// the jump button, the nearest to the thumb first.
const PLACES: [[i32; 2]; MOST] = [
    [-150, -62],
    [-136, -124],
    [-76, -160],
    [-212, -62],
    [-200, -128],
    [-150, -190],
    [-76, -224],
];

/// The buttons there are.
#[derive(Default)]
pub(crate) struct Buttons {
    /// The frame they are in.
    frame: Cell<Option<InstanceId>>,
    /// Each with the name of its action.
    made: RefCell<Vec<(String, InstanceId)>>,
    /// The buttons of the interface held down, each with what holds it.
    held: RefCell<Vec<(InstanceId, Source)>>,
}

impl Buttons {
    pub(super) fn of(&self, name: &str) -> Option<InstanceId> {
        let made = self.made.borrow();
        made.iter().find(|(own, _)| own == name).map(|(_, id)| *id)
    }

    fn named(&self, id: InstanceId) -> Option<String> {
        let made = self.made.borrow();
        made.iter()
            .find(|(_, own)| *own == id)
            .map(|(name, _)| name.clone())
    }
}

/// Makes, changes and takes away buttons until they are those the actions want.
pub(super) fn settle(shared: &Shared) {
    let touch = shared.devices.has().touch;
    let mut wanted = shared.actions.with_buttons();
    if !touch {
        wanted.clear();
    }
    let state = &shared.actions.buttons;
    let mut model = shared.model.borrow_mut();
    state.made.borrow_mut().retain(|(name, id)| {
        let stays = model.is_destroyed(*id) == Ok(false) && wanted.iter().any(|a| a.name == *name);
        if !stays {
            let _ = model.destroy(*id);
        }
        stays
    });
    if wanted.is_empty() {
        return;
    }
    let Some(frame) = frame(&mut model, state) else {
        return;
    };
    for action in &wanted {
        let button = match state.of(&action.name) {
            Some(button) => button,
            None => {
                let mut made = state.made.borrow_mut();
                let taken: Vec<_> = made
                    .iter()
                    .filter_map(|(_, id)| model.read(*id).udim2("Position"))
                    .collect();
                let free = PLACES.iter().map(place).find(|at| !taken.contains(at));
                let (true, Some(at)) = (made.len() < MOST, free) else {
                    continue;
                };
                let Ok(button) = make(&mut model, frame, at) else {
                    continue;
                };
                made.push((action.name.clone(), button));
                button
            }
        };
        dress(&mut model, button, action);
    }
}

fn pixels(x: i32, y: i32) -> UDim2 {
    let of = |offset| UDim { scale: 0.0, offset };
    UDim2 { x: of(x), y: of(y) }
}

fn whole() -> UDim2 {
    let one = UDim {
        scale: 1.0,
        offset: 0,
    };
    UDim2 { x: one, y: one }
}

fn place(at: &[i32; 2]) -> UDim2 {
    let from_end = |offset| UDim { scale: 1.0, offset };
    UDim2 {
        x: from_end(at[0]),
        y: from_end(at[1]),
    }
}

fn add(
    model: &mut DataModel,
    parent: InstanceId,
    class: &str,
    set: &[(&str, Value)],
) -> Result<InstanceId, Error> {
    let id = model.create(class)?;
    for (name, value) in set {
        model.set(id, name, value.clone())?;
    }
    model.set_parent(id, Some(parent))?;
    Ok(id)
}

/// The frame the buttons are in, made on first use.
fn frame(model: &mut DataModel, state: &Buttons) -> Option<InstanceId> {
    let there = state.frame.get();
    if let Some(frame) = there.filter(|frame| model.is_destroyed(*frame) == Ok(false)) {
        return Some(frame);
    }
    let player = local_player(model)?;
    let own = model
        .find_first_child_of_class(player, "PlayerGui")
        .ok()??;
    let screen = [
        ("Name", Value::string("ContextActionGui")),
        ("ResetOnSpawn", Value::Bool(false)),
    ];
    let screen = add(model, own, "ScreenGui", &screen).ok()?;
    let frame = [
        ("Name", Value::string("ContextButtonFrame")),
        ("BackgroundTransparency", Value::Number(1.0)),
        ("Size", Value::UDim2(whole())),
    ];
    let frame = add(model, screen, "Frame", &frame).ok()?;
    state.frame.set(Some(frame));
    Some(frame)
}

fn make(model: &mut DataModel, frame: InstanceId, at: UDim2) -> Result<InstanceId, Error> {
    let button = [
        ("Name", Value::string("ContextActionButton")),
        ("AnchorPoint", Value::Vector2([0.5, 0.5])),
        ("Position", Value::UDim2(at)),
        ("Size", Value::UDim2(pixels(SIZE, SIZE))),
        ("BackgroundColor3", Value::Color3([0.12, 0.13, 0.16])),
        ("BackgroundTransparency", Value::Number(0.4)),
        ("BorderSizePixel", Value::Int(0)),
    ];
    let button = add(model, frame, "ImageButton", &button)?;
    let round = UDim {
        scale: 0.5,
        offset: 0,
    };
    add(
        model,
        button,
        "UICorner",
        &[("CornerRadius", Value::UDim(round))],
    )?;
    let ring = [
        ("Color", Value::Color3([1.0; 3])),
        ("Transparency", Value::Number(0.55)),
        ("Thickness", Value::Number(1.5)),
    ];
    add(model, button, "UIStroke", &ring)?;
    let label = [
        ("BackgroundTransparency", Value::Number(1.0)),
        ("Size", Value::UDim2(whole())),
    ];
    let icon = add(model, button, "ImageLabel", &label)?;
    model.set(icon, "Name", Value::string("ActionIcon"))?;
    let title = add(model, button, "TextLabel", &label)?;
    for (name, value) in [
        ("Name", Value::string("ActionTitle")),
        ("Text", Value::string("")),
        ("TextColor3", Value::Color3([1.0; 3])),
        ("TextSize", Value::Number(15.0)),
        ("TextWrapped", Value::Bool(true)),
    ] {
        model.set(title, name, value)?;
    }
    Ok(button)
}

/// Gives a button what was said of its action.
fn dress(model: &mut DataModel, button: InstanceId, action: &Action) {
    let mut say = |child: &str, name: &str, value: Value| {
        if let Ok(Some(label)) = model.find_first_child(button, child) {
            let _ = model.set(label, name, value);
        }
    };
    if let Some(title) = &action.title {
        say("ActionTitle", "Text", Value::string(title.as_str()));
    }
    if let Some(image) = &action.image {
        say("ActionIcon", "Image", Value::string(image.as_str()));
    }
    if let Some(at) = action.position {
        let _ = model.set(button, "Position", Value::UDim2(at));
        // Where a script puts one is its corner.
        let _ = model.set(button, "AnchorPoint", Value::Vector2([0.0; 2]));
    }
}

/// Hears what the interface made of an input: buttons of actions, and those of input
/// bindings, go down with it and come up when it ends, wherever it is then.
pub(super) fn heard(shared: &Shared, fires: &[Fire], report: &Report, object: Option<InstanceId>) {
    let held = &shared.actions.buttons.held;
    if report.is_over() {
        let mut ended = Vec::new();
        held.borrow_mut().retain(|(button, source)| {
            let over = *source == report.source;
            if over {
                ended.push(*button);
            }
            !over
        });
        for button in ended {
            pressed(shared, button, false, object);
        }
        return;
    }
    let downs = fires
        .iter()
        .filter(|fire| fire.signal == "MouseButton1Down");
    for fire in downs {
        held.borrow_mut().push((fire.target, report.source));
        pressed(shared, fire.target, true, object);
    }
}

fn pressed(shared: &Shared, button: InstanceId, down: bool, object: Option<InstanceId>) {
    super::bindings::button(shared, button, down);
    if down {
        jump(shared, button);
    }
    if let Some(name) = shared.actions.buttons.named(button) {
        let state = if down { "Begin" } else { "End" };
        super::actions::pressed(shared, &name, state, object);
    }
}

/// The jump button of the touch controls asks for a jump.
fn jump(shared: &Shared, button: InstanceId) {
    let asks = {
        let model = shared.model.borrow();
        let parent = model.parent(button).ok().flatten();
        let named = |id: InstanceId, name: &str| model.name(id).is_ok_and(|own| &*own == name);
        named(button, "JumpButton")
            && parent.is_some_and(|parent| named(parent, "TouchControlFrame"))
    };
    if asks {
        super::input::ask_to_jump(shared);
    }
}
