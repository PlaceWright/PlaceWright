//! What the pointer does to the interface: which objects are under it, which of them
//! takes a press, scrolling, and what each is told.

use placewright_core::input::MouseButton;
use placewright_core::value::vector::length;
use placewright_core::{DataModel, InstanceId, Value};

use crate::drag::{told, Hand, Haul, Proposal};
use crate::paging::Turn;
use crate::style::{Kind, LayoutKind, Sink};
use crate::touch::{Finger, Glide, Spring};
use crate::tree::{State, Where};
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

#[derive(Debug, Default)]
pub(crate) struct Input {
    /// In the window's pixels, once it has been anywhere.
    pointer: Option<[f32; 2]>,
    /// What is under the pointer.
    pub(crate) over: Vec<InstanceId>,
    /// The button each mouse button went down on.
    pressed: [Option<InstanceId>; 4],
    /// Whether each press was the interface's.
    sunk: [bool; 4],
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

    /// The targets down to the first that takes a press for itself, and whether one
    /// does.
    pub(crate) fn reached(&self, targets: Vec<Target>) -> (Vec<Target>, bool) {
        self.reached_by(targets, Sink::Press)
    }

    /// The same of input that stops at objects whose sink takes at least `sink`.
    fn reached_by(&self, mut targets: Vec<Target>, sink: Sink) -> (Vec<Target>, bool) {
        let sink = targets.iter().position(|target| {
            self.tree
                .object(target.index)
                .is_some_and(|object| object.active || object.sink >= sink)
        });
        if let Some(sink) = sink {
            targets.truncate(sink + 1);
        }
        (targets, sink.is_some())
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
            (object.kind == Kind::Button && object.interactable).then_some((*target, object.active))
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
            let targets = self.under(pixel, blocked);
            self.cross(&targets, self.point(), &mut fires);
            let (reached, _) = self.reached(targets);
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
        let targets = self.under(pixel, blocked);
        if let Some(drag) = self.input.drag {
            self.drag(model, drag);
            response.sunk = true;
        }
        if self.hauls(Hand::Mouse) {
            response.sunk = true;
            self.haul_mouse(model, &mut response.fires);
        }
        let point = self.point();
        self.cross(&targets, point, &mut response.fires);
        for target in &targets {
            let fires = &mut response.fires;
            fires.push(fire(target.id, "MouseMoved", Carries::Point(point)));
            fires.push(fire(target.id, "InputChanged", Carries::Input));
        }
        self.select_to(model);
        response.sunk |= self.reached_by(targets.clone(), Sink::All).1;
        let (reached, _) = self.reached(targets);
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
        let mut targets = self.under(pixel, blocked);
        if button == MouseButton::Left {
            targets = self.past_tools(targets);
        }
        if button == MouseButton::Left && self.grab(model, &targets) {
            self.leave(false, &mut response.fires);
            self.tell_left(model);
            self.input.sunk[nth] = true;
            response.sunk = true;
            return response;
        }
        let left = button == MouseButton::Left;
        let dragged = left.then(|| self.draggable(&targets, false)).flatten();
        let (reached, sunk) = self.reached(targets);
        self.input.sunk[nth] = sunk;
        response.sunk = sunk;
        for target in &reached {
            response
                .fires
                .push(fire(target.id, "InputBegan", Carries::Input));
        }
        if button == MouseButton::Left {
            let typed = reached.last().filter(|target| {
                self.tree
                    .object(target.index)
                    .is_some_and(|object| object.kind == Kind::Box && object.active)
            });
            self.input.held_on = reached.iter().map(|target| target.id).collect();
            if let Some(index) = dragged {
                if let Some(point) = self.point_in(self.tree.get(index).layer) {
                    let hand = Hand::Mouse;
                    self.take_hold(hand, index, point, told(pixel), &mut response.fires);
                    self.input.sunk[nth] = true;
                    response.sunk = true;
                }
            }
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
        self.light(&reached);
        response
    }

    /// A mouse button came up.
    pub fn button_up(&mut self, button: MouseButton, blocked: Blocked) -> Response {
        let nth = number(button);
        let mut response = Response {
            sunk: std::mem::take(&mut self.input.sunk[nth]),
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
        let Some(pixel) = self.input.pointer else {
            return response;
        };
        let mut targets = self.under(pixel, blocked);
        if button == MouseButton::Left {
            targets = self.past_tools(targets);
        }
        let (reached, sunk) = self.reached(targets);
        response.sunk |= sunk;
        for target in &reached {
            response
                .fires
                .push(fire(target.id, "InputEnded", Carries::Input));
        }
        if let Some((target, active)) = self.button(&reached) {
            let (up, click) = match button {
                MouseButton::Left => ("MouseButton1Up", "MouseButton1Click"),
                MouseButton::Right => ("MouseButton2Up", "MouseButton2Click"),
                MouseButton::Middle | MouseButton::Back => {
                    self.light(&reached);
                    return response;
                }
            };
            let point = Carries::Point(self.point());
            response.fires.push(fire(target.id, up, point));
            if pressed == Some(target.id) {
                response
                    .fires
                    .push(fire(target.id, click, Carries::Nothing));
                match button {
                    MouseButton::Left if active => {
                        self.activate(target.id, &mut response.fires);
                    }
                    MouseButton::Right if active => {
                        let second = fire(target.id, "SecondaryActivated", Carries::Input);
                        response.fires.push(second);
                    }
                    _ => {}
                }
            }
        }
        self.light(&reached);
        response
    }

    /// The wheel turned, `turned` notches away from the user.
    pub fn wheel(&mut self, model: &mut DataModel, turned: f32, blocked: Blocked) -> Response {
        let mut response = Response::default();
        let Some(pixel) = self.input.pointer else {
            return response;
        };
        let targets = self.under(pixel, blocked);
        let point = Carries::Point(self.point());
        let signal = if turned > 0.0 {
            "MouseWheelForward"
        } else {
            "MouseWheelBackward"
        };
        for target in &targets {
            let fires = &mut response.fires;
            fires.push(fire(target.id, signal, point));
            fires.push(fire(target.id, "InputChanged", Carries::Input));
        }
        response.sunk = self.reached_by(targets.clone(), Sink::All).1;
        for target in &targets {
            let Some(object) = self.tree.object(target.index) else {
                continue;
            };
            let node = self.tree.get(target.index);
            if let Some(scroll) = object.scroll.as_deref().filter(|scroll| scroll.enabled) {
                let reach = node.canvas.reach();
                // Down if it can, or else across.
                let axis = [1, 0]
                    .into_iter()
                    .find(|axis| scroll.ways[*axis] && reach[*axis] > 0.01);
                if let Some(axis) = axis {
                    let mut to = scroll.position;
                    to[axis] -= turned * NOTCH;
                    self.scroll_to(model, target.index, to);
                    response.sunk = true;
                    break;
                }
            }
            if let Some((id, layout)) = &node.parts.layout {
                if matches!(layout.what, LayoutKind::Page { wheel: true, .. }) {
                    let to = if turned > 0.0 {
                        Turn::Previous
                    } else {
                        Turn::Next
                    };
                    let id = *id;
                    response.fires.extend(self.turn_page(model, id, to));
                    response.sunk = true;
                    break;
                }
            }
            if object.active || object.sink == Sink::All {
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
        let (reached, _) = self.reached(targets.to_vec());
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
