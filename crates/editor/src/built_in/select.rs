//! The tool that selects what is clicked in the view or has a box drawn round it, and the
//! marks round what is selected and what would be.

use std::collections::HashSet;
use std::rc::Rc;

use egui::{CornerRadius, PointerButton, Pos2, Rect, Stroke, StrokeKind};
use placewright_core::value::vector::{add as plus, dot, scale, sub};
use placewright_core::{DataModel, InstanceId, Value};

use crate::building::Group;
use crate::icons::Icon;
use crate::pick::{self, Ray};
use crate::registry::{Adding, ViewTool};
use crate::selection::{parts_of, Pick};
use crate::state::State;
use crate::theme::Use;
use crate::view::ViewInput;

/// The most things marked at once: more lines than these tell nothing.
const MOST_MARKED: usize = 300;

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    to.tool(ViewTool {
        id: "select".to_owned(),
        name: "Select".to_owned(),
        about:
            "Click a model, or with Alt a part of one, and drag it where it is to be; or drag a \
                box round several. Ctrl or \
                Shift adds to what is selected"
                .to_owned(),
        icon: Icon::Arrow,
        run: Rc::new(run),
    })
}

/// What is dragged over what is under the pointer.
struct Carried {
    group: Group,
    /// Where on them the pointer took hold.
    grabbed: [f32; 3],
    ray: Ray,
    to: Option<[f32; 3]>,
}

/// Drags the part under the pointer, with what else is selected if it is, over the surfaces
/// of the rest. Returns whether it does.
fn carry(view: &ViewInput<'_>, state: &mut State, alone: bool, more: bool) -> bool {
    let response = view.response;
    let pointer = |of: fn(&egui::PointerState) -> Option<Pos2>| view.ui.input(|i| of(&i.pointer));
    if response.drag_started_by(PointerButton::Primary) && state.can_change() {
        let from = pointer(egui::PointerState::press_origin);
        let part = from.and_then(|from| state.part_under(&view.shown, from));
        if let Some((from, part)) = from.zip(part) {
            take_hold(view, state, from, part, alone, more);
        }
    }
    let Some(held) = state.held.take() else {
        return false;
    };
    let mut carried = match held.downcast::<Carried>() {
        Ok(carried) => carried,
        Err(other) => {
            state.held = Some(other);
            return false;
        }
    };
    if !state.is_changing() {
        return false;
    }
    let at = pointer(egui::PointerState::latest_pos);
    let other = view.ui.input(|input| input.modifiers.shift);
    let [step, _] = state.steps(other);
    let ray = at.and_then(|at| view.shown.ray(at));
    let ray = ray.filter(|ray| *ray != carried.ray);
    if let Some((ray, document)) = ray.zip(state.document.as_ref()) {
        carried.ray = ray;
        let passes = |id: InstanceId| carried.group.parts.contains(&id);
        let hit = pick::first_at(document.model(), &state.surfaces, ray, &passes);
        if let Some(hit) = hit {
            // Where the middle would be over, with the pointer still at what it took hold of.
            let from = carried.group.middle;
            let held = sub(carried.grabbed, from);
            let beside = sub(held, scale(hit.faces, dot(held, hit.faces)));
            let on = sub(hit.at, beside);
            let to = carried.group.resting(on, hit.faces, from, step);
            if carried.to != Some(to) {
                carried.to = Some(to);
                let by = sub(to, from);
                state.edit_anew("Move", |edit| carried.group.move_by(edit, by));
            }
        }
    }
    view.ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    state.held = Some(carried);
    true
}

/// Selects what is dragged, if it is not, and takes hold of all that is.
fn take_hold(
    view: &ViewInput<'_>,
    state: &mut State,
    from: Pos2,
    part: InstanceId,
    alone: bool,
    more: bool,
) {
    let Some(document) = &state.document else {
        return;
    };
    let id = pick::picked(document.model(), part, alone);
    if !state.selection.contains(id) {
        let pick = if more { Pick::Toggle } else { Pick::Only };
        state.select_in_view(id, pick);
    }
    let Some(document) = &state.document else {
        return;
    };
    let model = document.model();
    let Some(ray) = view.shown.ray(from) else {
        return;
    };
    let hit = pick::part_at(model, &state.surfaces, ray);
    let Some(((_, away), group)) = hit.zip(Group::of(model, state.selection.ids())) else {
        return;
    };
    if state.begin("Move") {
        state.held = Some(Box::new(Carried {
            group,
            grabbed: plus(ray.0, scale(ray.1, away)),
            ray,
            to: None,
        }));
    }
}

/// A box being drawn round what is to be selected.
struct Drawn {
    from: Pos2,
}

/// Draws a box while the pointer is dragged from where no part is, and selects what is in it
/// once it lets go. Returns whether it does.
fn draw_box(view: &ViewInput<'_>, state: &mut State, alone: bool, more: bool) -> bool {
    let response = view.response;
    let pointer = |of: fn(&egui::PointerState) -> Option<Pos2>| view.ui.input(|i| of(&i.pointer));
    if response.drag_started_by(PointerButton::Primary) {
        let Some(from) = pointer(egui::PointerState::press_origin) else {
            return false;
        };
        if state.part_under(&view.shown, from).is_none() {
            state.held = Some(Box::new(Drawn { from }));
        }
    }
    let held = state.held.as_ref().and_then(|held| held.downcast_ref());
    let (Some(Drawn { from }), Some(to)) = (held, pointer(egui::PointerState::latest_pos)) else {
        return false;
    };
    let area = Rect::from_two_pos(*from, to).intersect(view.shown.rect);
    if response.drag_stopped() {
        select_within(view, state, area, alone, more);
        return true;
    }
    let line = Stroke::new(1.2, state.colour(Use::MarkSelected));
    let ground = state.colour(Use::MarkSelected).gamma_multiply(0.15);
    let round = CornerRadius::ZERO;
    view.ui
        .painter()
        .rect(area, round, ground, line, StrokeKind::Inside);
    true
}

/// Selects every part whose middle is in a box of the window, or the model it is of.
fn select_within(view: &ViewInput<'_>, state: &mut State, area: Rect, alone: bool, more: bool) {
    let Some(document) = &state.document else {
        return;
    };
    let model = document.model();
    let mut ids = match more {
        true => state.selection.ids().to_vec(),
        false => Vec::new(),
    };
    let mut known: HashSet<InstanceId> = ids.iter().copied().collect();
    let workspace = model.service("Workspace");
    let parts = workspace
        .into_iter()
        .flat_map(|workspace| parts_of(model, workspace));
    for part in parts {
        let is = |property: &str| model.get(part, property) == Ok(Value::Bool(true));
        if is("Locked") || model.is_a(part, "Terrain") == Ok(true) {
            continue;
        }
        let Some(round) = pick::part_bounds(model, part) else {
            continue;
        };
        let middle = view.shown.point(round.at.position);
        if middle.is_some_and(|middle| area.contains(middle)) {
            let id = pick::picked(model, part, alone);
            if known.insert(id) {
                ids.push(id);
            }
        }
    }
    state.selection.set(ids);
    state.reveal_selected();
}

/// Selects by clicks, by a box and by taking hold, and marks what is selected.
pub fn run(view: &ViewInput<'_>, state: &mut State) {
    let (alone, more) = view
        .ui
        .input(|i| (i.modifiers.alt, i.modifiers.command || i.modifiers.shift));
    let drawing = carry(view, state, alone, more) || draw_box(view, state, alone, more);
    let Some(document) = &state.document else {
        return;
    };
    let over = view
        .over
        .filter(|_| !drawing)
        .map(|part| pick::picked(document.model(), part, alone));
    if view.response.clicked_by(PointerButton::Primary) {
        match over {
            Some(id) if more => state.select_in_view(id, Pick::Toggle),
            Some(id) => state.select_in_view(id, Pick::Only),
            None if more => {}
            None => state.selection.clear(),
        }
    }
    let Some(document) = &state.document else {
        return;
    };
    if let Some(id) = over.filter(|id| !state.selection.contains(*id)) {
        mark(view, state, document.model(), id, Use::MarkHovered, 1.2);
    }
    for id in state.selection.ids().iter().rev().take(MOST_MARKED) {
        mark(view, state, document.model(), *id, Use::MarkSelected, 1.8);
    }
}

/// Draws the box round an instance. A service has none: it would be round the whole world.
fn mark(
    view: &ViewInput<'_>,
    state: &State,
    model: &DataModel,
    id: InstanceId,
    colour: Use,
    wide: f32,
) {
    if model.parent(id).ok().flatten() == Some(model.root()) {
        return;
    }
    let Some(round) = pick::bounds(model, id) else {
        return;
    };
    let line = Stroke::new(wide, state.colour(colour));
    for edge in round.edges() {
        if let Some(ends) = view.shown.line(edge) {
            view.ui.painter().line_segment(ends, line);
        }
    }
}
