//! The handles in the world: `Handles`, `ArcHandles` and the handle adornments under the
//! pointer, what they tell when it comes, presses and pulls, and what it takes from the
//! game. What is there to press is what was last drawn, which whoever draws it says.

use std::cell::{Cell, RefCell};

use placewright_core::adorn::{Grip, Handle, HandleDepth};
use placewright_core::input::{InputEvent, MouseButton, TouchPhase};
use placewright_core::value::vector::{along, cross, dot, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::world::Filter;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::Response;

use crate::camera::{lens, Lens};
use crate::runtime::signal::fire;
use crate::runtime::Shared;
use crate::world::camera::current;

/// How far behind a surface, in studs, a handle that lies on it still counts as before it.
const ON_SURFACE: f32 = 0.03;

/// A pull is not measured while its axis is seen so nearly end on, or its ring edge on.
const TOO_FLAT: f32 = 1e-3;

/// A handle of an adornment.
type Held = (InstanceId, Grip);

/// The handles, and what the pointer does with them.
#[derive(Default)]
pub(crate) struct HandleState {
    shown: RefCell<Vec<Handle>>,
    /// The one under the pointer.
    over: Cell<Option<Held>>,
    /// The one being pulled.
    pull: Cell<Option<Pull>>,
    /// Whether the last press was of a handle, and is not over.
    pressed: Cell<bool>,
    /// Whether there is a pointer: a mouse that has moved, or a finger that is down.
    there: Cell<bool>,
    /// The finger that is the pointer.
    finger: Cell<Option<u64>>,
}

impl HandleState {
    pub(crate) fn show(&self, handles: Vec<Handle>) {
        self.shown.replace(handles);
    }
}

/// A handle being pulled, by where it was as it was pressed: a script that moves the part as
/// it is pulled does not change what the pull is measured by.
#[derive(Clone, Copy, Debug)]
struct Pull {
    held: Held,
    at: CFrame,
    /// Where on it the pointer was: how far along its axis, or how far round and out.
    /// None until it can be told.
    start: Option<[f32; 2]>,
    /// How far round it was last, and how far it has gone in all.
    last: f32,
    turned: f32,
}

/// A line of sight: where from, and which way, of length 1.
type Sight = ([f32; 3], [f32; 3]);

impl Pull {
    /// Where the pointer is on what is pulled.
    fn place(&self, (from, way): Sight) -> Option<[f32; 2]> {
        let axis = self.at.look_vector();
        let apart = sub(self.at.position, from);
        let toward = dot(axis, way);
        if let Grip::Face(_) = self.held.1 {
            // The point of the axis nearest the line of sight.
            let square = 1.0 - toward * toward;
            if square < TOO_FLAT {
                return None;
            }
            let on_axis = (toward * dot(way, apart) - dot(axis, apart)) / square;
            let before = dot(way, apart) + on_axis * toward;
            return (before > 0.0).then_some([on_axis, 0.0]);
        }
        // Where the line of sight meets the plane the ring lies in.
        if toward.abs() < TOO_FLAT {
            return None;
        }
        let away = dot(axis, apart) / toward;
        if away <= 0.0 {
            return None;
        }
        let out = sub(along(from, way, away), self.at.position);
        let right = self.at.right_vector();
        let round = dot(out, cross(axis, right)).atan2(dot(out, right));
        Some([round, length(out)])
    }

    /// What `MouseDrag` tells with the pointer here, if that can be told.
    fn moved(&mut self, sight: Sight) -> Option<Vec<Value>> {
        let now = self.place(sight)?;
        let start = *self.start.get_or_insert_with(|| {
            self.last = now[0];
            now
        });
        let number = |n: f32| Value::Number(f64::from(n));
        Some(match self.held.1 {
            Grip::Ring(_) => {
                let half = std::f32::consts::PI;
                let by = (now[0] - self.last + half).rem_euclid(half * 2.0) - half;
                self.last = now[0];
                self.turned += by;
                vec![number(self.turned), number(now[1] - start[1])]
            }
            _ => vec![number(now[0] - start[0])],
        })
    }
}

/// Tells of something that happened to a handle, first which of the adornment's it is.
fn tell(shared: &Shared, (id, grip): Held, signal: &str, more: Vec<Value>) {
    let mut args = match grip {
        Grip::Whole => Vec::new(),
        Grip::Face(face) => vec![Value::enum_item("NormalId", face)],
        Grip::Ring(axis) => vec![Value::enum_item("Axis", axis)],
    };
    args.extend(more);
    fire(shared, id, signal, &args);
}

fn sight(shared: &Shared, model: &DataModel) -> Option<(Lens, Sight)> {
    let lens = lens(shared, model, current(model)?);
    Some((lens, lens.ray(shared.input.position.get(), 0.0)))
}

/// How far along a line of sight it meets a triangle that faces it.
fn meets([a, b, c]: [[f32; 3]; 3], (from, way): Sight) -> Option<f32> {
    let (one, two) = (sub(b, a), sub(c, a));
    let across = cross(way, two);
    let size = dot(one, across);
    // Below 0 it is seen from behind.
    if size <= f32::MIN_POSITIVE {
        return None;
    }
    let apart = sub(from, a);
    let u = dot(apart, across);
    let beside = cross(apart, one);
    let v = dot(way, beside);
    if u < 0.0 || v < 0.0 || u + v > size {
        return None;
    }
    let away = dot(two, beside) / size;
    (away > 0.0).then_some(away)
}

/// How far along a line of sight it comes within a line's half width of it, as wide as that
/// is in the picture there.
fn passes(
    lens: &Lens,
    (start, end, pixels): ([f32; 3], [f32; 3], f32),
    (from, way): Sight,
) -> Option<f32> {
    let line = sub(end, start);
    let apart = sub(start, from);
    let (long, toward) = (dot(line, line), dot(line, way));
    let square = long - toward * toward;
    let share = if square > long * 1e-6 {
        (toward * dot(way, apart) - dot(line, apart)) / square
    } else {
        0.0
    };
    let nearest = along(start, line, share.clamp(0.0, 1.0));
    let away = dot(sub(nearest, from), way);
    let off = length(sub(nearest, along(from, way, away)));
    (away > 0.0 && off <= lens.pixel_at(nearest) * pixels / 2.0).then_some(away)
}

/// The handle seen under the pointer: the uppermost of those that lie on everything, else
/// the nearest that nothing solid hides.
fn under(shared: &Shared) -> Option<Held> {
    let shown = shared.handles.shown.borrow();
    if shown.is_empty() {
        return None;
    }
    let model = shared.model.borrow();
    let (lens, sight) = sight(shared, &model)?;
    let mut wall = None;
    // Which layer it lies in, the higher over the lower, and how far away it is.
    let mut best: Option<(i32, f32, Held)> = None;
    for handle in shown.iter() {
        let solid = handle.triangles.iter().filter_map(|at| meets(*at, sight));
        let lines = handle.lines.iter();
        let lines = lines.filter_map(|line| passes(&lens, *line, sight));
        let Some(away) = solid.chain(lines).min_by(f32::total_cmp) else {
            continue;
        };
        let layer = match handle.depth {
            HandleDepth::OnTop(order) => order.max(0).saturating_add(1),
            _ => 0,
        };
        let beaten = best
            .is_some_and(|(other, nearer, _)| other > layer || other == layer && nearer <= away);
        if beaten {
            continue;
        }
        if handle.depth == HandleDepth::Hidden {
            let wall = *wall.get_or_insert_with(|| solid_before(shared, &model, sight));
            if away > wall + ON_SURFACE {
                continue;
            }
        }
        best = Some((layer, away, (handle.id, handle.grip)));
    }
    // One may have been destroyed since it was drawn.
    best.map(|(.., held)| held)
        .filter(|(id, _)| model.is_destroyed(*id) == Ok(false))
}

/// How far it is to the first thing that hides what is behind it. What can be seen through
/// does not.
fn solid_before(shared: &Shared, model: &DataModel, (from, way): Sight) -> f32 {
    /// In studs.
    const REACH: f32 = 10_000.0;
    let clear = |part: InstanceId| {
        let of = model.read(part);
        let clear = |name| of.number_or_infinite(name, 0.0) > 0.0;
        clear("Transparency")
            || clear("LocalTransparencyModifier")
            || of.item_name("Material").as_deref() == Some("ForceField")
    };
    let filter = Filter::past(&clear, true);
    let world = shared.world.host();
    world
        .and_then(|world| world.cast(model, from, scale(way, REACH), &filter))
        .map_or(f32::INFINITY, |hit| hit.distance)
}

/// Whether the interface takes what is pressed where the pointer is.
fn is_covered(shared: &Shared) -> bool {
    let at = shared.input.position.get();
    super::gui::with(shared, |gui, _, blocked| gui.pressed_at(at, blocked).1)
}

/// Tells what the pointer left and what it came onto. One that is pulled stays the one the
/// pointer is on.
fn look(shared: &Shared) {
    let state = &shared.handles;
    if state.pull.get().is_some() {
        return;
    }
    let before = state.over.get();
    if before.is_none() && state.shown.borrow().is_empty() {
        return;
    }
    let mut now = state.there.get().then(|| under(shared)).flatten();
    if now.is_some() && is_covered(shared) {
        now = None;
    }
    if before == now {
        return;
    }
    state.over.set(now);
    if let Some(held) = before {
        tell(shared, held, "MouseLeave", Vec::new());
    }
    if let Some(held) = now {
        tell(shared, held, "MouseEnter", Vec::new());
    }
}

/// Looks for what came under a pointer that stands still.
pub(super) fn look_again(shared: &Shared) {
    look(shared);
}

/// The pointer is somewhere else.
fn moved(shared: &Shared) {
    let state = &shared.handles;
    state.there.set(true);
    look(shared);
    let Some(mut pull) = state.pull.get() else {
        return;
    };
    let sight = sight(shared, &shared.model.borrow()).map(|(_, sight)| sight);
    let said = sight.and_then(|sight| pull.moved(sight));
    state.pull.set(Some(pull));
    if let Some(said) = said {
        tell(shared, pull.held, "MouseDrag", said);
    }
}

/// The pointer presses. Says whether it was on a handle.
fn press(shared: &Shared) -> bool {
    let state = &shared.handles;
    state.there.set(true);
    look(shared);
    let Some(held) = state.over.get() else {
        return false;
    };
    state.pressed.set(true);
    if held.1 != Grip::Whole {
        let at = {
            let shown = state.shown.borrow();
            let of = shown.iter().find(|of| (of.id, of.grip) == held);
            of.map(|of| of.at)
        };
        if let Some(at) = at {
            let mut pull = Pull {
                held,
                at,
                start: None,
                last: 0.0,
                turned: 0.0,
            };
            if let Some((_, sight)) = sight(shared, &shared.model.borrow()) {
                pull.moved(sight);
            }
            state.pull.set(Some(pull));
        }
    }
    tell(shared, held, "MouseButton1Down", Vec::new());
    true
}

/// The pointer lets go. A handle that was pulled is told wherever that is, and an adornment
/// if the pointer is on it. Says whether a handle had been pressed.
fn let_go(shared: &Shared) -> bool {
    let state = &shared.handles;
    let pulled = state.pull.take().map(|pull| pull.held);
    if pulled.is_none() {
        look(shared);
    }
    let whole = state.over.get().filter(|(_, grip)| *grip == Grip::Whole);
    if let Some(held) = pulled.or(whole) {
        tell(shared, held, "MouseButton1Up", Vec::new());
    }
    look(shared);
    state.pressed.take()
}

/// There is no pointer any more.
fn gone(shared: &Shared) {
    if shared.handles.pull.get().is_some() {
        let_go(shared);
    }
    shared.handles.pressed.set(false);
    shared.handles.there.set(false);
    look(shared);
}

/// Tells the handles of an event of the mouse, after the interface had it and said what it
/// took. The answer says what is left for the game.
pub(super) fn take(shared: &Shared, event: InputEvent, mut response: Response) -> Response {
    match event {
        InputEvent::MouseMove { .. } => moved(shared),
        InputEvent::MouseButtonDown(MouseButton::Left)
            if !response.sunk && !shared.input.is_pressed(MouseButton::Left) =>
        {
            response.sunk = press(shared);
        }
        InputEvent::MouseButtonUp(MouseButton::Left)
            if shared.input.is_pressed(MouseButton::Left) =>
        {
            response.sunk |= let_go(shared);
        }
        InputEvent::FocusLost | InputEvent::Menu(true) => gone(shared),
        _ => {}
    }
    response
}

/// Tells the handles of a finger, which is to them what the mouse is if it was the `first`
/// on the screen.
pub(super) fn touch(
    shared: &Shared,
    id: u64,
    first: bool,
    phase: TouchPhase,
    position: [f32; 2],
    mut response: Response,
) -> Response {
    let finger = &shared.handles.finger;
    if first && phase == TouchPhase::Began {
        finger.set(Some(id));
    }
    if finger.get() != Some(id) {
        return response;
    }
    shared.input.position.set(position);
    match phase {
        TouchPhase::Began if !response.sunk => response.sunk = press(shared),
        TouchPhase::Began => {}
        TouchPhase::Moved => moved(shared),
        TouchPhase::Ended => response.sunk |= let_go(shared),
        TouchPhase::Cancelled => {}
    }
    if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        finger.set(None);
        gone(shared);
    }
    response
}
