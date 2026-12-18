//! The developer wizard's window.
//!
//! `placewright-wizard [placewright.toml]` opens the window, with the project file
//! given open in it.

use std::path::PathBuf;

use eframe::egui;
use placewright_wizard::{screens, style, Dialogs, Wizard};

/// The system's own file dialogs.
struct NativeDialogs;

impl Dialogs for NativeDialogs {
    fn pick_places(&mut self) -> Vec<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Add place files")
            .add_filter("Place files", &["rbxl", "rbxlx"])
            .pick_files()
            .unwrap_or_default()
    }

    fn pick_project(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open a project file")
            .add_filter("Project file", &["toml"])
            .pick_file()
    }

    fn save_project(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Save the project file")
            .add_filter("Project file", &["toml"])
            .set_file_name(placewright_packager::project::FILE_NAME)
            .save_file()
    }
}

struct App {
    wizard: Wizard,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        screens::show(ui, &mut self.wizard, &mut NativeDialogs);
    }
}

fn main() -> eframe::Result {
    let mut wizard = Wizard::new();
    if let Some(path) = std::env::args_os().nth(1) {
        // A refusal is shown in the window by the notice it sets.
        let _ = wizard.open(&PathBuf::from(path));
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PlaceWright")
            .with_inner_size([900.0, 640.0])
            .with_min_inner_size([640.0, 480.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "PlaceWright",
        options,
        Box::new(|creation| {
            style::apply(&creation.egui_ctx);
            Ok(Box::new(App { wizard }))
        }),
    )
}
