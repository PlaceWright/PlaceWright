//! What a client's player points at and presses: hovering over detectors, clicking them,
//! dragging, and the prompts.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use placewright_core::value::vector::{direction, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::word::{say, Details, Word};
use placewright_core::world::Filter;
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::{View, INSET};

use crate::drag::{fire_continue, fire_end, fire_start, permits, Cursor, Hand, Start};
use crate::motion::Ray;
use crate::prompt::{Prompts, Seen, GAMEPAD, KEYBOARD, TOUCH};
use crate::reach::{detector_for, within};
use crate::server::{begin, carry_on, end, fire_click, said_continue, said_start};
use crate::{stage, words, Model};

/// How far the cursor's ray goes, in studs.
const FAR: f32 = 5000.0;
/// How far the mouse goes with a button down before letting go is no click on what is
/// also dragged, in pixels.
const STILL: f32 = 5.0;

/// `KeyCode` numbers of a gamepad's click.
const BUTTON_A: u32 = 1002;
const BUTTON_R2: u32 = 1006;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Began,
    Changed,
    Ended,
    Tapped,
}

/// Something the player did, as `UserInputService` told of it.
#[derive(Clone, Copy, Debug)]
struct Heard {
    phase: Phase,
    /// The `InputObject`, which is one finger's or one button's.
    object: Option<InstanceId>,
    kind: Device,
    key: u32,
    at: [f32; 2],
    taken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Device {
    Left,
    Right,
    Movement,
    Finger,
    Key,
    Pad,
    Other,
}

fn device(name: &str) -> Device {
    match name {
        "MouseButton1" => Device::Left,
        "MouseButton2" => Device::Right,
        "MouseMovement" => Device::Movement,
        "Touch" => Device::Finger,
        "Keyboard" => Device::Key,
        name if name.starts_with("Gamepad") => Device::Pad,
        _ => Device::Other,
    }
}

/// What the player drags, and with what.
struct Dragging {
    start: Start,
    /// The finger, for one.
    finger: Option<InstanceId>,
    /// Whether this side moves it.
    here: bool,
}

/// What a button went down on, until it goes up.
#[derive(Clone, Copy)]
struct Pressing {
    detector: InstanceId,
    at: [f32; 2],
}

/// What the cursor is on.
#[derive(Clone, Copy)]
struct Aim {
    detector: InstanceId,
    part: InstanceId,
    hit: CFrame,
}

/// What this client's player reaches for. Its host gives it a [`frame`](Self::frame) once
/// a frame, after scripts had the frame's input.
#[derive(Default)]
pub struct Interact {
    heard: Rc<RefCell<Vec<Heard>>>,
    listens: bool,
    mouse: [f32; 2],
    /// Whether the mouse is over the interface.
    covered: bool,
    /// The number of the `PreferredInput` item, as far as what was used last tells, and
    /// whether a mouse or a keyboard was ever used.
    last: Option<u32>,
    desk: bool,
    /// The keys held, by `KeyCode`.
    keys: Vec<u32>,
    hover: Option<InstanceId>,
    left: Option<Pressing>,
    right: Option<Pressing>,
    dragging: Option<Dragging>,
    prompts: Prompts,
}

/// Has each signal of the input service that tells what the player did heard.
fn listen(model: &Model, heard: &Rc<RefCell<Vec<Heard>>>) -> bool {
    let mut tree = model.borrow_mut();
    let Ok(service) = tree.create_service("UserInputService") else {
        return false;
    };
    for (signal, phase) in [
        ("InputBegan", Phase::Began),
        ("InputChanged", Phase::Changed),
        ("InputEnded", Phase::Ended),
    ] {
        let heard = Rc::clone(heard);
        let of: Weak<RefCell<DataModel>> = Rc::downgrade(model);
        let hear = move |args: &[Value]| {
            let [Value::Instance(Some(object)), Value::Bool(taken)] = args else {
                return;
            };
            let Some(tree) = of.upgrade() else {
                return;
            };
            let Ok(tree) = tree.try_borrow() else {
                return;
            };
            let read = tree.read(*object);
            let at = read.vector("Position").unwrap_or_default();
            let kind = read.item_name("UserInputType");
            heard.borrow_mut().push(Heard {
                phase,
                object: Some(*object),
                kind: kind.map_or(Device::Other, |name| device(&name)),
                key: read.item("KeyCode", 0),
                at: [at[0], at[1] + INSET],
                taken: *taken,
            });
        };
        let _ = tree.connect(service, Signal::named(signal), Rc::new(hear));
    }
    let heard = Rc::clone(heard);
    let tapped = move |args: &[Value]| {
        if let [Value::Vector2(at), Value::Bool(taken)] = args {
            heard.borrow_mut().push(Heard {
                phase: Phase::Tapped,
                object: None,
                kind: Device::Finger,
                key: 0,
                at: [at[0], at[1] + INSET],
                taken: *taken,
            });
        }
    };
    tree.connect(service, Signal::named("TouchTapInWorld"), Rc::new(tapped))
        .is_ok()
}

fn hidden(model: &DataModel, part: InstanceId) -> bool {
    model.read(part).number("LocalTransparencyModifier", 0.0) >= 1.0
}

/// What the cursor is on, if it is a detector the player is near enough to and may use.
fn aim(model: &Model, player: Option<InstanceId>, ray: Ray) -> Option<Aim> {
    let found = {
        let model = model.borrow();
        let world = stage(&model).world.borrow().clone()?;
        // In first person the player looks out of its own head.
        let skip = |part: InstanceId| hidden(&model, part);
        let way = scale(direction(ray.1)?, FAR);
        let hit = world.cast(&model, ray.0, way, &Filter::past(&skip, true))?;
        let detector = detector_for(&model, hit.part)?;
        if !within(&model, player, detector, 0.0) {
            return None;
        }
        let turned = model
            .read(hit.part)
            .cframe("CFrame")
            .unwrap_or(CFrame::IDENTITY);
        Aim {
            detector,
            part: hit.part,
            hit: turned.with_position(hit.point),
        }
    };
    let drags = model.borrow().read(found.detector).is("DragDetector");
    let may = !drags || permits(model, player, found.detector, found.part);
    may.then_some(found)
}

impl Interact {
    /// The image a detector has the pointer wear: of the one being dragged with, or else
    /// of the one under it. `Some` and empty for a detector that names none, which wears
    /// the usual hand; none away from any.
    pub fn icon(&self, model: &DataModel) -> Option<Rc<str>> {
        let hovered = self.hover.filter(|hover| model.contains(*hover));
        let dragged = self
            .dragging
            .as_ref()
            .map(|dragging| dragging.start.detector);
        if let Some(detector) = dragged.filter(|detector| model.contains(*detector)) {
            let read = model.read(detector);
            let active = read.content_id("ActivatedCursorIconContent");
            return Some(if active.is_empty() {
                read.content_id("CursorIconContent")
            } else {
                active
            });
        }
        Some(model.read(hovered?).content_id("CursorIconContent"))
    }

    /// Whether the player drags something, and the pointer or the finger is taken by it.
    pub fn drags(&self) -> bool {
        self.dragging.is_some()
    }

    /// The number of the `PreferredInput` item, from what the player used last: a finger
    /// counts only where no mouse or keyboard was ever used. None before anything was.
    pub fn preferred(&self) -> Option<u32> {
        self.last
    }

    fn note(&mut self, kind: Device) {
        self.last = match kind {
            Device::Pad => Some(1),
            Device::Finger if !self.desk => Some(2),
            Device::Finger | Device::Other => return,
            _ => {
                self.desk = true;
                Some(0)
            }
        };
    }

    /// One frame: takes what the player did, and fires and says what came of it. `usual`
    /// is the number of the `PreferredInput` item until something is used. Nothing may be
    /// borrowed.
    pub fn frame(&mut self, model: &Model, view: &View, usual: u32, passed: f64) {
        if !self.listens {
            self.listens = listen(model, &self.heard);
        }
        let player = {
            let model = model.borrow();
            let players = model.service("Players");
            players.and_then(|players| model.read(players).instance("LocalPlayer"))
        };
        let all = self.heard.take();
        for heard in &all {
            self.note(heard.kind);
        }
        let input = self.last.unwrap_or(usual);
        let pad = input == 1;
        for heard in all {
            self.take(model, player, view, heard, pad);
        }
        self.point(model, player, view, input);
        self.drag_on(model, player, view, pad);
        let kind = match input {
            1 => GAMEPAD,
            2 => TOUCH,
            _ => KEYBOARD,
        };
        let seen = Seen { view, player, kind };
        self.prompts.frame(&mut model.borrow_mut(), &seen, passed);
    }

    /// Where the player points: the mouse, or with a gamepad the middle of the window.
    fn pointed(&self, view: &View, pad: bool) -> [f32; 2] {
        if pad {
            view.size.map(|n| n / 2.0)
        } else {
            self.mouse
        }
    }

    fn take(
        &mut self,
        model: &Model,
        player: Option<InstanceId>,
        view: &View,
        heard: Heard,
        pad: bool,
    ) {
        match (heard.kind, heard.phase) {
            (Device::Movement, _) => {
                self.mouse = heard.at;
                self.covered = heard.taken;
            }
            (Device::Left | Device::Right, Phase::Began) => {
                self.mouse = heard.at;
                if !heard.taken {
                    self.press(model, player, view, heard, Hand::Mouse);
                }
            }
            (Device::Left | Device::Right, Phase::Ended) => {
                self.mouse = heard.at;
                self.lift(model, player, view, heard, Hand::Mouse);
                if heard.kind == Device::Left {
                    self.prompts.pointer_up(&mut model.borrow_mut(), player);
                }
            }
            (Device::Finger, Phase::Began) if !heard.taken => {
                self.take_hold(model, player, view, heard, Hand::Touch);
            }
            (Device::Finger, Phase::Changed) if self.is_finger(heard.object) => {
                self.mouse = heard.at;
            }
            (Device::Finger, Phase::Ended) => {
                if self.is_finger(heard.object) {
                    self.mouse = heard.at;
                    self.let_go(model, player);
                }
                self.prompts.pointer_up(&mut model.borrow_mut(), player);
            }
            (Device::Finger, Phase::Tapped) if !heard.taken => {
                if let Some(aim) = Self::aim_at(model, player, view, heard.at) {
                    click(model, player, aim.detector, words::CLICK);
                }
            }
            (Device::Key | Device::Pad, Phase::Began) => {
                self.keys.push(heard.key);
                if heard.taken {
                    return;
                }
                let prompted = self
                    .prompts
                    .key_down(&mut model.borrow_mut(), player, heard.key);
                let clicks = matches!(heard.key, BUTTON_A | BUTTON_R2);
                if pad && !prompted && heard.kind == Device::Pad && clicks {
                    let at = self.pointed(view, true);
                    let heard = Heard {
                        at,
                        kind: Device::Left,
                        ..heard
                    };
                    self.press(model, player, view, heard, Hand::Gamepad);
                }
            }
            (Device::Key | Device::Pad, Phase::Ended) => {
                self.keys.retain(|key| *key != heard.key);
                self.prompts
                    .key_up(&mut model.borrow_mut(), player, heard.key);
                let clicks = matches!(heard.key, BUTTON_A | BUTTON_R2);
                if heard.kind == Device::Pad && clicks && (self.left.is_some() || self.drags()) {
                    let at = self.pointed(view, true);
                    let heard = Heard {
                        at,
                        kind: Device::Left,
                        ..heard
                    };
                    self.lift(model, player, view, heard, Hand::Gamepad);
                }
            }
            _ => {}
        }
    }

    fn is_finger(&self, object: Option<InstanceId>) -> bool {
        let dragging = self.dragging.as_ref();
        dragging.is_some_and(|dragging| dragging.finger.is_some() && dragging.finger == object)
    }

    fn aim_at(model: &Model, player: Option<InstanceId>, view: &View, at: [f32; 2]) -> Option<Aim> {
        aim(model, player, view.ray(at)?)
    }

    fn press(
        &mut self,
        model: &Model,
        player: Option<InstanceId>,
        view: &View,
        heard: Heard,
        hand: Hand,
    ) {
        let aim = self.take_hold(model, player, view, heard, hand);
        let pressing = aim.map(|aim| Pressing {
            detector: aim.detector,
            at: heard.at,
        });
        if heard.kind == Device::Left {
            self.left = pressing;
        } else {
            self.right = pressing;
        }
    }

    /// Finds what is under the cursor, and if it is to be dragged, and by the left button
    /// or its like, begins to.
    fn take_hold(
        &mut self,
        model: &Model,
        player: Option<InstanceId>,
        view: &View,
        heard: Heard,
        hand: Hand,
    ) -> Option<Aim> {
        let aim = Self::aim_at(model, player, view, heard.at)?;
        let drags = model.borrow().read(aim.detector).is("DragDetector");
        if !drags || heard.kind == Device::Right || self.drags() {
            return Some(aim);
        }
        let start = Start {
            player,
            detector: aim.detector,
            part: aim.part,
            hand,
            hit: aim.hit,
            now: self.cursor(&model.borrow(), aim.detector, view, heard.at, hand)?,
        };
        let here = model.borrow().read(aim.detector).flag("RunLocally", false);
        if here {
            if !begin(model, start) {
                return Some(aim);
            }
        } else {
            let mut model = model.borrow_mut();
            fire_start(&mut model, &start);
            if let Some(player) = player {
                say(&model, player, said_start(&start));
            }
        }
        if hand == Hand::Touch {
            self.mouse = heard.at;
        }
        self.dragging = Some(Dragging {
            start,
            finger: heard.object.filter(|_| hand == Hand::Touch),
            here,
        });
        Some(aim)
    }

    fn cursor(
        &self,
        model: &DataModel,
        detector: InstanceId,
        view: &View,
        at: [f32; 2],
        hand: Hand,
    ) -> Option<Cursor> {
        let (from, along) = view.ray(at)?;
        let read = model.read(detector);
        let switch = match hand {
            Hand::Gamepad => read.item("GamepadModeSwitchKeyCode", 0),
            _ => read.item("KeyboardModeSwitchKeyCode", 0),
        };
        Some(Cursor {
            ray: (from, scale(direction(along)?, FAR)),
            view: view.camera?.cframe,
            switched: self.keys.contains(&switch),
        })
    }

    fn lift(
        &mut self,
        model: &Model,
        player: Option<InstanceId>,
        view: &View,
        heard: Heard,
        hand: Hand,
    ) {
        let left = heard.kind == Device::Left;
        let pressed = if left {
            self.left.take()
        } else {
            self.right.take()
        };
        let dragged = left && self.drags();
        if dragged {
            self.drag_on(model, player, view, hand == Hand::Gamepad);
            self.let_go(model, player);
        }
        let Some(pressed) = pressed else {
            return;
        };
        if dragged && length(sub(pressed.at, heard.at)) > STILL {
            return;
        }
        let aim = Self::aim_at(model, player, view, heard.at);
        if aim.is_some_and(|aim| aim.detector == pressed.detector) {
            let what = if left {
                words::CLICK
            } else {
                words::RIGHT_CLICK
            };
            click(model, player, pressed.detector, what);
        }
    }

    /// Has what is dragged follow the cursor.
    fn drag_on(&mut self, model: &Model, player: Option<InstanceId>, view: &View, pad: bool) {
        let Some(dragging) = &self.dragging else {
            return;
        };
        let start = dragging.start;
        let live = {
            let model = model.borrow();
            let read = model.read(start.detector);
            model.contains(start.detector)
                && model.contains(start.part)
                && read.flag("Enabled", true)
        };
        if !live {
            self.let_go(model, player);
            return;
        }
        let at = match start.hand {
            Hand::Gamepad => self.pointed(view, true),
            _ => self.pointed(view, pad && start.hand != Hand::Touch),
        };
        let now = self.cursor(&model.borrow(), start.detector, view, at, start.hand);
        let Some(now) = now else {
            return;
        };
        let was = start.now;
        if now.ray == was.ray && now.view == was.view && now.switched == was.switched {
            return;
        }
        if let Some(dragging) = &mut self.dragging {
            dragging.start.now = now;
            if dragging.here {
                carry_on(model, player, start.detector, now);
            } else {
                let mut model = model.borrow_mut();
                fire_continue(&mut model, player, start.detector, &now);
                if let Some(player) = player {
                    say(&model, player, said_continue(start.detector, &now));
                }
            }
        }
    }

    fn let_go(&mut self, model: &Model, player: Option<InstanceId>) {
        let Some(dragging) = self.dragging.take() else {
            return;
        };
        let detector = dragging.start.detector;
        if dragging.here {
            end(model, player, detector);
            return;
        }
        let mut model = model.borrow_mut();
        fire_end(&mut model, player, detector);
        if let Some(player) = player {
            say(&model, player, word(words::DRAG_END, detector));
        }
    }

    /// Finds what the pointer is on, and tells of what it came onto and left. A finger
    /// is on nothing.
    fn point(&mut self, model: &Model, player: Option<InstanceId>, view: &View, input: u32) {
        let pad = input == 1;
        let over = if self.drags() {
            self.dragging
                .as_ref()
                .map(|dragging| dragging.start.detector)
        } else if input == 2 || (self.covered && !pad) {
            None
        } else {
            Self::aim_at(model, player, view, self.pointed(view, pad)).map(|aim| aim.detector)
        };
        if over == self.hover {
            return;
        }
        for (detector, what) in [(self.hover, words::HOVER_LEAVE), (over, words::HOVER_ENTER)] {
            if let Some(detector) = detector.filter(|id| model.borrow().contains(*id)) {
                click(model, player, detector, what);
            }
        }
        self.hover = over;
    }
}

fn word(what: u8, about: InstanceId) -> Word {
    Word {
        what,
        about: Some(about),
        details: Details::default(),
    }
}

/// Fires a detector's signal here, and has the server fire it there.
fn click(model: &Model, player: Option<InstanceId>, detector: InstanceId, what: u8) {
    let mut model = model.borrow_mut();
    fire_click(&mut model, detector, what, player);
    if let Some(player) = player {
        say(&model, player, word(what, detector));
    }
}
