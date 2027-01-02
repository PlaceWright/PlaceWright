//! The developer wizard's window.
//!
//! `PlaceWright [placewright.toml]` opens the window, with the project file given open
//! in it.
//!
//! On Windows a release build is a window program, so opening it from its icon opens
//! no console; built with debug assertions, as `cargo run` builds it, it is a console
//! program.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use eframe::egui;
use placewright_wizard::{screens, style, Dialogs, Services, Wizard};

/// The system's own file dialogs.
struct NativeDialogs;

impl Dialogs for NativeDialogs {
    fn pick_places(&mut self) -> Vec<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Add places")
            .add_filter(
                "Places",
                &["rbxl", "rbxlx", "project.json", "project.jsonc"],
            )
            .pick_files()
            .unwrap_or_default()
    }

    fn pick_world(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Choose the place file the world is in")
            .add_filter("Place files", &["rbxl", "rbxlx"])
            .pick_file()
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

    fn pick_icon(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Choose the game's icon")
            .add_filter("PNG image", &["png"])
            .pick_file()
    }

    fn pick_picture(&mut self, what: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(format!("Choose the {what}"))
            .add_filter("Pictures", &["png", "jpg", "jpeg"])
            .pick_file()
    }

    fn pick_asset(&mut self, asset: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(format!("Choose the file for {asset}"))
            .pick_file()
    }

    fn pick_runtimes(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Choose the runtimes folder")
            .pick_folder()
    }

    fn pick_out(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Choose where the outputs go")
            .pick_folder()
    }

    fn pick_key_folder(&mut self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Choose the folder of the Android signing key")
            .pick_folder()
    }

    fn pick_key_file(&mut self, what: &str, ending: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(format!("Choose the file of the {what}"))
            .add_filter(ending.to_uppercase(), &[ending])
            .pick_file()
    }

    fn open_folder(&mut self, folder: &Path) {
        let program = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        // The file manager is left to run; if it cannot start there is nothing to show.
        let _ = std::process::Command::new(program).arg(folder).spawn();
    }

    fn open_page(&mut self, address: &str) {
        // The button shows the address too, for one whose browser does not open.
        let _ = open_page(address);
    }
}

/// Opens an address with the program the system has for it.
fn open_page(address: &str) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        let mut command = std::process::Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    let mut opened = command.arg(address).spawn()?;
    // Waited for, so that it does not stay behind as a finished process.
    std::thread::Builder::new()
        .name("browser".to_owned())
        .spawn(move || opened.wait())
        .map(drop)
}

/// The mark, as the window's and the taskbar's icon. `scripts/release.sh` puts the
/// same image on the release's exe.
const ICON: &[u8] = include_bytes!("../icon/placewright.png");

fn icon() -> Option<egui::IconData> {
    let image = placewright_pack::image::decode_png(ICON).ok()?;
    Some(egui::IconData {
        rgba: image.rgba,
        width: image.width,
        height: image.height,
    })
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
    wizard.work_off_this_thread();
    wizard.set_services(Services::of_user());
    if let Some(path) = std::env::args_os().nth(1) {
        // A refusal is shown in the window by the notice it sets.
        let _ = wizard.start_open(&PathBuf::from(path));
    }
    let mut viewport = egui::ViewportBuilder::default();
    if let Some(icon) = icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport: viewport
            .with_title("PlaceWright")
            .with_inner_size([1000.0, 660.0])
            .with_min_inner_size([720.0, 480.0])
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
