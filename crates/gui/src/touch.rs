//! What fingers do to the interface. Each finger presses and scrolls for itself, and
//! none leaves a pointer behind.

use placewright_core::input::{MouseButton, TouchPhase};
use placewright_core::value::vector::{length, sub};
use placewright_core::{DataModel, InstanceId};

use crate::drag::{told, Hand};
use crate::gesture::{HOLD, SLACK};
use crate::input::{fire, Act, Input, Target};
use crate::paging::Turn;
use crate::style::{Kind, LayoutKind};
use crate::tree::State;
use crate::{turn, Blocked, Carries, Fire, Gui, Response};

/// How much of its speed a canvas let go of keeps after a second, and the speed at which
/// it stops, in pixels a second.
const GLIDE: f32 = 0.05;
const REST: f32 = 10.0;

/// How much of a finger's way past the end of a canvas the canvas goes at first, and how
/// quickly it comes back when let go of, a second.
const GIVE: f32 = 0.55;
const RETURN: f32 = 12.0;

/// How far a canvas is drawn past its end by a finger that went `way` past it, seen
/// through a window this long: less and less the further it goes, and never the window's
/// length.
fn stretched(way: f32, window: f32) -> f32 {
    let window = window.max(1.0);
    way.signum() * (1.0 - 1.0 / (way.abs() * GIVE / window + 1.0)) * window
}

/// How far past the end the finger is for a canvas drawn so far.
fn unstretched(drawn: f32, window: f32) -> f32 {
    let window = window.max(1.0);
    let share = (drawn.abs() / window).min(0.99);
    drawn.signum() * (1.0 / (1.0 - share) - 1.0) * window / GIVE
}

/// What a finger holds of a scrolling frame.
#[derive(Clone, Copy, Debug)]
struct Pull {
    frame: InstanceId,
    /// Where the canvas was when the finger came down.
    from: [f32; 2],
    /// Which ways it can be scrolled.
    ways: [bool; 2],
}

/// A finger on the screen.
#[derive(Clone, Debug)]
pub(crate) struct Finger {
    id: u64,
    start: [f32; 2],
    now: [f32; 2],
    /// The time since it last moved, and how fast it does, in pixels a second.
    since: f32,
    speed: [f32; 2],
    over: Vec<InstanceId>,
    /// The uppermost button it came down on, and every one a tap clicks: those with
    /// `Active` off let it on to the next.
    pressed: Option<InstanceId>,
    clicks: Vec<InstanceId>,
    /// Whether a button was told `MouseButton1Down`.
    down: bool,
    /// The text box it came down on.
    boxed: Option<InstanceId>,
    sunk: bool,
    pull: Option<Pull>,
    /// The page layout it can turn.
    pages: Option<InstanceId>,
    /// Whether it went further than a press does.
    away: bool,
    /// How long it has been down, until its press was told as a long one.
    held: Option<f32>,
    /// What else than a button it is held on.
    minded: Vec<InstanceId>,
}

/// A canvas drawn past its end, on its way back.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spring {
    frame: InstanceId,
    speed: [f32; 2],
}

/// A canvas that goes on by itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    frame: InstanceId,
    speed: [f32; 2],
}

impl Input {
    /// How fast a canvas goes on by itself.
    pub(crate) fn canvas_speed(&self, frame: InstanceId) -> [f32; 2] {
        let glide = self.glides.iter().find(|glide| glide.frame == frame);
        let spring = self.springs.iter().find(|spring| spring.frame == frame);
        [0, 1].map(|axis| {
            glide.map_or(0.0, |glide| glide.speed[axis])
                + spring.map_or(0.0, |spring| spring.speed[axis])
        })
    }

    /// Stops it. One drawn past its end still comes back.
    pub(crate) fn rest_canvas(&mut self, frame: InstanceId) {
        self.glides.retain(|glide| glide.frame != frame);
        for spring in self.springs.iter_mut().filter(|s| s.frame == frame) {
            spring.speed = [0.0; 2];
        }
    }
}

impl Gui {
    /// Something happened to a finger, at a pixel of the window.
    pub fn touch(
        &mut self,
        model: &mut DataModel,
        id: u64,
        phase: TouchPhase,
        pixel: [f32; 2],
        blocked: Blocked,
    ) -> Response {
        match phase {
            TouchPhase::Began => {
                let response = self.touch_began(id, pixel, blocked);
                self.tell_left(model);
                response
            }
            TouchPhase::Moved => self.touch_moved(model, id, pixel, blocked),
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.touch_ended(model, id, pixel, phase == TouchPhase::Ended, blocked)
            }
        }
    }

    /// The objects a press at a pixel reaches, the uppermost first, and whether the last
    /// of them takes it.
    pub fn pressed_at(&mut self, pixel: [f32; 2], blocked: Blocked) -> (Vec<InstanceId>, bool) {
        let targets = self.hearing(pixel, blocked);
        let (reached, sunk) = self.reached(targets);
        (reached.iter().map(|target| target.id).collect(), sunk)
    }

    /// Whether the interface takes what the mouse, or a finger if that was last used,
    /// presses at a pixel.
    pub fn is_taken_at(&mut self, pixel: [f32; 2], blocked: Blocked) -> bool {
        if self.by_finger {
            return self.pressed_at(pixel, blocked).1;
        }
        let targets = self.hearing(pixel, blocked);
        self.comes_to(targets, Act::Press(MouseButton::Left)).1
    }

    /// The button told `MouseButton1Down` and `MouseButton1Up` of a finger. As in Studio
    /// that goes through an `Active` frame in its layer, which a click does not, and
    /// through any text box.
    fn button_for_finger(&self, targets: &[Target]) -> Option<InstanceId> {
        let mut targets = targets.to_vec();
        targets.retain(|target| {
            let object = self.tree.object(target.index);
            object.is_some_and(|object| object.kind != Kind::Box)
        });
        let (found, _) = self.comes_to(targets, Act::Press(MouseButton::Left));
        self.button(&found).map(|(target, _)| target.id)
    }

    /// The buttons among the targets, and whether each is `Active`.
    fn buttons(&self, targets: &[Target]) -> Vec<(InstanceId, bool)> {
        let one = |target: &Target| self.button(std::slice::from_ref(target));
        let found = targets.iter().filter_map(one);
        found.map(|(target, active)| (target.id, active)).collect()
    }

    fn touch_began(&mut self, id: u64, pixel: [f32; 2], blocked: Blocked) -> Response {
        let mut response = Response::default();
        self.by_finger = true;
        let under = self.under(pixel, blocked);
        let hauled = self.draggable(&self.past_tools(under), true);
        let targets = self.hearing(pixel, blocked);
        let targets = self.past_tools(targets);
        for target in &targets {
            let enters = Carries::Point(told(pixel));
            response.fires.push(fire(target.id, "MouseEnter", enters));
        }
        let over = targets.iter().map(|target| target.id).collect();
        let down = self.button_for_finger(&targets);
        if let Some(down) = down {
            let at = Carries::Point(told(pixel));
            response.fires.push(fire(down, "MouseButton1Down", at));
        }
        let (reached, sunk) = self.reached(targets);
        for target in &reached {
            let began = fire(target.id, "InputBegan", Carries::Input);
            response.fires.push(began);
        }
        if let Some(index) = hauled {
            let layer = self.tree.get(index).layer;
            if let Some(at) = self.pixel_in(pixel, layer) {
                let hand = Hand::Finger(id);
                self.take_hold(hand, index, at, told(pixel), &mut response.fires);
            }
        }
        let free = hauled.is_none();
        let pull = self.pull(&reached).filter(|_| free);
        if let Some(pull) = pull {
            self.input.glides.retain(|glide| glide.frame != pull.frame);
            self.input
                .springs
                .retain(|spring| spring.frame != pull.frame);
        }
        let pages = self.pages_under(&reached).filter(|_| free);
        let minded: Vec<InstanceId> = reached
            .iter()
            .filter(|target| {
                self.tree
                    .object(target.index)
                    .is_some_and(|object| object.kind != Kind::Button)
            })
            .map(|target| target.id)
            .collect();
        for id in &minded {
            self.set_state(*id, State::Press);
        }
        let boxed = reached.last().filter(|target| {
            self.tree
                .object(target.index)
                .is_some_and(|object| object.kind == Kind::Box && object.active)
        });
        let boxed = boxed.map(|target| target.id);
        if boxed.is_none() || boxed != self.focused() {
            self.leave(false, &mut response.fires);
        }
        let clicks: Vec<InstanceId> = self.buttons(&reached).iter().map(|(id, _)| *id).collect();
        let pressed = clicks.first().copied();
        if let Some(pressed) = pressed {
            self.set_state(pressed, State::Press);
        }
        let sunk = sunk || pull.is_some() || pages.is_some() || !free;
        response.sunk = sunk;
        self.input.fingers.retain(|finger| finger.id != id);
        self.input.fingers.push(Finger {
            id,
            start: pixel,
            now: pixel,
            since: 0.0,
            speed: [0.0; 2],
            over,
            pressed,
            clicks,
            down: down.is_some(),
            boxed,
            sunk,
            pull,
            pages,
            away: false,
            held: pressed.map(|_| 0.0),
            minded,
        });
        response
    }

    /// The scrolling frame a finger there would scroll.
    fn pull(&self, reached: &[Target]) -> Option<Pull> {
        let first = reached.first()?;
        let mut index = Some(first.index);
        while let Some(at) = index {
            let node = self.tree.get(at);
            let scroll = self.tree.object(at).and_then(|o| o.scroll.as_deref());
            if let Some(scroll) = scroll.filter(|scroll| scroll.enabled) {
                let reach = node.canvas.reach();
                let always = scroll.elastic == 1;
                let ways = [0, 1].map(|axis| scroll.ways[axis] && (always || reach[axis] > 0.01));
                if ways != [false; 2] {
                    return Some(Pull {
                        frame: node.id,
                        from: [0, 1].map(|axis| {
                            let past = unstretched(node.stretch[axis], node.canvas.window[axis]);
                            node.canvas.position[axis] + past
                        }),
                        ways,
                    });
                }
            }
            index = self.tree.owner(at);
        }
        None
    }

    /// The page layout a finger there would turn.
    fn pages_under(&self, reached: &[Target]) -> Option<InstanceId> {
        let mut index = reached.first().map(|target| target.index);
        while let Some(at) = index {
            if let Some((id, layout)) = &self.tree.get(at).parts.layout {
                if matches!(layout.what, LayoutKind::Page { touch: true, .. }) {
                    return Some(*id);
                }
            }
            index = self.tree.owner(at);
        }
        None
    }

    fn touch_moved(
        &mut self,
        model: &mut DataModel,
        id: u64,
        pixel: [f32; 2],
        blocked: Blocked,
    ) -> Response {
        let mut response = Response::default();
        let Some(nth) = self.input.fingers.iter().position(|f| f.id == id) else {
            return response;
        };
        let targets = self.hearing(pixel, blocked);
        let mut finger = self.input.fingers[nth].clone();
        let step = sub(pixel, finger.now);
        let seconds = finger.since.max(1.0 / 240.0);
        finger.speed = step.map(|way| way / seconds);
        finger.since = 0.0;
        finger.now = pixel;
        let total = sub(pixel, finger.start);
        if length(total) > SLACK && !finger.away {
            finger.away = true;
            finger.held = None;
            // A finger that scrolls presses nothing.
            if finger.pull.is_some() || finger.pages.is_some() {
                finger.clicks.clear();
                finger.down = false;
                if let Some(pressed) = finger.pressed.take() {
                    self.set_state(pressed, State::Idle);
                }
            }
        }
        let place = Carries::Point(told(pixel));
        let now: Vec<InstanceId> = targets.iter().map(|target| target.id).collect();
        let before = std::mem::replace(&mut finger.over, now.clone());
        for old in before.iter().filter(|old| !now.contains(old)) {
            response.fires.push(fire(*old, "MouseLeave", place));
        }
        for new in now.iter().filter(|new| !before.contains(new)) {
            response.fires.push(fire(*new, "MouseEnter", place));
        }
        for target in &targets {
            response.fires.push(fire(target.id, "MouseMoved", place));
            let changed = fire(target.id, "InputChanged", Carries::Input);
            response.fires.push(changed);
        }
        if let Some(pressed) = finger.pressed {
            let state = if now.contains(&pressed) {
                State::Press
            } else {
                State::Idle
            };
            self.set_state(pressed, state);
        }
        if let Some(pull) = finger.pull.filter(|_| finger.away) {
            self.pull_to(model, pull, total);
        }
        let hand = Hand::Finger(id);
        let at = self
            .haul_layer(hand)
            .and_then(|layer| self.pixel_in(pixel, layer));
        if let Some(at) = at {
            self.haul_to(model, hand, at, told(pixel), &mut response.fires);
        }
        response.sunk = finger.sunk;
        self.input.fingers[nth] = finger;
        response
    }

    /// Draws a canvas along with a finger that has come this far.
    fn pull_to(&mut self, model: &mut DataModel, pull: Pull, total: [f32; 2]) {
        let Some(index) = self.tree.find(pull.frame) else {
            return;
        };
        let own = turn(total, [0.0; 2], -self.tree.get(index).place.rotation);
        let canvas = self.tree.get(index).canvas;
        let scroll = self.tree.object(index).and_then(|o| o.scroll.as_deref());
        let elastic = scroll.is_some_and(|scroll| scroll.elastic != 2);
        let mut to = canvas.position;
        let mut stretch = [0.0; 2];
        for axis in [0, 1] {
            if pull.ways[axis] {
                to[axis] = pull.from[axis] - own[axis];
                let past = to[axis] - to[axis].clamp(0.0, canvas.reach()[axis]);
                if elastic {
                    stretch[axis] = stretched(past, canvas.window[axis]);
                }
            }
        }
        self.scroll_to(model, index, to);
        self.stretch(index, stretch);
    }

    /// Draws a canvas so far past its ends.
    fn stretch(&mut self, index: usize, by: [f32; 2]) {
        if self.tree.get(index).stretch != by {
            self.tree.get_mut(index).stretch = by;
            self.tree.disturb(index);
        }
    }

    fn touch_ended(
        &mut self,
        model: &mut DataModel,
        id: u64,
        pixel: [f32; 2],
        whole: bool,
        blocked: Blocked,
    ) -> Response {
        let mut response = Response::default();
        let Some(nth) = self.input.fingers.iter().position(|f| f.id == id) else {
            return response;
        };
        let finger = self.input.fingers.remove(nth);
        response.sunk = finger.sunk;
        let place = Carries::Point(told(pixel));
        self.let_loose(Hand::Finger(id), told(pixel), &mut response.fires);
        for id in &finger.minded {
            self.set_state(*id, State::Idle);
        }
        let targets = self.hearing(pixel, blocked);
        let targets = self.past_tools(targets);
        if let Some(pressed) = finger.pressed {
            self.set_state(pressed, State::Idle);
        }
        let up = self.button_for_finger(&targets);
        if let Some(up) = up.filter(|_| whole && (finger.down || !finger.away)) {
            response.fires.push(fire(up, "MouseButton1Up", place));
        }
        let (reached, _) = self.reached(targets);
        for (id, active) in self.buttons(&reached) {
            if !whole || !finger.clicks.contains(&id) {
                continue;
            }
            if active {
                let told = fire(id, "Activated", Carries::Activated);
                response.fires.push(told);
            }
            let click = fire(id, "MouseButton1Click", Carries::Nothing);
            response.fires.push(click);
        }
        for target in &reached {
            let ended = fire(target.id, "InputEnded", Carries::Input);
            response.fires.push(ended);
        }
        if let Some(boxed) = finger.boxed.filter(|_| whole && !finger.away) {
            let target = reached.last().filter(|target| target.id == boxed);
            if let Some(target) = target.copied() {
                self.press_box(model, target, false, &mut response.fires);
                self.end_select();
                self.tapped();
            }
        }
        for old in &finger.over {
            response.fires.push(fire(*old, "MouseLeave", place));
        }
        if finger.away && whole {
            self.let_go(model, &finger, &mut response.fires);
        }
        if let Some(pull) = finger.pull {
            self.spring_back(pull.frame, [0.0; 2]);
        }
        response
    }

    /// The fingers on the box being typed in are no taps when they leave.
    pub(crate) fn hold_box(&mut self) {
        let focused = self.focused();
        for finger in &mut self.input.fingers {
            finger.boxed = finger.boxed.filter(|boxed| Some(*boxed) != focused);
        }
    }

    /// A finger that scrolled or turned pages left.
    fn let_go(&mut self, model: &mut DataModel, finger: &Finger, fires: &mut Vec<Fire>) {
        if let Some(pull) = finger.pull {
            // One that came to rest leaves the canvas at rest.
            if finger.since < 0.1 {
                let turned = self
                    .tree
                    .find(pull.frame)
                    .map_or(0.0, |index| self.tree.get(index).place.rotation);
                let own = turn(finger.speed, [0.0; 2], -turned);
                let speed = [0, 1].map(|axis| if pull.ways[axis] { -own[axis] } else { 0.0 });
                self.input.glides.push(Glide {
                    frame: pull.frame,
                    speed,
                });
            }
            return;
        }
        let Some(layout) = finger.pages else {
            return;
        };
        let across = self.tree.find(layout).and_then(|index| {
            let owner = self.tree.owner(index)?;
            let (_, layout) = self.tree.get(owner).parts.layout.as_ref()?;
            Some(layout.axis)
        });
        let total = sub(finger.now, finger.start);
        let axis = across.unwrap_or(0).min(1);
        if total[axis].abs() > SLACK * 3.0 && total[axis].abs() > total[1 - axis].abs() {
            let to = if total[axis] < 0.0 {
                Turn::Next
            } else {
                Turn::Previous
            };
            fires.extend(self.turn_page(model, layout, to));
        }
    }

    /// Starts a canvas drawn past its ends, or that comes to one at a speed, on its way
    /// back.
    fn spring_back(&mut self, frame: InstanceId, speed: [f32; 2]) {
        let Some(index) = self.tree.find(frame) else {
            return;
        };
        if self.tree.get(index).stretch != [0.0; 2] || speed != [0.0; 2] {
            self.input.springs.retain(|spring| spring.frame != frame);
            self.input.springs.push(Spring { frame, speed });
        }
    }

    /// Tells the presses that became long ones.
    fn hold_fingers(&mut self, seconds: f32) {
        for finger in &mut self.input.fingers {
            finger.since += seconds;
            let (Some(held), Some(pressed)) = (&mut finger.held, finger.pressed) else {
                continue;
            };
            *held += seconds;
            if *held >= HOLD {
                finger.held = None;
                let second = fire(pressed, "SecondaryActivated", Carries::Input);
                self.input.waiting.push(second);
            }
        }
    }

    /// Moves on the canvases that were let go of, and what styles are changing.
    pub fn glide(&mut self, model: &mut DataModel, seconds: f32) {
        self.hold_fingers(seconds);
        self.tree.ease(model, seconds);
        for mut spring in std::mem::take(&mut self.input.springs) {
            let Some(index) = self.tree.find(spring.frame) else {
                continue;
            };
            // A spring that is damped just enough not to swing.
            let from = self.tree.get(index).stretch;
            let fade = (-RETURN * seconds).exp();
            let mut to = [0.0; 2];
            for axis in [0, 1] {
                let push = spring.speed[axis] + RETURN * from[axis];
                to[axis] = (from[axis] + push * seconds) * fade;
                spring.speed[axis] = (spring.speed[axis] - RETURN * push * seconds) * fade;
            }
            let rests = length(to) < 0.5 && length(spring.speed) < REST;
            self.stretch(index, if rests { [0.0; 2] } else { to });
            if !rests {
                self.input.springs.push(spring);
            }
        }
        let glides = std::mem::take(&mut self.input.glides);
        for mut glide in glides {
            let Some(index) = self.tree.find(glide.frame) else {
                continue;
            };
            let from = self.tree.get(index).canvas.position;
            let to = [0, 1].map(|axis| from[axis] + glide.speed[axis] * seconds);
            self.scroll_to(model, index, to);
            let reach = self.tree.get(index).canvas.reach();
            let scroll = self.tree.object(index).and_then(|o| o.scroll.as_deref());
            let elastic = scroll.is_some_and(|scroll| scroll.elastic != 2);
            let mut past = [0.0; 2];
            for axis in [0, 1] {
                glide.speed[axis] *= GLIDE.powf(seconds);
                if to[axis] <= 0.0 || to[axis] >= reach[axis] {
                    past[axis] = glide.speed[axis] * GIVE;
                    glide.speed[axis] = 0.0;
                }
            }
            if elastic && past != [0.0; 2] {
                self.spring_back(glide.frame, past);
            }
            if length(glide.speed) > REST {
                self.input.glides.push(glide);
            }
        }
    }
}
