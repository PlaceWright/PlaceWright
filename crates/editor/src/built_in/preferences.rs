//! The groups of preferences.

use std::rc::Rc;

use egui::Ui;

use crate::registry::{Adding, Group, Registry};
use crate::screens::preferences::{choice, number, rows};
use crate::state::State;

/// The theme that goes with the computer's setting.
const SYSTEM: &str = "System";

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    type Draws = fn(&mut Ui, &mut State, &Registry);
    for (id, name, draw) in [
        ("general", "General", general as Draws),
        ("appearance", "Appearance", appearance),
        ("view", "View", view),
        ("building", "Building", building),
    ] {
        to.preferences(Group {
            id: id.to_owned(),
            name: name.to_owned(),
            draw: Rc::new(draw),
        })?;
    }
    Ok(())
}

fn general(ui: &mut Ui, state: &mut State, _: &Registry) {
    let words = "Save by itself, as things are changed";
    ui.checkbox(&mut state.preferences.auto_save, words);
}

fn appearance(ui: &mut Ui, state: &mut State, registry: &Registry) {
    let themes = state.themes.all();
    let names: Vec<String> = themes.map(|theme| theme.name().to_owned()).collect();
    let prefers = &mut state.preferences;
    rows(ui, |ui| {
        let mut all = vec![SYSTEM.to_owned()];
        all.extend(names.iter().cloned());
        let mut theme = prefers.theme.clone().unwrap_or_else(|| SYSTEM.to_owned());
        choice(ui, "Theme", &mut theme, &all);
        prefers.theme = (theme != SYSTEM).then_some(theme);
        if prefers.theme.is_none() {
            choice(ui, "When it is light", &mut prefers.light_theme, &names);
            choice(ui, "When it is dark", &mut prefers.dark_theme, &names);
        }
    });
    if let Some(action) = registry.actions.get("themes-folder") {
        let button = egui::Button::new(&action.name);
        if ui.add_enabled(state.can(action), button).clicked() {
            state.act(&action.id);
        }
    }
}

fn view(ui: &mut Ui, state: &mut State, _: &Registry) {
    let prefers = &mut state.preferences;
    rows(ui, |ui| {
        let (speed, unit) = (&mut prefers.camera_speed, " studs a second");
        number(ui, "Camera speed", speed, (1.0, 1000.0), unit);
    });
    ui.checkbox(
        &mut prefers.interfaces,
        "Show the place's own interfaces over its world",
    );
    ui.checkbox(
        &mut prefers.every_service,
        "List every service in the explorer",
    );
}

fn building(ui: &mut Ui, state: &mut State, _: &Registry) {
    let prefers = &mut state.preferences;
    ui.checkbox(&mut prefers.snap, "Move and turn in steps");
    rows(ui, |ui| {
        let (step, unit) = (&mut prefers.move_step, " studs");
        number(ui, "Move by", step, (0.01, 1000.0), unit);
        let (step, unit) = (&mut prefers.turn_step, "\u{b0}");
        number(ui, "Turn by", step, (0.01, 180.0), unit);
    });
    ui.checkbox(
        &mut prefers.own_axes,
        "Handles along the thing's own axes, and not the world's",
    );
}
