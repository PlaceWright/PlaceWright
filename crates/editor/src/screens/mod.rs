//! The window laid out: the bar on top, the panels on three sides of the view, and the view.
//! What is in each comes from the [registry](crate::registry).

pub mod bar;
mod first;
mod insert;
mod making;
pub mod parts;
mod question;
pub mod style;
mod world;

use egui::{Frame, Margin, Ui};

use crate::registry::{Panel, Registry, Side};
use crate::settings::PanelPrefers;
use crate::state::State;
use crate::theme::Use;

/// The least width or height of a panel, in points.
const LEAST_PANEL: f32 = 120.0;

pub fn show(ui: &mut Ui, state: &mut State, registry: &Registry) {
    let bar = Frame::new()
        .fill(state.colour(Use::Bar))
        .inner_margin(Margin::symmetric(8, 4));
    egui::Panel::top("bar")
        .frame(bar)
        .show(ui, |ui| bar::show(ui, state, registry));
    // Before any tool of the view or a list hears the keys, and none while something is asked.
    if state.making.is_none() && state.question.is_none() {
        bar::shortcuts(ui, state, registry);
    }
    if state.document.is_none() {
        first::show(ui, state);
        making::show(ui, state);
        question::show(ui, state);
        first::show_choosing(ui, state);
        return;
    }
    for side in [Side::Left, Side::Right, Side::Below] {
        show_side(ui, state, registry, side);
    }
    let around = Frame::new().fill(state.colour(Use::Window));
    egui::CentralPanel::no_frame()
        .frame(around)
        .show(ui, |ui| world::show(ui, state, registry));
    insert::show(ui, state);
    making::show(ui, state);
    question::show(ui, state);
    first::show_opening(ui, state);
    first::show_choosing(ui, state);
}

/// The panels of one side, each a tab where there are several.
fn show_side(ui: &mut Ui, state: &mut State, registry: &Registry, side: Side) {
    let of_side = registry.panels.iter().filter(|panel| panel.side == side);
    let shown: Vec<&Panel> = of_side.filter(|panel| state.panel(panel).shown).collect();
    let in_front = |panel: &&&Panel| state.tabs.contains(&panel.id);
    let Some(&front) = shown.iter().find(in_front).or(shown.first()) else {
        return;
    };
    let size = state.panel(front).size;
    let (panel, room) = match side {
        Side::Left => (egui::Panel::left("left"), ui.available_width()),
        Side::Right => (egui::Panel::right("right"), ui.available_width()),
        Side::Below => (egui::Panel::bottom("below"), ui.available_height()),
    };
    let most = (room * 0.6).max(LEAST_PANEL);
    let frame = Frame::new()
        .fill(state.colour(Use::Panel))
        .inner_margin(Margin::symmetric(6, 4));
    let drawn = panel
        .resizable(true)
        .default_size(size)
        .min_size(LEAST_PANEL.min(size))
        .max_size(most)
        .frame(frame)
        .show(ui, |ui| {
            // As large as the panel is, whatever is in it.
            ui.expand_to_include_rect(ui.max_rect());
            tabs(ui, state, &shown, front);
            ui.push_id(&front.id, |ui| (front.draw)(ui, state, registry));
        });
    let rect = drawn.response.rect;
    let size = match side {
        Side::Left | Side::Right => rect.width(),
        Side::Below => rect.height(),
    };
    // Once it is let go, so that the preferences are not written all the way.
    if !ui.input(|input| input.pointer.any_down()) {
        let size = size.round();
        if (size - state.panel(front).size).abs() > 1.0 {
            state.set_panel(front, PanelPrefers { shown: true, size });
        }
    }
}

fn tabs(ui: &mut Ui, state: &mut State, shown: &[&Panel], front: &Panel) {
    ui.horizontal(|ui| {
        for panel in shown {
            if parts::tab(ui, state, &panel.name, panel.id == front.id).clicked() {
                let of_side = |id: &String| !shown.iter().any(|other| other.id == *id);
                state.tabs.retain(of_side);
                state.tabs.push(panel.id.clone());
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let name = format!("Hide {}", front.name);
            if parts::cross(ui, state, &name).clicked() {
                let size = state.panel(front).size;
                state.set_panel(front, PanelPrefers { shown: false, size });
            }
        });
    });
}
