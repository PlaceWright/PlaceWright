//! The wizard's screens: the step tabs on top, the step's page, and back, next and
//! save below. They draw a [`Wizard`] and call its functions; the file dialogs are
//! behind [`Dialogs`], so the screens run in a test with no window.

use std::path::PathBuf;

use eframe::egui::{self, Ui};

use crate::state::{Notice, Step, Wizard};
use crate::style;

/// The native file dialogs, or a test's stand-in for them.
pub trait Dialogs {
    /// Place files to add.
    fn pick_places(&mut self) -> Vec<PathBuf>;
    /// A project file to open.
    fn pick_project(&mut self) -> Option<PathBuf>;
    /// Where to save the project file.
    fn save_project(&mut self) -> Option<PathBuf>;
}

/// Draws the wizard, and does what was clicked or dropped.
pub fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let dropped: Vec<PathBuf> = ui.ctx().input(|input| {
        input
            .raw
            .dropped_files
            .iter()
            .map(|file| file.path().to_owned())
            .collect()
    });
    if !dropped.is_empty() {
        wizard.dropped(&dropped);
    }

    egui::Panel::top("steps").exact_size(56.0).show(ui, |ui| {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            style::app_title(ui, "PlaceWright");
            ui.add_space(16.0);
            for step in Step::ALL {
                let tab = style::step_tab(
                    ui,
                    &format!("{}. {}", step.index() + 1, step.title()),
                    wizard.step() == step,
                    wizard.can_reach(step),
                );
                if tab.clicked() {
                    wizard.go(step);
                }
            }
        });
        ui.add_space(8.0);
    });

    egui::Panel::bottom("actions")
        .exact_size(96.0)
        .show(ui, |ui| {
            ui.add_space(8.0);
            match &wizard.notice {
                Some(Notice::Done(text)) => {
                    style::done_text(ui, text);
                }
                Some(Notice::Refused(text)) => {
                    style::error_text(ui, text);
                }
                None => {}
            }
            ui.horizontal(|ui| {
                if style::secondary_button(ui, "Back", wizard.can_back()).clicked() {
                    wizard.back();
                }
                let save = if wizard.saved_path().is_some() {
                    "Save"
                } else {
                    "Save as..."
                };
                let can_save = wizard.step() != Step::Start && wizard.check().is_ok();
                if style::secondary_button(ui, save, can_save).clicked() {
                    save_project(wizard, dialogs);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if wizard.step() != Step::Build {
                        if style::primary_button(ui, "Next", wizard.can_next()).clicked() {
                            wizard.next();
                        }
                        if let Some(problem) = wizard.problem(wizard.step()) {
                            style::muted(ui, &problem);
                        }
                    }
                });
            });
            ui.add_space(8.0);
        });

    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| match wizard.step() {
            Step::Start => start(ui, wizard, dialogs),
            Step::Places => places(ui, wizard, dialogs),
            Step::Outputs => outputs(ui),
            Step::Game => game(ui, wizard),
            Step::Build => build(ui),
        });
    });
}

fn save_project(wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    // A refusal is shown by the notice it sets.
    let _ = match wizard.saved_path() {
        Some(_) => wizard.save(),
        None => match dialogs.save_project() {
            Some(path) => wizard.save_as(&path),
            None => return,
        },
    };
}

fn start(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::page_title(ui, "Make a game from your places");
    style::muted(
        ui,
        "Start a new project, or open a placewright.toml made here or by hand. \
         You can also drop place files or a project file on this window.",
    );
    style::space_section(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Start a new game");
        style::muted(ui, "Pick the place files that make up the game.");
        style::space_group(ui);
        if style::primary_button(ui, "New project", true).clicked() {
            wizard.start_new();
        }
    });
    style::space_group(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Open a project file");
        style::muted(
            ui,
            "Every field and comment in it is kept, ones this window does not show among them.",
        );
        style::space_group(ui);
        if style::secondary_button(ui, "Open...", true).clicked() {
            if let Some(path) = dialogs.pick_project() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.open(&path);
            }
        }
    });
}

fn places(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::page_title(ui, "Places");
    style::muted(
        ui,
        "The place files that make up the game, saved from Studio as .rbxl or .rbxlx. \
         Players start in the start place; the others are reached by teleport.",
    );
    style::space_section(ui);
    let mut remove = None;
    let count = wizard.project().places.len();
    for index in 0..count {
        let place = wizard.project().places[index].clone();
        let summary = wizard.summaries()[index].clone();
        style::card(ui, |ui| {
            ui.horizontal(|ui| {
                let name = place
                    .file
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                style::card_title(ui, &name);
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
                let label = ui.label("Id");
                let mut id = place.id;
                let field = ui
                    .add(
                        egui::DragValue::new(&mut id)
                            .range(0..=u64::from(u32::MAX))
                            .speed(0.1),
                    )
                    .labelled_by(label.id);
                if field.changed() {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.set_place_id(index, id);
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
                "No places yet. Add the place files, or drop them on this window.",
            );
        });
        style::space_group(ui);
    }
    if style::primary_button(ui, "Add place files...", true).clicked() {
        for path in dialogs.pick_places() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.add_place(&path);
        }
    }
}

fn outputs(ui: &mut Ui) {
    style::page_title(ui, "Outputs");
    style::muted(
        ui,
        "Coming in a later version of this window: what to build (the single-player game, \
         the client and server for a hosted game, the browser client) and how the game is \
         hosted. Until then the project file's [outputs] are kept as they are.",
    );
}

fn game(ui: &mut Ui, wizard: &mut Wizard) {
    style::page_title(ui, "Game");
    style::muted(ui, "The game's name names the files built.");
    style::space_section(ui);
    style::card(ui, |ui| {
        let label = style::card_title(ui, "Name");
        let mut name = wizard.project().name.clone();
        let field = ui.add(
            egui::TextEdit::singleline(&mut name)
                .hint_text("My Game")
                .desired_width(320.0),
        );
        let field = field.labelled_by(label.id);
        if field.changed() {
            wizard.set_name(&name);
        }
    });
    style::space_group(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Icon and saves");
        style::muted(
            ui,
            "Coming in a later version of this window: the game's icon, and where its saves go.",
        );
    });
}

fn build(ui: &mut Ui) {
    style::page_title(ui, "Build");
    style::muted(
        ui,
        "Coming in a later version of this window: the build, with its progress, the \
         packager's report and the output folder. Until then save the project and run \
         placewright build with it.",
    );
}
