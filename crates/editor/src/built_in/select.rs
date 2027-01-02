//! The tool that selects what is clicked in the view, and the marks round what is selected
//! and what would be.

use std::rc::Rc;

use egui::{PointerButton, Stroke};
use placewright_core::{DataModel, InstanceId};

use crate::icons::Icon;
use crate::pick;
use crate::registry::{Adding, ViewTool};
use crate::selection::Pick;
use crate::state::State;
use crate::theme::Use;
use crate::view::ViewInput;

/// The most things marked at once: more lines than these tell nothing.
const MOST_MARKED: usize = 300;

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    to.tool(ViewTool {
        id: "select".to_owned(),
        name: "Select".to_owned(),
        about: "Click a model, or with Alt a part of one. Ctrl or Shift adds it".to_owned(),
        icon: Icon::Arrow,
        run: Rc::new(run),
    })
}

fn run(view: &ViewInput<'_>, state: &mut State) {
    let (alone, more) = view
        .ui
        .input(|i| (i.modifiers.alt, i.modifiers.command || i.modifiers.shift));
    let Some(document) = &state.document else {
        return;
    };
    let over = view
        .over
        .map(|part| pick::picked(&document.model, part, alone));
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
        mark(view, state, &document.model, id, Use::MarkHovered, 1.2);
    }
    for id in state.selection.ids().iter().rev().take(MOST_MARKED) {
        mark(view, state, &document.model, *id, Use::MarkSelected, 1.8);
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
