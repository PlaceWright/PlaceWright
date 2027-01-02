//! What the pointer does to the interface: which objects are under it, which of them
//! takes a press, scrolling, and what each is told.

use placewright_core::input::MouseButton;
use placewright_core::value::vector::length;
use placewright_core::{DataModel, InstanceId, Value};

use crate::drag::{told, Hand, Haul, Proposal};
use crate::paging::Turn;
use crate::style::{Kind, LayoutKind, Object, Sink};
use crate::touch::{Finger, Glide, Spring};
use crate::tree::{LayerKind, State, Where};
use crate::world::meet;
use crate::{turn, Gui, Step, INSET};

/// How far the wheel scrolls at a notch, in pixels.
const NOTCH: f32 = 100.0;

/// How much nearer than a layer in the world something must be to hide it, in studs.
const HIDES: f32 = 0.05;

/// How soon a click must follow another to count with it, in seconds.
const AGAIN: f32 = 0.5;

/// How far along a ray, given by where it starts and its direction, something in the
/// world stands in its way, as a multiple of the direction.
pub type Blocked<'a> = &'a dyn Fn([f32; 3], [f32; 3]) -> Option<f32>;

/// Where an input is in its life, as an `InputObject` tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputPhase {
    Begin,
    Change,
    End,
}

/// What a signal hands its listeners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Carries {
    Nothing,
    /// The `InputObject` of what is being delivered.
    Input,
    /// The pointer coming onto an object, moving over it or leaving it.
    Pointer(InputPhase),
    /// The pointer's place.
    Point([f32; 2]),
    /// The `InputObject` and how many clicks.
    Activated,
    /// Whether a text box was left by Enter, and what left it.
    Left {
        entered: bool,
    },
    Instance(InstanceId),
}

/// A signal to fire.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fire {
    pub target: InstanceId,
    pub signal: &'static str,
    pub carries: Carries,
}

/// What an input came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    pub fires: Vec<Fire>,
    /// Whether the interface took it, so that nothing behind should act on it.
    pub sunk: bool,
}

/// A scroll bar held by the pointer.
#[derive(Clone, Copy, Debug)]
struct Drag {
    frame: InstanceId,
    axis: usize,
    /// How far into the thumb it is held.
    grip: f32,
}

/// What the mouse does over the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Press(MouseButton),
    Move,
    Wheel,
}

#[derive(Debug, Default)]
pub(crate) struct Input {
    /// In the window's pixels, once it has been anywhere.
    pointer: Option<[f32; 2]>,
    /// What is under the pointer.
    pub(crate) over: Vec<InstanceId>,
    /// The button each mouse button went down on.
    pressed: [Option<InstanceId>; 4],
    /// What each mouse button's press was told to, and whether the interface has its
    /// release too, wherever that is.
    told: [Vec<InstanceId>; 4],
    kept: [bool; 4],
    /// The button that shows the pointer is on it.
    lit: Option<InstanceId>,
    drag: Option<Drag>,
    pub(crate) fingers: Vec<Finger>,
    pub(crate) glides: Vec<Glide>,
    pub(crate) springs: Vec<Spring>,
    /// What is being dragged, the detectors whose motion scripts have their say on, and
    /// the motion that waits for them.
    pub(crate) hauls: Vec<Haul>,
    pub(crate) scripted: Vec<InstanceId>,
    pub(crate) proposals: Vec<Proposal>,
    /// What the left button went down on, and what else than a button shows that the
    /// pointer is on it.
    held_on: Vec<InstanceId>,
    minded: Vec<InstanceId>,
    /// The button last activated, how many times in a row before, and how long ago.
    clicks: Option<(InstanceId, i64, f32)>,
    /// The haptic effects to play.
    haptics: Vec<InstanceId>,
    /// What came of something other than an input, to be told at the next moment.
    pub(crate) waiting: Vec<Fire>,
    /// The button held down by something that is no pointer.
    pub(crate) chosen: Option<InstanceId>,
}

/// An object under the pointer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub index: usize,
    pub id: InstanceId,
    /// The pointer in the pixels of the object's layer.
    pub point: [f32; 2],
}

fn number(button: MouseButton) -> usize {
    match button {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::Back => 3,
    }
}

/// Whether an object's `InputSink` stops this much. `Press` is what every button and text
/// box has unless it is set, and says nothing of them.
fn asked_to_sink(object: &Object, least: Sink) -> bool {
    let takes_presses = matches!(object.kind, Kind::Button | Kind::Box);
    object.sink >= least && !(takes_presses && object.sink == Sink::Press)
}

fn holds(edges: [f32; 4], point: [f32; 2]) -> bool {
    point[0] >= edges[0] && point[0] < edges[2] && point[1] >= edges[1] && point[1] < edges[3]
}

pub(crate) fn fire(target: InstanceId, signal: &'static str, carries: Carries) -> Fire {
    Fire {
        target,
        signal,
        carries,
    }
}

impl Gui {
    /// The objects under a pixel of the window, the uppermost first.
    pub(crate) fn under(&mut self, pixel: [f32; 2], blocked: Blocked) -> Vec<Target> {
        let mut found = Vec::new();
        let ray = self.view.ray(pixel);
        let mut wall: Option<Option<f32>> = None;
        for layer in self.layers().into_iter().rev() {
            if !self.tree.layer(layer.index).active {
                continue;
            }
            let point = match layer.place {
                Where::Screen { offset } => [pixel[0] - offset[0], pixel[1] - offset[1]],
                Where::World { on_top, .. } => {
                    let Some((from, direction)) = ray else {
                        continue;
                    };
                    let Some((point, away)) = meet(&layer.place, (from, direction)) else {
                        continue;
                    };
                    let inside = holds([0.0, 0.0, layer.size[0], layer.size[1]], point);
                    if !inside {
                        continue;
                    }
                    let wall = *wall.get_or_insert_with(|| blocked(from, direction));
                    let long = length(direction);
                    if !on_top && wall.is_some_and(|wall| (away - wall) * long > HIDES) {
                        continue;
                    }
                    point
                }
                Where::Nowhere => continue,
            };
            for step in self.steps(layer.index).iter().rev() {
                let Step::Object(index) = *step else {
                    continue;
                };
                let object = self.tree.object(index);
                if object.is_some_and(|object| object.kind == Kind::Path) {
                    continue;
                }
                let node = self.tree.get(index);
                let place = node.place;
                let own = turn(point, place.centre(), -place.rotation);
                let edges = [
                    place.position[0],
                    place.position[1],
                    place.position[0] + place.size[0],
                    place.position[1] + place.size[1],
                ];
                if holds(edges, own) && holds(place.clip, point) {
                    found.push(Target {
                        index,
                        id: node.id,
                        point,
                    });
                }
            }
        }
        found
    }

    /// The objects under a pixel that hear of what happens there. One with `Interactable`
    /// off, and what is in it, is as if it were not there.
    pub(crate) fn hearing(&mut self, pixel: [f32; 2], blocked: Blocked) -> Vec<Target> {
        let mut targets = self.under(pixel, blocked);
        targets.retain(|target| {
            let mut index = Some(target.index);
            while let Some(at) = index {
                if self.tree.object(at).is_some_and(|o| !o.interactable) {
                    return false;
                }
                index = self.tree.owner(at);
            }
            true
        });
        targets
    }

    /// The targets a finger's press comes to, down to the first that takes it, and
    /// whether one does.
    pub(crate) fn reached(&self, mut targets: Vec<Target>) -> (Vec<Target>, bool) {
        let takes = targets.iter().position(|target| {
            self.tree
                .object(target.index)
                .is_some_and(|object| object.active || asked_to_sink(object, Sink::Press))
        });
        if let Some(takes) = takes {
            targets.truncate(takes + 1);
        }
        (targets, takes.is_some())
    }

    /// The targets that something the mouse does comes to, and whether the interface
    /// takes it from the game. As in Studio:
    ///
    /// - A press stops at a button, and the first button's at a text box, whatever their
    ///   `Active`. The wheel stops at a frame it can scroll; one with no room leaves it
    ///   to what it is in.
    /// - What else is `Active`, and the box being typed in, lets it on to what is under it
    ///   in its own layer, and takes it from the layers below and from the game.
    /// - On a `SurfaceGui` only what a press stops at takes anything.
    ///
    /// It also stops at an `InputSink` that says so.
    pub(crate) fn comes_to(&self, targets: Vec<Target>, act: Act) -> (Vec<Target>, bool) {
        let mut found = Vec::new();
        let mut shut_below = None;
        let mut taken = false;
        // The frame with no room that only what it is in may scroll for.
        let mut inside = None;
        for target in targets {
            let at = target.index;
            let Some(object) = self.tree.object(at) else {
                continue;
            };
            let layer = self.tree.get(at).layer;
            if shut_below.is_some_and(|shut| shut != layer) {
                break;
            }
            if inside.is_some_and(|inside| !self.is_in(inside, at)) {
                continue;
            }
            found.push(target);
            let least = match act {
                Act::Press(_) => Sink::Press,
                Act::Move | Act::Wheel => Sink::All,
            };
            let stops = match act {
                Act::Press(MouseButton::Left) => matches!(object.kind, Kind::Button | Kind::Box),
                Act::Press(_) => object.kind == Kind::Button,
                Act::Move => false,
                Act::Wheel => self.wheel_axis(at).is_some() || self.turned_by_wheel(at).is_some(),
            };
            if stops || asked_to_sink(object, least) {
                return (found, true);
            }
            if act == Act::Wheel && object.scroll.as_deref().is_some_and(|s| s.enabled) {
                taken = true;
                inside = Some(at);
            }
            let on_surface = matches!(self.tree.layer(layer).kind, LayerKind::Surface { .. });
            let typed_in = self.focused() == Some(target.id);
            if (object.active || typed_in) && !on_surface {
                taken = true;
                shut_below = Some(layer);
            }
        }
        (found, taken)
    }

    /// Whether an object is somewhere in another.
    fn is_in(&self, mut index: usize, other: usize) -> bool {
        while let Some(owner) = self.tree.owner(index) {
            if owner == other {
                return true;
            }
            index = owner;
        }
        false
    }

    /// Which way the wheel scrolls an object: down if it can, or else across.
    fn wheel_axis(&self, index: usize) -> Option<usize> {
        let scroll = self.tree.object(index)?.scroll.as_deref()?;
        let reach = self.tree.get(index).canvas.reach();
        [1, 0]
            .into_iter()
            .find(|axis| scroll.enabled && scroll.ways[*axis] && reach[*axis] > 0.01)
    }

    /// The `UIPageLayout` in an object that the wheel turns.
    fn turned_by_wheel(&self, index: usize) -> Option<InstanceId> {
        let (id, layout) = self.tree.get(index).parts.layout.as_ref()?;
        matches!(layout.what, LayoutKind::Page { wheel: true, .. }).then_some(*id)
    }

    /// The targets a click acts on: one on a `SurfaceGui` too far away is the held
    /// tool's.
    pub(crate) fn past_tools(&self, mut targets: Vec<Target>) -> Vec<Target> {
        targets.retain(|target| {
            let layer = self.tree.get(target.index).layer;
            !self.tree.layer(layer).yields
        });
        targets
    }

    /// The first button among the targets.
    pub(crate) fn button(&self, targets: &[Target]) -> Option<(Target, bool)> {
        targets.iter().find_map(|target| {
            let object = self.tree.object(target.index)?;
            (object.kind == Kind::Button).then_some((*target, object.active))
        })
    }

    pub(crate) fn set_state(&mut self, id: InstanceId, state: State) {
        if let Some(index) = self.tree.find(id) {
            if self.tree.get(index).state != state {
                self.tree.get_mut(index).state = state;
                self.tree.moods.push(id);
                let object = self.tree.object(index);
                let Some(object) = object.filter(|object| object.kind == Kind::Button) else {
                    return;
                };
                let effect = match state {
                    State::Idle => None,
                    State::Hover => object.haptics[0],
                    State::Press => object.haptics[1],
                };
                self.input.haptics.extend(effect);
                self.tree.repaint(index);
            }
        }
    }

    /// The `HapticEffect`s that buttons call for since the last call.
    pub fn take_haptics(&mut self) -> Vec<InstanceId> {
        std::mem::take(&mut self.input.haptics)
    }

    /// Tells that a button was activated, and counts it.
    pub(crate) fn activate(&mut self, id: InstanceId, fires: &mut Vec<Fire>) {
        let count = match self.input.clicks {
            Some((last, count, age)) if last == id && age <= AGAIN => count + 1,
            _ => 0,
        };
        self.input.clicks = Some((id, count, 0.0));
        fires.push(fire(id, "Activated", Carries::Activated));
    }

    /// How many times in quick succession the button last activated had been before:
    /// what its `Activated` tells beside the input.
    pub fn click_count(&self) -> i64 {
        self.input.clicks.map_or(0, |(_, count, _)| count)
    }

    /// What waited to be told, as time goes on.
    pub(crate) fn pass(&mut self, seconds: f32) -> Vec<Fire> {
        if let Some((_, _, age)) = &mut self.input.clicks {
            *age += seconds;
        }
        std::mem::take(&mut self.input.waiting)
    }

    /// Shows, for scripts, that the pointer is on what is no button.
    fn mind(&mut self, targets: &[Target]) {
        let now: Vec<InstanceId> = targets
            .iter()
            .filter(|target| {
                self.tree
                    .object(target.index)
                    .is_some_and(|object| object.kind != Kind::Button)
            })
            .map(|target| target.id)
            .collect();
        let before = std::mem::replace(&mut self.input.minded, now.clone());
        for old in before.into_iter().filter(|old| !now.contains(old)) {
            self.set_state(old, State::Idle);
        }
        for id in now {
            let state = if self.input.held_on.contains(&id) {
                State::Press
            } else {
                State::Hover
            };
            self.set_state(id, state);
        }
    }

    /// Whether the pointer is on a button.
    pub fn is_on_button(&self) -> bool {
        self.input.lit.is_some()
    }

    /// Shows which button the pointer is on.
    fn light(&mut self, targets: &[Target]) {
        self.mind(targets);
        let button = self.button(targets).map(|(target, _)| target.id);
        let held = self.input.pressed[0];
        // While a button is held no other lights up.
        let lit = match held {
            Some(held) => Some(held).filter(|held| button == Some(*held)),
            None => button,
        };
        if let Some(old) = self.input.lit.filter(|old| lit != Some(*old)) {
            self.set_state(old, State::Idle);
        }
        if let Some(new) = lit {
            let state = if held.is_some() {
                State::Press
            } else {
                State::Hover
            };
            self.set_state(new, state);
        }
        self.input.lit = lit;
    }

    /// Tells what the pointer came onto and what it left.
    fn cross(&mut self, targets: &[Target], point: [f32; 2], fires: &mut Vec<Fire>) {
        let now: Vec<InstanceId> = targets.iter().map(|target| target.id).collect();
        let before = std::mem::replace(&mut self.input.over, now.clone());
        for old in before.iter().filter(|old| !now.contains(old)) {
            fires.push(fire(*old, "MouseLeave", Carries::Point(point)));
            fires.push(fire(*old, "InputEnded", Carries::Pointer(InputPhase::End)));
        }
        for new in now.iter().filter(|new| !before.contains(new)) {
            fires.push(fire(*new, "MouseEnter", Carries::Point(point)));
            fires.push(fire(
                *new,
                "InputBegan",
                Carries::Pointer(InputPhase::Begin),
            ));
        }
    }

    /// The pointer as scripts see it: from below the top bar.
    fn point(&self) -> [f32; 2] {
        let [x, y] = self.input.pointer.unwrap_or_default();
        [x, y - INSET]
    }

    /// Looks again at what is under a pointer that has not moved: a page may have
    /// opened under it.
    pub fn look_again(&mut self, blocked: Blocked) -> Vec<Fire> {
        let mut fires = Vec::new();
        if let Some(pixel) = self.input.pointer {
            let targets = self.hearing(pixel, blocked);
            let (heard, _) = self.comes_to(targets.clone(), Act::Move);
            self.cross(&heard, self.point(), &mut fires);
            let (reached, _) = self.comes_to(targets, Act::Press(MouseButton::Left));
            self.light(&reached);
        }
        fires
    }

    /// The pointer moved to a pixel of the window.
    pub fn pointer_moved(
        &mut self,
        model: &mut DataModel,
        pixel: [f32; 2],
        blocked: Blocked,
    ) -> Response {
        self.input.pointer = Some(pixel);
        let mut response = Response::default();
        let targets = self.hearing(pixel, blocked);
        let (heard, taken) = self.comes_to(targets.clone(), Act::Move);
        if let Some(drag) = self.input.drag {
            self.drag(model, drag);
            response.sunk = true;
        }
        if self.hauls(Hand::Mouse) {
            response.sunk = true;
            self.haul_mouse(model, &mut response.fires);
        }
        let point = self.point();
        self.cross(&heard, point, &mut response.fires);
        for target in &heard {
            let fires = &mut response.fires;
            fires.push(fire(target.id, "MouseMoved", Carries::Point(point)));
            fires.push(fire(target.id, "InputChanged", Carries::Input));
        }
        self.select_to(model);
        response.sunk |= taken;
        let (reached, _) = self.comes_to(targets, Act::Press(MouseButton::Left));
        self.light(&reached);
        response
    }

    /// The mouse was taken from the interface: it is locked for turning the camera.
    pub fn pointer_gone(&mut self) -> Vec<Fire> {
        let mut fires = Vec::new();
        self.cross(&[], self.point(), &mut fires);
        self.light(&[]);
        self.let_loose(Hand::Mouse, self.point(), &mut fires);
        self.input.pointer = None;
        fires
    }

    /// A mouse button went down where the pointer is.
    pub fn button_down(
        &mut self,
        model: &mut DataModel,
        button: MouseButton,
        shift: bool,
        blocked: Blocked,
    ) -> Response {
        let mut response = Response::default();
        self.by_finger = false;
        let Some(pixel) = self.input.pointer else {
            return response;
        };
        let nth = number(button);
        let left = button == MouseButton::Left;
        let mut targets = self.hearing(pixel, blocked);
        if left {
            targets = self.past_tools(targets);
        }
        if left && self.grab(model, &targets) {
            self.leave(false, &mut response.fires);
            self.tell_left(model);
            self.input.kept[nth] = true;
            response.sunk = true;
            return response;
        }
        let dragged = if left {
            let under = self.under(pixel, blocked);
            self.draggable(&self.past_tools(under), false)
        } else {
            None
        };
        let (reached, sunk) = self.comes_to(targets, Act::Press(button));
        // The game never hears the end of a press on the engine's own interface.
        self.input.kept[nth] = sunk
            && reached.last().is_some_and(|target| {
                let layer = self.tree.get(target.index).layer;
                self.tree.layer(layer).core
            });
        response.sunk = sunk;
        self.input.told[nth] = reached.iter().map(|target| target.id).collect();
        if left {
            let typed = reached.last().filter(|target| {
                self.tree
                    .object(target.index)
                    .is_some_and(|object| object.kind == Kind::Box)
            });
            match typed.copied() {
                Some(target) => self.press_box(model, target, shift, &mut response.fires),
                None => self.leave(false, &mut response.fires),
            }
            self.tell_left(model);
        }
        if let Some((target, _)) = self.button(&reached) {
            self.input.pressed[nth] = Some(target.id);
            let signal = match button {
                MouseButton::Left => Some("MouseButton1Down"),
                MouseButton::Right => Some("MouseButton2Down"),
                MouseButton::Middle | MouseButton::Back => None,
            };
            if let Some(signal) = signal {
                let point = Carries::Point(self.point());
                response.fires.push(fire(target.id, signal, point));
            }
        }
        for target in &reached {
            response
                .fires
                .push(fire(target.id, "InputBegan", Carries::Input));
        }
        if left {
            self.input.held_on.clone_from(&self.input.told[nth]);
        }
        if let Some(index) = dragged {
            if let Some(point) = self.point_in(self.tree.get(index).layer) {
                let hand = Hand::Mouse;
                self.take_hold(hand, index, point, told(pixel), &mut response.fires);
                self.input.kept[nth] = true;
                response.sunk = true;
            }
        }
        self.light(&reached);
        response
    }

    /// A mouse button came up.
    pub fn button_up(&mut self, button: MouseButton, blocked: Blocked) -> Response {
        let nth = number(button);
        let mut response = Response {
            sunk: std::mem::take(&mut self.input.kept[nth]),
            ..Response::default()
        };
        if button == MouseButton::Left {
            self.end_select();
            self.input.held_on.clear();
            self.let_loose(Hand::Mouse, self.point(), &mut response.fires);
            if self.input.drag.take().is_some() {
                return response;
            }
        }
        let pressed = self.input.pressed[nth].take();
        let held = std::mem::take(&mut self.input.told[nth]);
        let ended = |id: InstanceId| fire(id, "InputEnded", Carries::Input);
        let Some(pixel) = self.input.pointer else {
            response.fires.extend(held.into_iter().map(ended));
            return response;
        };
        let mut targets = self.hearing(pixel, blocked);
        if button == MouseButton::Left {
            targets = self.past_tools(targets);
        }
        let (reached, sunk) = self.comes_to(targets, Act::Press(button));
        response.sunk |= sunk;
        let signals = match button {
            MouseButton::Left => Some(("MouseButton1Up", "MouseButton1Click")),
            MouseButton::Right => Some(("MouseButton2Up", "MouseButton2Click")),
            MouseButton::Middle | MouseButton::Back => None,
        };
        if let (Some((target, active)), Some((up, click))) = (self.button(&reached), signals) {
            let id = target.id;
            let clicked = pressed == Some(id);
            if clicked {
                response.fires.push(fire(id, click, Carries::Nothing));
            }
            if clicked && button == MouseButton::Right {
                let second = fire(id, "SecondaryActivated", Carries::Input);
                response.fires.push(second);
            }
            let point = Carries::Point(self.point());
            response.fires.push(fire(id, up, point));
            if clicked && active && button == MouseButton::Left {
                self.activate(id, &mut response.fires);
            }
        }
        // What was told of the press is told of its end, wherever that is.
        let over = if held.is_empty() {
            reached.iter().map(|target| target.id).collect()
        } else {
            held
        };
        response.fires.extend(over.into_iter().map(ended));
        self.light(&reached);
        response
    }

    /// The wheel turned, `turned` notches away from the user.
    pub fn wheel(&mut self, model: &mut DataModel, turned: f32, blocked: Blocked) -> Response {
        let mut response = Response::default();
        let Some(pixel) = self.input.pointer else {
            return response;
        };
        let targets = self.hearing(pixel, blocked);
        let (heard, taken) = self.comes_to(targets, Act::Wheel);
        response.sunk = taken;
        let point = Carries::Point(self.point());
        let signal = if turned > 0.0 {
            "MouseWheelForward"
        } else {
            "MouseWheelBackward"
        };
        for target in &heard {
            let fires = &mut response.fires;
            fires.push(fire(target.id, signal, point));
            fires.push(fire(target.id, "InputChanged", Carries::Input));
        }
        for target in &heard {
            let index = target.index;
            let scroll = self.tree.object(index).and_then(|o| o.scroll.as_deref());
            if let (Some(axis), Some(scroll)) = (self.wheel_axis(index), scroll) {
                let mut to = scroll.position;
                to[axis] -= turned * NOTCH;
                self.scroll_to(model, index, to);
                break;
            }
            if let Some(id) = self.turned_by_wheel(index) {
                let to = if turned > 0.0 {
                    Turn::Previous
                } else {
                    Turn::Next
                };
                response.fires.extend(self.turn_page(model, id, to));
                break;
            }
        }
        response
    }

    /// The mouse goes on dragging what it holds.
    fn haul_mouse(&mut self, model: &mut DataModel, fires: &mut Vec<Fire>) {
        let Some(layer) = self.haul_layer(Hand::Mouse) else {
            return;
        };
        if let Some(point) = self.point_in(layer) {
            self.haul_to(model, Hand::Mouse, point, self.point(), fires);
        }
    }

    /// Scrolls a frame, no further than its canvas reaches.
    pub(crate) fn scroll_to(&mut self, model: &mut DataModel, index: usize, to: [f32; 2]) {
        let node = self.tree.get(index);
        let reach = node.canvas.reach();
        let to = [0, 1].map(|axis| to[axis].clamp(0.0, reach[axis]));
        let _ = model.set(node.id, "CanvasPosition", Value::Vector2(to));
        self.follow(model);
    }

    /// Takes hold of a scroll bar if the pointer is on one: its thumb, or a place on
    /// its track, to which the thumb jumps.
    fn grab(&mut self, model: &mut DataModel, targets: &[Target]) -> bool {
        let (reached, _) = self.comes_to(targets.to_vec(), Act::Press(MouseButton::Left));
        // Whatever is over the bar in its own frame does not cover it.
        let framed = |mut index: usize| loop {
            if self
                .tree
                .object(index)
                .is_some_and(|object| object.kind == Kind::Scrolling)
            {
                return Some(index);
            }
            index = self.tree.owner(index)?;
        };
        let mut frame = reached.first().and_then(|target| framed(target.index));
        let Some(first) = targets.first() else {
            return false;
        };
        while let Some(index) = frame {
            let place = self.tree.get(index).place;
            let own = turn(first.point, place.centre(), -place.rotation);
            let bars = self.bars(index);
            for (axis, bar) in bars.into_iter().enumerate() {
                let Some(bar) = bar.filter(|bar| holds(bar.track, own)) else {
                    continue;
                };
                let length = bar.thumb[axis + 2] - bar.thumb[axis];
                let grip = if holds(bar.thumb, own) {
                    own[axis] - bar.thumb[axis]
                } else {
                    length / 2.0
                };
                let drag = Drag {
                    frame: self.tree.get(index).id,
                    axis,
                    grip,
                };
                self.input.drag = Some(drag);
                self.drag(model, drag);
                return true;
            }
            frame = self.tree.owner(index).and_then(framed);
        }
        false
    }

    /// Moves the canvas so that the thumb held is under the pointer.
    fn drag(&mut self, model: &mut DataModel, drag: Drag) {
        let Some(index) = self.tree.find(drag.frame) else {
            self.input.drag = None;
            return;
        };
        let node = self.tree.get(index);
        let Some(point) = self.point_in(node.layer) else {
            return;
        };
        let own = turn(point, node.place.centre(), -node.place.rotation);
        let axis = drag.axis;
        let Some(bar) = self.bars(index)[axis] else {
            return;
        };
        let room =
            (bar.track[axis + 2] - bar.track[axis]) - (bar.thumb[axis + 2] - bar.thumb[axis]);
        if room <= 0.0 {
            return;
        }
        let share = (own[axis] - drag.grip - bar.track[axis]) / room;
        let mut to = node.canvas.position;
        to[axis] = share.clamp(0.0, 1.0) * node.canvas.reach()[axis];
        self.scroll_to(model, index, to);
    }

    /// The pointer in the pixels of a layer, whether or not it is on it.
    pub(crate) fn point_in(&self, layer: usize) -> Option<[f32; 2]> {
        self.pixel_in(self.input.pointer?, layer)
    }

    /// A pixel of the window in the pixels of a layer.
    pub(crate) fn pixel_in(&self, pixel: [f32; 2], layer: usize) -> Option<[f32; 2]> {
        match self.tree.layer(layer).place {
            Where::Screen { offset } => Some([pixel[0] - offset[0], pixel[1] - offset[1]]),
            Where::Nowhere => None,
            place => meet(&place, self.view.ray(pixel)?).map(|(point, _)| point),
        }
    }
}
