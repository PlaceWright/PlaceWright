//! What is asked before a project is made of something: where it is to be, and what will be
//! written there.

use std::path::Path;

use egui::{vec2, Button, Margin, RichText, Ui};
use placewright_project::game::{Way, Where};

use super::style::semibold;
use crate::making::Making;
use crate::state::{Ask, State};
use crate::theme::Use;

const WIDTH: f32 = 520.0;

/// How many of the things that would be moved are listed by name.
const MOST_MOVES: usize = 12;

/// Draws the question over the window, while there is one.
pub fn show(ui: &mut Ui, state: &mut State) {
    let Some(mut making) = state.making.take() else {
        return;
    };
    let frame = egui::Frame::popup(ui.style()).inner_margin(Margin::same(18));
    let asked = egui::Modal::new(egui::Id::unique("making")).frame(frame);
    let called_off = ui.input(|input| input.key_pressed(egui::Key::Escape));
    let mut answer = called_off.then_some(false);
    asked.show(ui.ctx(), |ui| {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 7.0;
        let (heading, about) = words(&making);
        let heading = RichText::new(heading).font(semibold(17.0));
        ui.label(heading.color(state.colour(Use::TextStrong)));
        ui.label(about);
        ui.add_space(4.0);
        choices(ui, state, &mut making);
        if let Some(why) = &state.making_failed {
            ui.label(RichText::new(why).color(state.colour(Use::Error)));
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let does = match making {
                Making::Add { .. } => "Add the place",
                _ => "Make the project",
            };
            let does = RichText::new(does)
                .font(semibold(13.0))
                .color(state.colour(Use::TextOnAccent));
            let does = Button::new(does)
                .fill(state.colour(Use::Accent))
                .min_size(vec2(130.0, 28.0));
            if ui.add_enabled(making.is_ready(), does).clicked() {
                answer = Some(true);
            }
            let cancel = Button::new("Cancel").min_size(vec2(80.0, 28.0));
            if ui.add(cancel).clicked() {
                answer = Some(false);
            }
        });
    });
    match answer {
        Some(true) => state.make(making),
        Some(false) => state.making_failed = None,
        None => state.making = Some(making),
    }
}

fn words(making: &Making) -> (String, String) {
    let name = making.name();
    match making {
        Making::Import { file, .. } => (
            format!("Make a project of {name}"),
            format!(
                "The editor works on projects. {} is read into a new one and stays as it is.",
                last(file)
            ),
        ),
        Making::Round { .. } => (
            format!("Make a project round {name}"),
            "This Rojo project is in no PlaceWright project yet. One is made by a file, \
             placewright.toml, which says what the whole game is."
                .to_owned(),
        ),
        Making::Add { game, .. } => (
            format!("Add {name} to its project"),
            format!(
                "This Rojo project is in the folder of {}, which does not list it. It is added \
                 as a place of the game.",
                placewright_project::game::game_name(game)
            ),
        ),
        Making::New { .. } => (
            "New project".to_owned(),
            "It begins with one place that has ground and somewhere to start.".to_owned(),
        ),
    }
}

fn last(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn choices(ui: &mut Ui, state: &mut State, making: &mut Making) {
    // Round what can be ticked, which is else told from the ground by very little.
    let edge = egui::Stroke::new(1.0, state.colour(Use::TextFaint));
    ui.visuals_mut().widgets.inactive.bg_stroke = edge;
    match making {
        Making::Import { to, assets, .. } => {
            folder(ui, state, Some(to));
            if let Some((_, with)) = assets {
                ui.checkbox(with, "Copy the assets folder beside it too");
            }
        }
        Making::New { to } => folder(ui, state, to.as_deref()),
        Making::Add { game, .. } => written(ui, state, game, "is changed"),
        Making::Round { ways, chosen, .. } => round(ui, state, ways, chosen),
    }
}

/// The folder it is to be in, and a button to choose another.
fn folder(ui: &mut Ui, state: &mut State, to: Option<&Path>) {
    ui.label(RichText::new("In the folder").color(state.colour(Use::TextFaint)));
    ui.horizontal(|ui| {
        if ui
            .add(Button::new("Choose\u{2026}").stroke(egui::Stroke::NONE))
            .clicked()
        {
            state.ask(Ask::ChooseFolder);
        }
        let words = to.map_or_else(|| "none yet".to_owned(), |to| to.display().to_string());
        ui.add(egui::Label::new(words).wrap());
    });
}

fn written(ui: &mut Ui, state: &State, file: &Path, what: &str) {
    let words = format!("{} {what}", file.display());
    ui.label(RichText::new(words).color(state.colour(Use::TextFaint)));
}

fn round(ui: &mut Ui, state: &State, ways: &[Way], chosen: &mut usize) {
    for (n, way) in ways.iter().enumerate() {
        let name = last(&way.folder);
        let (title, about) = match way.to {
            Where::Above => (
                format!("In the folder above, {name}"),
                "Leaves room beside it for more places, shared code and assets. Nothing is \
                 moved.",
            ),
            Where::Moved => (
                "Move it into places/".to_owned(),
                "Its files go one folder down, and the project is where they were. Leaves room \
                 for more places.",
            ),
            Where::Beside => (
                format!("Beside its files, in {name}"),
                "The project is this folder. Nothing is moved.",
            ),
        };
        match ways.len() {
            1 => drop(ui.label(title)),
            _ => drop(ui.radio_value(chosen, n, title)),
        }
        ui.indent(n, |ui| {
            ui.label(RichText::new(about).color(state.colour(Use::TextFaint)));
        });
    }
    let Some(way) = ways.get(*chosen) else {
        return;
    };
    ui.add_space(4.0);
    written(
        ui,
        state,
        &way.folder.join("placewright.toml"),
        "is written",
    );
    let moves = match way.moves() {
        Ok(moves) => moves,
        Err(why) => {
            ui.label(RichText::new(why.to_string()).color(state.colour(Use::Error)));
            return;
        }
    };
    let Some((_, into)) = moves.first() else {
        return;
    };
    let mut names: Vec<String> = moves.iter().map(|(from, _)| last(from)).collect();
    let more = names.len().saturating_sub(MOST_MOVES);
    names.truncate(MOST_MOVES);
    let more = match more {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let into = into.parent().unwrap_or(into).display();
    let words = format!("Moved into {into}: {}{more}", names.join(", "));
    ui.label(RichText::new(words).color(state.colour(Use::TextFaint)));
}
