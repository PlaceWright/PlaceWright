//! The Places step: the place files, the start place, and which id each place has.

use eframe::egui::{self, Ui};
use placewright_packager::place_ids::Confidence;

use super::Dialogs;
use crate::state::Wizard;
use crate::style;

/// Draws the step.
pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::page_title(ui, "Places");
    style::muted(
        ui,
        "The places that make up the game: files saved from Studio as .rbxl or .rbxlx, or \
         Rojo projects by their .project.json. Players start in the start place, and the others are reached by teleport.",
    );
    style::space_section(ui);
    let mut remove = None;
    let count = wizard.project().places.len();
    for index in 0..count {
        let place = wizard.project().places[index].clone();
        let summary = wizard.summaries()[index].clone();
        style::card(ui, |ui| {
            ui.horizontal(|ui| {
                style::card_title(ui, &wizard.place_title(index));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if style::ghost_button(ui, "Remove").clicked() {
                        remove = Some(index);
                    }
                });
            });
            style::muted(ui, &place.file.display().to_string());
            style::space_group(ui);
            ui.label(format!(
                "{} instances, {} scripts. Asset references: {} mapped to our own, {} set aside, \
                 {} unresolved.",
                summary.instances,
                summary.scripts,
                summary.mapped,
                summary.set_aside,
                summary.unresolved
            ));
            if wizard.is_folder(index) {
                style::space_group(ui);
                world(ui, wizard, index, dialogs);
            }
            warnings(ui, &wizard.place_warnings(index));
            style::space_group(ui);
            ui.horizontal(|ui| {
                let mut start = place.start;
                if ui
                    .radio_value(&mut start, true, "Start place")
                    .on_hover_text("Players start in this place")
                    .clicked()
                {
                    wizard.set_start(index);
                }
                ui.add_space(16.0);
                let label = ui.label("Players a server takes");
                let mut players = place.max_players;
                if ui
                    .add(
                        egui::DragValue::new(&mut players)
                            .range(1..=placewright_packager::project::MOST_PLAYERS),
                    )
                    .labelled_by(label.id)
                    .changed()
                {
                    wizard.set_max_players(index, players);
                }
            });
            if let (true, Some(why)) = (place.start, wizard.start_why()) {
                style::muted(
                    ui,
                    &format!("Guessed as the start place: {why}. Choose another if it is not."),
                );
            }
            if wizard.needs_place_ids() {
                style::space_group(ui);
                id(ui, wizard, index);
            }
        });
        style::space_group(ui);
    }
    if let Some(index) = remove {
        wizard.remove_place(index);
    }
    if count == 0 {
        style::card(ui, |ui| {
            style::muted(
                ui,
                "No places yet. Add them, or drop their files or folders on this window.",
            );
        });
        style::space_group(ui);
    }
    teleports(ui, wizard);
    if style::primary_button(ui, "Add places...", true).clicked() {
        let paths = dialogs.pick_places();
        if !paths.is_empty() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.start_adding(&paths);
        }
    }
}

/// Where the world of a place that is a project folder is: in the folder, or in a place
/// file that the project is laid over.
fn world(ui: &mut Ui, wizard: &mut Wizard, index: usize, dialogs: &mut dyn Dialogs) {
    let given = wizard.project().places[index].world.clone();
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.label(match given {
            Some(_) => "World from a place file",
            None => "World from the project itself",
        });
        let choose = style::ghost_button(ui, "Choose a place file...");
        let help = "For a project that holds the code only: the map and the rest are taken from \
                    the place you save in Studio, and the project is laid over them, as a Rojo \
                    sync does.";
        if style::hover(choose, help).clicked() {
            chosen = dialogs.pick_world().map(Some);
        }
        if given.is_some() && style::ghost_button(ui, "Take out").clicked() {
            chosen = Some(None);
        }
    });
    // On a line of its own: a long path would push the buttons out of the window.
    if let Some(world) = &given {
        style::muted(ui, &world.display().to_string());
    }
    if let Some(world) = chosen {
        // A refusal is shown by the notice it sets.
        let _ = wizard.start_world(index, world.as_deref());
    }
}

/// What may be wrong in a place's own files.
fn warnings(ui: &mut Ui, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    style::space_group(ui);
    for line in lines.iter().take(SHOWN) {
        style::warning_text(ui, line);
    }
    if lines.len() > SHOWN {
        style::muted(ui, &format!("and {} more", lines.len() - SHOWN));
    }
}

/// A place's id: its field, and what the scripts say of it.
fn id(ui: &mut Ui, wizard: &mut Wizard, index: usize) {
    let Some(id) = wizard.place_id(index) else {
        return;
    };
    let guess = id.guess.filter(|(_, sure)| *sure != Confidence::Any);
    let other = guess.filter(|(guess, _)| id.typed && id.text.trim() != guess.to_string());
    ui.horizontal(|ui| {
        let label = ui.label("Place id");
        let mut text = id.text.clone();
        let field = egui::TextEdit::singleline(&mut text)
            .desired_width(160.0)
            .hint_text("The number teleports use");
        if ui.add(field).labelled_by(label.id).changed() {
            wizard.type_place_id(index, &text);
        }
        if let Some((guess, _)) = other {
            if style::ghost_button(ui, &format!("Use {guess}")).clicked() {
                wizard.use_guessed_id(index);
            }
        }
    });
    if let Some(problem) = &id.problem {
        style::error_text(ui, problem);
    }
    let said = match guess {
        Some((guess, Confidence::Sure)) => format!("Your scripts say {guess}, for sure. "),
        Some((guess, Confidence::Likely)) => format!("Your scripts say {guess}, most likely. "),
        Some((guess, _)) => format!("{guess} is a guess: check it. "),
        None => String::new(),
    };
    style::muted(ui, &format!("{said}{}", id.why));
}

/// How many lines of a kind are shown before the rest are only counted.
const SHOWN: usize = 20;

/// What the developer may have to see to: the teleports whose place cannot be told, and
/// the ids no place has. In a game of one place none of it matters.
fn teleports(ui: &mut Ui, wizard: &Wizard) {
    if !wizard.needs_place_ids() {
        return;
    }
    let left: Vec<String> = wizard
        .ids_of_no_place()
        .iter()
        .map(ToString::to_string)
        .collect();
    for (title, about, lines) in [
        (
            "Clues that disagree",
            "Check the ids of these places yourself.",
            wizard.place_id_conflicts(),
        ),
        (
            "Teleports that could not be read",
            "Their ids are made as the game runs. Check that each is the id of a place above.",
            wizard.untold_teleports(),
        ),
        (
            "Ids no place has",
            "Your scripts name these. Give each to the place it is, or add that place's file.",
            &left,
        ),
    ] {
        if lines.is_empty() {
            continue;
        }
        style::card(ui, |ui| {
            style::card_title(ui, title);
            style::muted(ui, about);
            for line in lines.iter().take(SHOWN) {
                ui.label(line);
            }
            if lines.len() > SHOWN {
                style::muted(ui, &format!("and {} more", lines.len() - SHOWN));
            }
        });
        style::space_group(ui);
    }
}
