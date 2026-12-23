//! What fingers do to the interface. Each finger presses and scrolls for itself, and
//! none leaves a pointer behind.

use placewright_core::input::TouchPhase;
use placewright_core::value::vector::{length, sub};
use placewright_core::{DataModel, InstanceId};

use crate::gesture::SLACK;
use crate::input::{fire, Target};
use crate::paging::Turn;
use crate::style::{Kind, LayoutKind};
use crate::tree::State;
use crate::{turn, Blocked, Carries, Fire, Gui, Response, INSET};

/// How much of its speed a canvas let go of keeps after a second, and the speed at which
/// it stops, in pixels a second.
const GLIDE: f32 = 0.05;
const REST: f32 = 10.0;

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
    pressed: Option<InstanceId>,
    /// The text box it came down on.
    boxed: Option<InstanceId>,
    sunk: bool,
    pull: Option<Pull>,
    /// The page layout it can turn.
    pages: Option<InstanceId>,
    /// Whether it went further than a press does.
    away: bool,
}

/// A canvas that goes on by itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    frame: InstanceId,
    speed: [f32; 2],
}

fn point(pixel: [f32; 2]) -> [f32; 2] {
    [pixel[0], pixel[1] - INSET]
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
            TouchPhase::Began => self.touch_began(id, pixel, blocked),
            TouchPhase::Moved => self.touch_moved(model, id, pixel, blocked),
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.touch_ended(model, id, pixel, phase == TouchPhase::Ended, blocked)
            }
        }
    }

    /// The objects a press at a pixel reaches, the uppermost first, and whether the last
    /// of them takes it.
    pub fn pressed_at(&mut self, pixel: [f32; 2], blocked: Blocked) -> (Vec<InstanceId>, bool) {
        let targets = self.under(pixel, blocked);
        let (reached, sunk) = self.reached(targets);
        (reached.iter().map(|target| target.id).collect(), sunk)
    }

    fn touch_began(&mut self, id: u64, pixel: [f32; 2], blocked: Blocked) -> Response {
        let mut response = Response::default();
        let targets = self.under(pixel, blocked);
        for target in &targets {
            let enters = Carries::Point(point(pixel));
            response.fires.push(fire(target.id, "MouseEnter", enters));
        }
        let over = targets.iter().map(|target| target.id).collect();
        let (reached, sunk) = self.reached(targets);
        for target in &reached {
            let began = fire(target.id, "InputBegan", Carries::Input);
            response.fires.push(began);
        }
        let pull = self.pull(&reached);
        if let Some(pull) = pull {
            self.input.glides.retain(|glide| glide.frame != pull.frame);
        }
        let pages = self.pages_under(&reached);
        let boxed = reached.last().filter(|target| {
            self.tree
                .object(target.index)
                .is_some_and(|object| object.kind == Kind::Box && object.active)
        });
        let boxed = boxed.map(|target| target.id);
        if boxed.is_none() || boxed != self.focused() {
            self.leave(false, &mut response.fires);
        }
        let pressed = self.button(&reached).map(|(target, _)| target.id);
        if let Some(pressed) = pressed {
            let down = Carries::Point(point(pixel));
            let down = fire(pressed, "MouseButton1Down", down);
            response.fires.push(down);
            self.set_state(pressed, State::Press);
        }
        let sunk = sunk || pull.is_some() || pages.is_some();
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
            boxed,
            sunk,
            pull,
            pages,
            away: false,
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
                let ways = [0, 1].map(|axis| scroll.ways[axis] && reach[axis] > 0.01);
                if ways != [false; 2] {
                    return Some(Pull {
                        frame: node.id,
                        from: node.canvas.position,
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
        let targets = self.under(pixel, blocked);
        let mut finger = self.input.fingers[nth].clone();
        let step = sub(pixel, finger.now);
        let seconds = finger.since.max(1.0 / 240.0);
        finger.speed = step.map(|way| way / seconds);
        finger.since = 0.0;
        finger.now = pixel;
        let total = sub(pixel, finger.start);
        if length(total) > SLACK && !finger.away {
            finger.away = true;
            // A finger that scrolls presses nothing.
            if finger.pull.is_some() || finger.pages.is_some() {
                if let Some(pressed) = finger.pressed.take() {
                    self.set_state(pressed, State::Idle);
                }
            }
        }
        let place = Carries::Point(point(pixel));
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
        let mut to = self.tree.get(index).canvas.position;
        for axis in [0, 1] {
            if pull.ways[axis] {
                to[axis] = pull.from[axis] - own[axis];
            }
        }
        self.scroll_to(model, index, to);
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
        let place = Carries::Point(point(pixel));
        let targets = self.under(pixel, blocked);
        let (reached, _) = self.reached(targets);
        for target in &reached {
            let ended = fire(target.id, "InputEnded", Carries::Input);
            response.fires.push(ended);
        }
        if let Some(pressed) = finger.pressed {
            self.set_state(pressed, State::Idle);
        }
        let button = self.button(&reached).filter(|_| whole);
        if let Some((target, active)) = button {
            if finger.pressed.is_some() || !finger.away {
                let up = fire(target.id, "MouseButton1Up", place);
                response.fires.push(up);
            }
            if finger.pressed == Some(target.id) {
                let click = fire(target.id, "MouseButton1Click", Carries::Nothing);
                response.fires.push(click);
                if active {
                    let told = fire(target.id, "Activated", Carries::Activated);
                    response.fires.push(told);
                }
            }
        }
        if let Some(boxed) = finger.boxed.filter(|_| whole && !finger.away) {
            let target = reached.last().filter(|target| target.id == boxed);
            if let Some(target) = target.copied() {
                self.press_box(model, target, false, &mut response.fires);
                self.end_select();
            }
        }
        for old in &finger.over {
            response.fires.push(fire(*old, "MouseLeave", place));
        }
        if finger.away && whole {
            self.let_go(model, &finger, &mut response.fires);
        }
        response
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

    /// Moves on the canvases that were let go of.
    pub fn glide(&mut self, model: &mut DataModel, seconds: f32) {
        for finger in &mut self.input.fingers {
            finger.since += seconds;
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
            for axis in [0, 1] {
                glide.speed[axis] *= GLIDE.powf(seconds);
                if to[axis] <= 0.0 || to[axis] >= reach[axis] {
                    glide.speed[axis] = 0.0;
                }
            }
            if length(glide.speed) > REST {
                self.input.glides.push(glide);
            }
        }
    }
}
