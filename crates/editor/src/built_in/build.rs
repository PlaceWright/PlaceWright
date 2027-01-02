//! The tools that move, turn and resize what is selected by handles in the view. What is
//! under the pointer and has no handle is selected and dragged as with the select tool.
//!
//! Each handle has a letter beside it and a name, and is come to with Tab: then the arrow
//! keys do what a drag would, a step at a time.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{vec2, Align2, CornerRadius, Key, Modifiers, Pos2, Rect, Role, Sense, Shape, Stroke};
use egui::{Response, StrokeKind, WidgetInfo};
use placewright_core::model::pivot;
use placewright_core::part::PartShape;
use placewright_core::value::vector::{add as plus, cross, direction, dot, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use super::select;
use crate::building::{own_box, Group};
use crate::commands::Edit;
use crate::handles::{along_line, on_plane, snap, turn};
use crate::icons::Icon;
use crate::pick::Ray;
use crate::registry::{Adding, ViewTool};
use crate::state::State;
use crate::theme::Use;
use crate::view::ViewInput;

/// How far from the middle a handle is, in points, and how large what takes the pointer is.
const REACH: f32 = 84.0;
const GRIP: f32 = 24.0;

/// A handle whose line is shorter than this on the screen is pulled towards the eye, and can
/// not be pulled by the pointer.
const SHORTEST: f32 = 14.0;

/// The smallest a side of a part is made.
const LEAST_SIDE: f32 = 0.05;

/// The steps of the arrow keys while there are none for the pointer, in studs and degrees.
const KEY_STEPS: [f32; 2] = [0.1, 1.0];

const LETTERS: [&str; 3] = ["X", "Y", "Z"];
const COLOURS: [Use; 3] = [Use::AxisX, Use::AxisY, Use::AxisZ];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Does {
    Move,
    Turn,
    Resize,
}

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    for (id, name, about, icon, does) in [
        (
            "move",
            "Move",
            "Drag a handle to move what is selected along it. Shift moves without steps, or \
             with them while they are off",
            Icon::Move,
            Does::Move,
        ),
        (
            "resize",
            "Resize",
            "Drag a handle to move that side. Ctrl moves the other side too, and Shift keeps \
             the shape",
            Icon::Resize,
            Does::Resize,
        ),
        (
            "turn",
            "Turn",
            "Drag a handle to turn what is selected about that way. Shift turns without steps, \
             or with them while they are off",
            Icon::Turn,
            Does::Turn,
        ),
    ] {
        to.tool(ViewTool {
            id: id.to_owned(),
            name: name.to_owned(),
            about: about.to_owned(),
            icon,
            run: {
                let kept = RefCell::new(None);
                Rc::new(move |view, state| {
                    select::run(view, state);
                    run(view, state, does, &mut kept.borrow_mut());
                })
            },
        })?;
    }
    Ok(())
}

/// What the handles are of, and where they are.
struct Grips {
    group: Group,
    /// Their middle, and which way each goes.
    at: CFrame,
    /// How far the box they are on reaches from its middle.
    half: [f32; 3],
    /// The part, where it is one part alone.
    part: Option<InstanceId>,
}

impl Grips {
    fn of(model: &DataModel, ids: &[InstanceId], does: Does, own_axes: bool) -> Option<Grips> {
        let group = Group::of(model, ids)?;
        let (last, _) = *group.all.last()?;
        let alone = (group.all.len() == 1).then_some(last);
        let part = alone.filter(|id| model.is_a(*id, "BasePart") == Ok(true));
        let world = CFrame {
            position: group.middle,
            ..CFrame::IDENTITY
        };
        let (at, half) = match (does, alone) {
            (Does::Resize, Some(id)) => {
                let (at, size) = own_box(model, id);
                (at, size.map(|side| side / 2.0))
            }
            (Does::Resize, None) => (world, group.half),
            (_, alone) => {
                let own = pivot(model, last);
                let position = alone.map_or(group.middle, |_| own.position);
                let turned = if own_axes { own } else { world };
                (CFrame { position, ..turned }, [0.0; 3])
            }
        };
        Some(Grips {
            group,
            at,
            half,
            part,
        })
    }

    fn way(&self, axis: usize) -> [f32; 3] {
        [
            self.at.right_vector(),
            self.at.up_vector(),
            self.at.back_vector(),
        ][axis]
    }
}

/// One of the handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Handle {
    does: Does,
    axis: usize,
    ahead: bool,
}

impl Handle {
    fn name(self) -> String {
        let letter = LETTERS[self.axis];
        let sign = if self.ahead { "+" } else { "-" };
        match self.does {
            Does::Move => format!("Move along {sign}{letter}"),
            Does::Resize => format!("Resize {sign}{letter}"),
            Does::Turn if self.ahead => format!("Turn about {letter}"),
            Does::Turn => format!("Turn about {letter}, other side"),
        }
    }

    fn step(self) -> &'static str {
        match self.does {
            Does::Move => "Move",
            Does::Turn => "Turn",
            Does::Resize => "Resize",
        }
    }

    /// Which way the handle is from the middle.
    fn out(self, grips: &Grips) -> [f32; 3] {
        let axis = match self.does {
            Does::Turn => (self.axis + 1) % 3,
            _ => self.axis,
        };
        scale(grips.way(axis), if self.ahead { 1.0 } else { -1.0 })
    }

    /// Where the handle is in the world.
    fn place(self, grips: &Grips, reach: f32) -> [f32; 3] {
        let far = match self.does {
            Does::Resize => grips.half[self.axis] + reach * 0.25,
            _ => reach,
        };
        plus(grips.at.position, scale(self.out(grips), far))
    }

    /// How far along or about its way the pointer is, in studs or degrees.
    fn measure(self, grips: &Grips, ray: Ray, reach: f32) -> Option<f32> {
        if self.does != Does::Turn {
            return along_line(ray, grips.at.position, self.out(grips));
        }
        let axis = grips.way(self.axis);
        let looks = direction(ray.1)?;
        if dot(looks, axis).abs() < 0.15 {
            // The ring is a line from here: how far along it, as if it were rolled.
            let edge = self.place(grips, reach);
            let along = along_line(ray, edge, cross(axis, self.out(grips)))?;
            return Some((along / reach).to_degrees());
        }
        let out = sub(on_plane(ray, grips.at.position, axis)?, grips.at.position);
        let across = [1, 2].map(|n| dot(out, grips.way((self.axis + n) % 3)));
        Some(across[1].atan2(across[0]).to_degrees())
    }
}

/// How much a handle is pulled, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pull {
    far: f32,
    /// Both sides are moved, of what is resized.
    both: bool,
    /// What is resized keeps its shape.
    even: bool,
}

/// A handle the pointer holds.
struct Pulled {
    handle: Handle,
    grips: Rc<Grips>,
    /// What was measured where it was taken hold of.
    from: f32,
    reach: f32,
    done: Option<Pull>,
}

/// What the handles were last made from.
struct Kept {
    key: (u64, u64, u64, Does, bool),
    grips: Option<Rc<Grips>>,
}

fn grips(state: &State, does: Does, kept: &mut Option<Kept>) -> Option<Rc<Grips>> {
    let document = state.document.as_ref()?;
    let own = state.preferences.own_axes;
    let key = (
        document.serial(),
        document.revision(),
        state.selection.revision(),
        does,
        own,
    );
    if let Some(kept) = kept.as_ref().filter(|kept| kept.key == key) {
        return kept.grips.clone();
    }
    let grips = Grips::of(document.model(), state.selection.ids(), does, own).map(Rc::new);
    *kept = Some(Kept {
        key,
        grips: grips.clone(),
    });
    grips
}

fn run(view: &ViewInput<'_>, state: &mut State, does: Does, kept: &mut Option<Kept>) {
    if !state.can_change() {
        return;
    }
    // While one is held the handles are where the pointer has brought them.
    let held = match state.held.take() {
        Some(held) => match held.downcast::<Pulled>() {
            Ok(pulled) => Some(pulled),
            Err(other) => {
                state.held = Some(other);
                return;
            }
        },
        None => None,
    };
    if let Some(pulled) = held.filter(|_| state.is_changing()) {
        return pull(view, state, *pulled);
    }
    let Some(grips) = grips(state, does, kept) else {
        return;
    };
    let Some(reach) = view.shown.studs(grips.at.position, REACH) else {
        return;
    };
    if does == Does::Turn {
        rings(view, state, &grips, reach);
    }
    for axis in 0..3 {
        for ahead in [true, false] {
            let handle = Handle { does, axis, ahead };
            show(view, state, &grips, handle, reach);
        }
    }
}

/// Where a handle is in the window. `None` where it is behind the camera, or goes so nearly
/// towards it that there is nothing to pull.
fn seen(view: &ViewInput<'_>, grips: &Grips, handle: Handle, reach: f32) -> Option<[Pos2; 2]> {
    let middle = view.shown.point(grips.at.position)?;
    let tip = view.shown.point(handle.place(grips, reach))?;
    let from = match handle.does {
        Does::Resize => {
            let side = scale(handle.out(grips), grips.half[handle.axis]);
            view.shown.point(plus(grips.at.position, side))?
        }
        _ => middle,
    };
    let long = view.shown.line([
        grips.at.position,
        plus(grips.at.position, scale(handle.out(grips), reach)),
    ])?;
    let hides = handle.does != Does::Turn && long[0].distance(long[1]) < SHORTEST;
    (!hides).then_some([from, tip])
}

fn show(view: &ViewInput<'_>, state: &mut State, grips: &Rc<Grips>, handle: Handle, reach: f32) {
    let Some(ends) = seen(view, grips, handle, reach) else {
        return;
    };
    let id = view.ui.scope_id().with(("handle", handle));
    let room = Rect::from_center_size(ends[1], vec2(GRIP, GRIP));
    let response = view.ui.interact(room, id, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, handle.name()));
    let marked = response.hovered() || response.has_focus();
    paint(view, state, handle, ends, marked);
    if response.hovered() {
        view.ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if response.has_focus() {
        keys(view, state, grips, handle, &response);
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        let from = view.ui.input(|input| input.pointer.press_origin());
        let from = from.and_then(|at| view.shown.ray(at));
        let from = from.and_then(|ray| handle.measure(grips, ray, reach));
        if let Some(from) = from.filter(|_| state.begin(handle.step())) {
            let pulled = Pulled {
                handle,
                grips: Rc::clone(grips),
                from,
                reach,
                done: None,
            };
            pull(view, state, pulled);
        }
    }
    if !response.dragged() {
        response.on_hover_text(handle.name());
    }
}

/// Does as much as the pointer has pulled.
fn pull(view: &ViewInput<'_>, state: &mut State, mut pulled: Pulled) {
    let (pointer, modifiers) = view.ui.input(|i| (i.pointer.latest_pos(), i.modifiers));
    let (handle, grips) = (pulled.handle, Rc::clone(&pulled.grips));
    let resizes = handle.does == Does::Resize;
    let [studs, degrees] = state.steps(modifiers.shift && !resizes);
    let measured = pointer
        .and_then(|at| view.shown.ray(at))
        .and_then(|ray| handle.measure(&grips, ray, pulled.reach));
    if let Some(measured) = measured {
        let mut far = measured - pulled.from;
        if handle.does == Does::Turn {
            // The nearest to where it was, so that it can go round more than once.
            let was = pulled.done.map_or(0.0, |done| done.far);
            far += 360.0 * ((was - far) / 360.0).round();
            far = snap(far, degrees);
        } else {
            far = snap(far, studs);
        }
        let to = Pull {
            far,
            both: resizes && modifiers.command,
            even: resizes && modifiers.shift,
        };
        if pulled.done != Some(to) {
            pulled.done = Some(to);
            state.edit_anew(handle.step(), |edit| does(edit, &grips, handle, to));
        }
    }
    let far = pulled.done.map_or(0.0, |done| done.far);
    follow(view, state, &pulled, far);
    view.ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    state.held = Some(Box::new(pulled));
}

/// The handle held, drawn where it is now, and how far it was pulled.
fn follow(view: &ViewInput<'_>, state: &State, pulled: &Pulled, far: f32) {
    let (handle, grips) = (pulled.handle, &pulled.grips);
    let middle = grips.at.position;
    let (place, words) = match handle.does {
        Does::Turn => {
            let by = turn(grips.way(handle.axis), far);
            let out = by.vector_to_world(handle.out(grips));
            (
                plus(middle, scale(out, pulled.reach)),
                format!("{}\u{b0}", crate::properties::number(far.into())),
            )
        }
        _ => (
            plus(
                handle.place(grips, pulled.reach),
                scale(handle.out(grips), far),
            ),
            format!("{} studs", crate::properties::number(far.into())),
        ),
    };
    if handle.does == Does::Turn {
        ring(view, state, grips, handle.axis, pulled.reach, true);
    }
    let Some(from) = view.shown.point(middle) else {
        return;
    };
    let Some(tip) = view.shown.point(place) else {
        return;
    };
    paint(view, state, handle, [from, tip], true);
    let painter = view.ui.painter();
    let font = egui::FontId::proportional(12.5);
    let text = painter.layout_no_wrap(words, font, state.colour(Use::Text));
    let at = Align2::LEFT_BOTTOM.anchor_size(tip + vec2(16.0, -14.0), text.size());
    painter.rect_filled(
        at.expand2(vec2(6.0, 3.0)),
        CornerRadius::same(4),
        state.colour(Use::MarkGround),
    );
    painter.galley(at.min, text, state.colour(Use::Text));
}

fn keys(
    view: &ViewInput<'_>,
    state: &mut State,
    grips: &Grips,
    handle: Handle,
    response: &Response,
) {
    let ours = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..egui::EventFilter::default()
    };
    let id = response.id;
    view.ui
        .memory_mut(|memory| memory.set_focus_lock_filter(id, ours));
    let pressed = |key: Key| {
        view.ui
            .input_mut(|input| input.consume_key(Modifiers::NONE, key))
    };
    let more = pressed(Key::ArrowUp) || pressed(Key::ArrowRight);
    let less = pressed(Key::ArrowDown) || pressed(Key::ArrowLeft);
    if more == less {
        return;
    }
    let steps = state.steps(false);
    let kind = usize::from(handle.does == Does::Turn);
    let step = match steps[kind] > 0.0 {
        true => steps[kind],
        false => KEY_STEPS[kind],
    };
    let to = Pull {
        far: if more { step } else { -step },
        both: false,
        even: false,
    };
    state.edit(handle.step(), |edit| does(edit, grips, handle, to));
}

/// Does what a handle pulled so far does, from how things were.
fn does(edit: &mut Edit<'_>, grips: &Grips, handle: Handle, pull: Pull) -> Result<(), String> {
    let out = handle.out(grips);
    match handle.does {
        Does::Move => grips.group.move_by(edit, scale(out, pull.far)),
        Does::Turn => {
            let by = turn(grips.way(handle.axis), pull.far);
            grips.group.turn_by(edit, grips.at.position, &by)
        }
        Does::Resize => match grips.part {
            Some(part) => resize_part(edit, grips, part, handle, pull),
            None => resize_all(edit, grips, handle, pull),
        },
    }
}

fn resize_part(
    edit: &mut Edit<'_>,
    grips: &Grips,
    part: InstanceId,
    handle: Handle,
    pull: Pull,
) -> Result<(), String> {
    let model = edit.model();
    let Ok(Value::Vector3(was)) = model.get(part, "Size") else {
        return Ok(());
    };
    let shape = PartShape::of(model, part);
    let axis = handle.axis;
    let more = pull.far * if pull.both { 2.0 } else { 1.0 };
    let held = shape.extent(was)[axis];
    let long = (held + more).max(LEAST_SIDE);
    let mut size = was;
    for side in 0..3 {
        // A ball is as wide every way, and a cylinder every way across it.
        let same = match shape {
            PartShape::Ball => true,
            PartShape::Cylinder => side == axis || (axis > 0 && side > 0),
            _ => side == axis,
        };
        if same {
            size[side] = long;
        } else if pull.even {
            size[side] = (was[side] * long / held.max(LEAST_SIDE)).max(LEAST_SIDE);
        }
    }
    let shift = if pull.both { 0.0 } else { (long - held) / 2.0 };
    let position = plus(grips.at.position, scale(handle.out(grips), shift));
    edit.set(part, "Size", Value::Vector3(size))?;
    let at = CFrame {
        position,
        ..grips.at
    };
    edit.set(part, "CFrame", Value::CFrame(at))
}

/// Models and several things are made larger or smaller every way alike, as a model can be no
/// other way.
fn resize_all(
    edit: &mut Edit<'_>,
    grips: &Grips,
    handle: Handle,
    pull: Pull,
) -> Result<(), String> {
    let long = grips.half[handle.axis] * 2.0;
    if long <= 0.0 {
        return Ok(());
    }
    let more = pull.far * if pull.both { 2.0 } else { 1.0 };
    let times = ((long + more) / long).max(0.01);
    let back = if pull.both { 0.0 } else { long / 2.0 };
    let still = sub(grips.at.position, scale(handle.out(grips), back));
    let away = |from: [f32; 3]| plus(still, scale(sub(from, still), times));
    for (id, was) in &grips.group.all {
        if edit.model().is_a(*id, "BasePart") == Ok(true) {
            let model = edit.model();
            let (Ok(Value::Vector3(size)), Ok(Value::CFrame(at))) =
                (model.get(*id, "Size"), model.get(*id, "CFrame"))
            else {
                continue;
            };
            let size = size.map(|side| (side * times).max(LEAST_SIDE));
            edit.set(*id, "Size", Value::Vector3(size))?;
            let position = away(at.position);
            edit.set(*id, "CFrame", Value::CFrame(CFrame { position, ..at }))?;
        } else {
            let now = placewright_core::scale::scale(edit.model(), *id);
            edit.scale_to(*id, now * times)?;
            let position = away(was.position);
            edit.pivot_to(*id, CFrame { position, ..*was })?;
        }
    }
    Ok(())
}

/// Draws a handle: what it does is in its shape, and which way in its letter.
fn paint(view: &ViewInput<'_>, state: &State, handle: Handle, ends: [Pos2; 2], marked: bool) {
    let painter = view.ui.painter();
    let colour = state.colour(COLOURS[handle.axis]);
    let ground = state.colour(Use::MarkGround);
    let [from, tip] = ends;
    let wide = if marked { 3.5 } else { 2.0 };
    let way = (tip - from).normalized();
    if handle.does != Does::Turn {
        painter.line_segment([from, tip], Stroke::new(wide + 1.5, ground));
        painter.line_segment([from, tip], Stroke::new(wide, colour));
    }
    let large = if marked { 8.5 } else { 7.0 };
    let edge = Stroke::new(
        1.5,
        if marked {
            state.colour(Use::Text)
        } else {
            ground
        },
    );
    match handle.does {
        Does::Move => {
            let side = way.rot90() * large * 0.8;
            let back = tip - way * large;
            let points = vec![tip + way * large, back + side, back - side];
            painter.add(Shape::convex_polygon(points, colour, edge));
        }
        Does::Turn => {
            painter.circle(tip, large, colour, edge);
        }
        Does::Resize => {
            let square = Rect::from_center_size(tip, egui::Vec2::splat(large * 1.8));
            let round = CornerRadius::same(2);
            painter.rect(square, round, colour, edge, StrokeKind::Middle);
        }
    }
    if handle.ahead {
        let letter = LETTERS[handle.axis];
        let font = crate::screens::style::semibold(12.0);
        let strong = state.colour(Use::Text);
        let text = painter.layout_no_wrap(letter.to_owned(), font, strong);
        let out = match way == egui::Vec2::ZERO {
            true => vec2(0.0, -1.0),
            false => way,
        };
        let at = Rect::from_center_size(tip + out * 21.0, text.size());
        painter.circle_filled(at.center(), 8.5, ground);
        painter.galley(at.min, text, strong);
    }
}

fn rings(view: &ViewInput<'_>, state: &State, grips: &Grips, reach: f32) {
    for axis in 0..3 {
        ring(view, state, grips, axis, reach, false);
    }
}

/// Draws the ring something is turned about, its far half fainter.
fn ring(view: &ViewInput<'_>, state: &State, grips: &Grips, axis: usize, reach: f32, marked: bool) {
    const PARTS: u32 = 48;
    let middle = grips.at.position;
    let eye = view.shown.camera.transform.position;
    let at = |n: u32| {
        let (high, along) = (std::f32::consts::TAU * n as f32 / PARTS as f32).sin_cos();
        let out = plus(
            scale(grips.way((axis + 1) % 3), along),
            scale(grips.way((axis + 2) % 3), high),
        );
        scale(out, reach)
    };
    let colour = state.colour(COLOURS[axis]);
    for n in 0..PARTS {
        let out = at(n);
        let far = dot(out, sub(eye, middle)) < 0.0;
        let colour = if far {
            colour.gamma_multiply(0.4)
        } else {
            colour
        };
        if let Some(ends) = view
            .shown
            .line([plus(middle, out), plus(middle, at(n + 1))])
        {
            let wide = if marked { 3.0 } else { 1.8 };
            view.ui
                .painter()
                .line_segment(ends, Stroke::new(wide, colour));
        }
    }
}
