//! The wizard's screens: the step tabs on top, the step's page, and back, next and
//! save below. They draw a [`Wizard`] and call its functions; the file dialogs and
//! the system's file manager are behind [`Dialogs`], so the screens run in a test
//! with no window.

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{self, Ui};
use placewright_packager::assets::{Asset, Status};
use placewright_packager::outputs::Runtimes;
use placewright_packager::project::{Hosting, Saves};

use crate::assets::Fetch;
use crate::state::{plural, Notice, Standalone, Step, Wizard};
use crate::style;

/// The native file dialogs and file manager, or a test's stand-in for them.
pub trait Dialogs {
    /// Place files to add.
    fn pick_places(&mut self) -> Vec<PathBuf>;
    /// A project file to open.
    fn pick_project(&mut self) -> Option<PathBuf>;
    /// Where to save the project file.
    fn save_project(&mut self) -> Option<PathBuf>;
    /// The game's icon, a PNG.
    fn pick_icon(&mut self) -> Option<PathBuf>;
    /// The file for an asset.
    fn pick_asset(&mut self, id: u64) -> Option<PathBuf>;
    /// The folder of prebuilt runtimes.
    fn pick_runtimes(&mut self) -> Option<PathBuf>;
    /// Where the outputs go.
    fn pick_out(&mut self) -> Option<PathBuf>;
    /// Shows a folder in the system's file manager.
    fn open_folder(&mut self, folder: &Path);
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
    let fetching = wizard.poll_assets();
    if wizard.poll_build() || fetching {
        ui.ctx().request_repaint_after(Duration::from_millis(50));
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
            Step::Assets => assets(ui, wizard, dialogs),
            Step::Outputs => outputs(ui, wizard),
            Step::Game => game(ui, wizard, dialogs),
            Step::Build => build(ui, wizard, dialogs),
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

/// The most assets a part of the page shows at first: a large game names thousands.
const SHOWN: usize = 100;

fn assets(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::page_title(ui, "Assets");
    style::muted(
        ui,
        "What the places and their scripts name by id: images, sounds, meshes and the rest. \
         Download your own, or give their files yourself. A game built with one missing runs \
         without it.",
    );
    style::space_section(ui);
    let counts = wizard.assets().counts();
    ui.label(format!(
        "{} assets: {} missing, {} with a file in the game, {} with a file the engine does not \
         use yet, {} with nothing to supply.",
        counts.all, counts.missing, counts.used, counts.not_used, counts.ours
    ));
    if counts.skipped > 0 {
        ui.label(format!("{} left out, as no assets.", counts.skipped));
    }
    if counts.cached + counts.downloaded > 0 {
        ui.label(format!(
            "Fetched: {} from the cache, {} downloaded.",
            counts.cached, counts.downloaded
        ));
    }
    style::space_group(ui);
    download(ui, wizard, dialogs);
    style::space_group(ui);
    ids_by_hand(ui, wizard);
    style::space_group(ui);
    by_hand(ui, wizard, dialogs);
    style::space_group(ui);

    let list = wizard.assets().list().to_vec();
    let (ours, rest): (Vec<_>, Vec<_>) = list
        .into_iter()
        .partition(|asset| matches!(asset.status, Status::Ours(_) | Status::SetAside(_)));
    let (have, missing): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .partition(|asset| matches!(asset.status, Status::Supplied(_)));
    let (possible, missing): (Vec<_>, Vec<_>) = missing.into_iter().partition(Asset::is_possible);
    for (title, about, assets) in [
        ("Missing", "", missing),
        (
            "Possible",
            "Numbers in scripts that may be asset ids. Untick those that are not, and they are \
             not downloaded.",
            possible,
        ),
        ("With a file", "", have),
    ] {
        if assets.is_empty() {
            continue;
        }
        style::card(ui, |ui| {
            style::card_title(ui, &format!("{title}: {}", assets.len()));
            if !about.is_empty() {
                style::muted(ui, about);
            }
            rows(ui, wizard, dialogs, title, &assets);
        });
        style::space_group(ui);
    }
    if !ours.is_empty() {
        let title = format!("Nothing to supply: {}", ours.len());
        style::fold(ui, &title, |ui| {
            style::muted(
                ui,
                "These are the defaults every new place starts with. They are not yours to \
                 download, and PlaceWright draws its own in their place.",
            );
            for asset in &ours {
                let uses: Vec<String> = asset.uses.iter().map(ToString::to_string).collect();
                let what = match &asset.status {
                    Status::SetAside(why) => format!("not needed: {why}"),
                    _ => format!("PlaceWright's own {} is used", asset.kinds_text()),
                };
                style::muted(ui, &format!("{}: {what}", uses.join(", ")));
            }
        });
    }
}

/// The card that downloads: the keys, and the one action there is now.
fn download(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::card(ui, |ui| {
        style::card_title(ui, "Download your assets");
        let fetching = wizard.assets().is_fetching();
        keys(ui, wizard, fetching);
        style::space_group(ui);
        let new = wizard.assets().wanted(false).len();
        let all = wizard.assets().wanted(true).len();
        let tried = wizard.assets().failed();
        let able = wizard.assets().cache().is_some() && all > 0;
        ui.horizontal(|ui| {
            if fetching {
                if style::secondary_button(ui, "Stop", true).clicked() {
                    wizard.stop_downloading();
                }
                ui.label(format!("Downloading: {all} to go."));
                return;
            }
            let (text, retry) = match (new, tried) {
                (_, 0) => (format!("Download {new} assets"), false),
                (new, tried) if new > tried => (format!("Download {new} assets"), false),
                _ => (format!("Retry {all} assets"), true),
            };
            if style::primary_button(ui, &text, able).clicked() {
                if wizard.saved_path().is_none() {
                    save_project(wizard, dialogs);
                }
                if wizard.saved_path().is_some() {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.download_assets(retry);
                }
            }
        });
        let Some(cache) = wizard.assets().cache().cloned() else {
            return;
        };
        style::space_group(ui);
        style::fold(ui, "The cache", |ui| {
            let (count, bytes) = cache.size();
            style::muted(
                ui,
                &format!(
                    "Everything downloaded is kept once for all your projects, and is not \
                     downloaded again: {count} assets, {:.1} MB, in {}.",
                    bytes as f64 / 1e6,
                    cache.folder().display()
                ),
            );
            ui.horizontal(|ui| {
                if style::secondary_button(ui, "Open the cache", count > 0).clicked() {
                    dialogs.open_folder(cache.folder());
                }
                if style::secondary_button(ui, "Clear the cache", count > 0 && !fetching).clicked()
                {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.clear_cache();
                }
            });
        });
    });
}

/// The API keys: those kept, and the fields for another.
fn keys(ui: &mut Ui, wizard: &mut Wizard, fetching: bool) {
    let kept = wizard.assets().keys().to_vec();
    if !kept.is_empty() {
        let place = wizard.assets().key_place().unwrap_or_default();
        style::muted(ui, &format!("Your API keys are kept {place}."));
    }
    for key in &kept {
        ui.horizontal(|ui| {
            ui.label(&key.name);
            style::muted(ui, &key.key.hint());
            if wizard.assets().is_refused(&key.name) {
                style::error_text(
                    ui,
                    "refused: expired, a group's own, or for another address",
                );
            }
            if fetching {
                return;
            }
            if style::ghost_button(ui, "Replace").clicked() {
                let typed = wizard.typed_key();
                typed.name.clone_from(&key.name);
                typed.key.clear();
                typed.open = true;
            }
            if style::ghost_button(ui, "Remove").clicked() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.remove_key(&key.name);
            }
        });
    }
    for (owner, count) in wizard.assets().owners_without_a_key() {
        style::error_text(
            ui,
            &format!(
                "{count} missing {} to {owner}: add a key made on an account that may \
                 download from there, then retry.",
                if count == 1 {
                    "asset belongs"
                } else {
                    "assets belong"
                }
            ),
        );
    }
    let add = |ui: &mut Ui, wizard: &mut Wizard| {
        style::muted(
            ui,
            &format!(
                "Make a key at create.roblox.com/dashboard/credentials, under API Keys, with the \
                 scope {}. The scope {} is worth adding: with it a refusal says whose the asset \
                 is. One key made on your own account is often enough, as it reaches what your \
                 account may, the assets of your groups too where your role allows. Add another, \
                 made on an account that may, for assets yours may not download. A key owned by \
                 a group itself is reported not to work for downloads.",
                placewright_download::SCOPE,
                placewright_download::OWNER_SCOPE
            ),
        );
        let replaces = {
            let typed = wizard.typed_key();
            kept.iter().any(|key| key.name == typed.name.trim())
        };
        ui.horizontal(|ui| {
            let label = ui.label("Key name");
            ui.add(
                egui::TextEdit::singleline(&mut wizard.typed_key().name)
                    .hint_text(crate::assets::DEFAULT_KEY_NAME)
                    .desired_width(160.0),
            )
            .labelled_by(label.id);
            let label = ui.label("API key");
            ui.add(
                egui::TextEdit::singleline(&mut wizard.typed_key().key)
                    .password(true)
                    .desired_width(240.0),
            )
            .labelled_by(label.id);
            let text = if replaces {
                "Replace the key"
            } else {
                "Add the key"
            };
            if style::secondary_button(ui, text, !fetching).clicked() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.keep_key();
            }
            if !kept.is_empty() && style::ghost_button(ui, "Cancel").clicked() {
                *wizard.typed_key() = Default::default();
            }
        });
        style::muted(
            ui,
            "Keys stay on this machine for all your projects, and are never written in one. \
             Assets already in the cache need none.",
        );
    };
    if kept.is_empty() || wizard.typed_key().open {
        add(ui, wizard);
    } else if style::secondary_button(ui, "Add another key", !fetching).clicked() {
        wizard.typed_key().open = true;
    }
}

/// The card for assets no script names in a way that can be read: the lines that make
/// their ids, and the ids the developer adds.
fn ids_by_hand(ui: &mut Ui, wizard: &mut Wizard) {
    style::card(ui, |ui| {
        style::card_title(ui, "Add ids by hand");
        let made = wizard.assets().made().to_vec();
        if made.is_empty() {
            style::muted(
                ui,
                "For assets the places do not name, as ids your game is sent by a server of yours.",
            );
        } else {
            let count = made.len();
            ui.label(format!(
                "{count} {} an asset's id as the game runs, and not every id could be told. If \
                 you know them, add them here.",
                plural(count, "line of a script makes", "lines of scripts make")
            ));
            let line = |ui: &mut Ui, made: &placewright_packager::MadeId| {
                ui.monospace(made.to_string());
            };
            made.iter().take(MADE_SHOWN).for_each(|made| line(ui, made));
            if count > MADE_SHOWN {
                style::fold(ui, &format!("{} more", count - MADE_SHOWN), |ui| {
                    made[MADE_SHOWN..].iter().for_each(|made| line(ui, made));
                });
            }
        }
        let refused = wizard.assets().refused_ids();
        if !refused.is_empty() {
            let title = format!("Numbers not taken as asset ids: {}", refused.len());
            style::fold(ui, &title, |ui| {
                for number in refused {
                    style::muted(ui, number);
                }
            });
        }
        style::space_group(ui);
        let label = ui.label("Asset ids");
        ui.add(
            egui::TextEdit::multiline(wizard.typed_ids())
                .hint_text("123456, rbxassetid://123457, 123460-123470")
                .desired_rows(2)
                .desired_width(480.0),
        )
        .labelled_by(label.id);
        if style::secondary_button(ui, "Add the ids", true).clicked() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.add_ids();
        }
        let extra = wizard.project().extra_ids.clone();
        if extra.is_empty() {
            return;
        }
        let title = format!("Added by hand: {}", extra.len());
        egui::CollapsingHeader::new(title)
            .id_salt("added by hand")
            .default_open(true)
            .show(ui, |ui| {
                let mut remove = None;
                ui.horizontal_wrapped(|ui| {
                    for &id in &extra {
                        ui.monospace(id.to_string());
                        if style::ghost_button(ui, "Remove")
                            .on_hover_text(format!("Take {id} out of the list"))
                            .clicked()
                        {
                            remove = Some(id);
                        }
                    }
                });
                if let Some(id) = remove {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.remove_id(id);
                }
            });
    });
}

/// How many of the lines that make ids are shown before the rest are asked for.
const MADE_SHOWN: usize = 5;

/// The card for files the developer gives.
fn by_hand(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::card(ui, |ui| {
        style::card_title(ui, "Give the files yourself");
        style::muted(
            ui,
            "Attach a file to an asset below, or put files named for their ids, as 123456.png, \
             in the assets folder, or drop them on this page.",
        );
        let Some(folder) = wizard.assets_folder() else {
            style::muted(
                ui,
                "The folder is beside the project file: save the project first.",
            );
            return;
        };
        ui.label(folder.display().to_string());
        ui.horizontal(|ui| {
            if style::secondary_button(ui, "Open the folder", true).clicked()
                && std::fs::create_dir_all(&folder).is_ok()
            {
                dialogs.open_folder(&folder);
            }
            if style::secondary_button(ui, "Look again", true).clicked() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.look_at_assets();
            }
        });
        let unnamed = wizard.assets().unnamed();
        if !unnamed.is_empty() {
            style::muted(
                ui,
                &format!(
                    "Not named for an asset's id, so not used: {}.",
                    unnamed.join(", ")
                ),
            );
        }
    });
}

/// A row for each asset, the first [`SHOWN`] until the rest are asked for.
fn rows(
    ui: &mut Ui,
    wizard: &mut Wizard,
    dialogs: &mut dyn Dialogs,
    title: &str,
    assets: &[Asset],
) {
    let all = ui.scope_id().with(("all", title));
    let show_all = ui.data(|data| data.get_temp(all).unwrap_or(false));
    let shown = if show_all { assets.len() } else { SHOWN };
    for asset in assets.iter().take(shown) {
        ui.separator();
        row(ui, wizard, dialogs, asset);
    }
    if assets.len() > shown {
        let text = format!("Show all {}", assets.len());
        if style::secondary_button(ui, &text, true).clicked() {
            ui.data_mut(|data| data.insert_temp(all, true));
        }
    }
}

fn row(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, asset: &Asset) {
    let fetch = wizard.assets().fetch_of(asset).cloned();
    ui.horizontal(|ui| {
        let waits = matches!(asset.status, Status::Missing | Status::Skipped);
        match asset.id().filter(|_| waits && asset.is_possible()) {
            Some(id) => {
                let mut is_asset = asset.status == Status::Missing;
                let name = egui::RichText::new(asset.key.to_string()).monospace();
                if ui.checkbox(&mut is_asset, name).changed() {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.take_possible(id, is_asset);
                }
            }
            None => {
                ui.monospace(asset.key.to_string());
            }
        }
        let possible = if asset.is_possible() { "possible " } else { "" };
        ui.label(format!("{possible}{}", asset.kinds_text()));
        let Some(id) = asset.id() else {
            return;
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if style::ghost_button(ui, "Attach a file...").clicked() {
                if wizard.saved_path().is_none() {
                    save_project(wizard, dialogs);
                }
                if wizard.saved_path().is_some() {
                    if let Some(file) = dialogs.pick_asset(id) {
                        // A refusal is shown by the notice it sets.
                        let _ = wizard.attach_asset(id, &file);
                    }
                }
            }
            let fetched = matches!(fetch, Some(Fetch::Cached | Fetch::Downloaded));
            if fetched
                && !wizard.assets().is_fetching()
                && style::ghost_button(ui, "Download again").clicked()
            {
                // A refusal is shown by the notice it sets.
                let _ = wizard.download_again(id);
            }
        });
    });
    let uses = match asset.uses.as_slice() {
        [first, second, rest @ ..] if !rest.is_empty() => {
            asset.uses_with(&format!("{first}, {second} and {} more", rest.len()))
        }
        _ => asset.uses_text(),
    };
    style::muted(ui, &uses).on_hover_text(asset.uses_text());
    let from = match &fetch {
        Some(Fetch::Cached) => ", from the cache",
        Some(Fetch::Downloaded) => ", downloaded",
        _ => "",
    };
    match (&asset.status, asset.packed()) {
        (Status::Supplied(file), Some(Err(why))) => {
            ui.label(format!(
                "{} ({}{from}). Not in the game: {why}",
                file.name(),
                file.file_type
            ));
        }
        (Status::Supplied(file), _) => {
            style::done_text(ui, &format!("{} ({}{from})", file.name(), file.file_type));
        }
        (Status::Clash(names), _) => {
            style::error_text(
                ui,
                &format!("Several files: {}. Keep one", names.join(", ")),
            );
        }
        (Status::Skipped, _) => {
            style::muted(ui, "Not an asset, so it is not downloaded.");
        }
        (Status::NoFile(why), _) => {
            style::muted(ui, &format!("No file: {why}"));
        }
        _ => {}
    }
    match &fetch {
        Some(Fetch::Asking) => {
            style::muted(ui, "Downloading...");
        }
        Some(Fetch::Failed(why)) => {
            style::error_text(ui, &format!("Not downloaded: {why}"));
        }
        _ => {}
    }
}

fn outputs(ui: &mut Ui, wizard: &mut Wizard) {
    style::page_title(ui, "Outputs");
    style::muted(
        ui,
        "What to build: the game for one player, and the client and server of a game \
         you host for players to join.",
    );
    style::space_section(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Single-player game for Windows");
        let mut how = wizard.standalone();
        let before = how;
        ui.radio_value(&mut how, Standalone::Off, "Do not make it");
        ui.radio_value(
            &mut how,
            Standalone::Beside,
            "The game's exe with its pack beside it, in a folder and a zip",
        );
        ui.radio_value(
            &mut how,
            Standalone::Attached,
            "One exe, the pack attached to it",
        );
        if how != before {
            wizard.set_standalone(how);
        }
    });
    style::space_group(ui);
    let outputs = wizard.project().outputs;
    style::card(ui, |ui| {
        style::card_title(ui, "Hosted game");
        let mut client = outputs.client;
        if ui
            .checkbox(&mut client, "Client for players, for Windows")
            .changed()
        {
            wizard.set_client(client);
        }
        let mut server = outputs.server;
        if ui
            .checkbox(
                &mut server,
                "Server, for each platform the runtimes hold: Windows and Linux",
            )
            .changed()
        {
            wizard.set_server(server);
        }
        let mut browser = outputs.browser;
        let check = ui.add_enabled(
            outputs.server,
            egui::Checkbox::new(&mut browser, "Browser client, served by the server"),
        );
        if check.changed() {
            wizard.set_browser(browser);
        }
    });
    if outputs.client || outputs.server {
        style::space_group(ui);
        style::card(ui, |ui| {
            style::card_title(ui, "Hosting");
            let mut hosting = wizard.project().hosting;
            let before = hosting;
            ui.radio_value(
                &mut hosting,
                Hosting::Run,
                "One machine: the server program runs the game's coordinator and its servers",
            );
            ui.radio_value(
                &mut hosting,
                Hosting::Agents,
                "Many machines: a coordinator on one, and the game's servers on each host machine",
            );
            if hosting != before {
                wizard.set_hosting(hosting);
            }
            style::space_group(ui);
            let label = ui.label("Where players join");
            let mut address = wizard.project().coordinator.clone().unwrap_or_default();
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut address)
                        .hint_text("https://play.example.com:50000")
                        .desired_width(360.0),
                )
                .labelled_by(label.id);
            if field.changed() {
                wizard.set_coordinator(&address);
            }
            let here = if hosting == Hosting::Agents {
                "the coordinator's machine"
            } else {
                "this machine"
            };
            style::muted(
                ui,
                &format!(
                    "https:// with the host and port players reach {here} by, or \
                     http://127.0.0.1:50000 to play on this machine alone."
                ),
            );
            if hosting == Hosting::Agents {
                style::space_group(ui);
                let label = ui.label("Where host machines join the coordinator");
                let mut hosts = wizard
                    .project()
                    .coordinator_for_hosts
                    .clone()
                    .unwrap_or_default();
                let field = ui
                    .add(
                        egui::TextEdit::singleline(&mut hosts)
                            .hint_text("where players join")
                            .desired_width(360.0),
                    )
                    .labelled_by(label.id);
                if field.changed() {
                    wizard.set_coordinator_for_hosts(&hosts);
                }
                style::muted(
                    ui,
                    "Empty if the host machines join where players do; otherwise the address \
                     they reach the coordinator by, as https://10.0.0.2:50000 on a network of \
                     their own. The build makes a folder for the coordinator's machine and one \
                     for each host machine; the coordinator makes the hosts' secret when it \
                     first starts, and its README says how to copy it to them.",
                );
            }
        });
    }
}

fn game(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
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
        style::card_title(ui, "Icon");
        style::muted(
            ui,
            "A square PNG, as 256 by 256 pixels; a larger one is made 256. It is the \
             icon of the game's exe and of its window.",
        );
        style::space_group(ui);
        let icon = wizard.project().icon.clone();
        match &icon {
            Some(path) => ui.label(path.display().to_string()),
            None => style::muted(ui, "No icon: the exe has the system's own."),
        };
        ui.horizontal(|ui| {
            if style::secondary_button(ui, "Choose icon...", true).clicked() {
                if let Some(path) = dialogs.pick_icon() {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.set_icon(Some(&path));
                }
            }
            if icon.is_some() && style::ghost_button(ui, "Remove icon").clicked() {
                let _ = wizard.set_icon(None);
            }
        });
    });
    style::space_group(ui);
    style::card(ui, |ui| {
        let label = style::card_title(ui, "Version");
        let mut version = wizard.project().version.clone().unwrap_or_default();
        let field = ui
            .add(
                egui::TextEdit::singleline(&mut version)
                    .hint_text(placewright_packager::project::DEFAULT_VERSION)
                    .desired_width(160.0),
            )
            .labelled_by(label.id);
        if field.changed() {
            wizard.set_version(&version);
        }
        style::muted(
            ui,
            "One to four numbers separated by dots, as 1.2.3. The exe's properties show \
             it, and the game's name.",
        );
    });
    style::space_group(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Saves");
        ui.label("Where the single-player game and the client keep a player's saves");
        player_saves(ui, wizard);
        style::space_group(ui);
        let label = ui.label("The hosted server's save folder, from the server's folder");
        let mut saves = wizard.project().saves.clone().unwrap_or_default();
        let field = ui
            .add(
                egui::TextEdit::singleline(&mut saves)
                    .hint_text(placewright_packager::project::DEFAULT_SAVES)
                    .desired_width(320.0),
            )
            .labelled_by(label.id);
        if field.changed() {
            wizard.set_saves(&saves);
        }
    });
}

/// Where the player's side keeps saves: in application data under the game's name,
/// in a folder of application data named here, or in one beside the game's exe.
fn player_saves(ui: &mut Ui, wizard: &mut Wizard) {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Where {
        Named,
        Data,
        Beside,
    }
    let saves = wizard.project().player_saves.clone();
    let (now, mut folder) = match &saves {
        None => (Where::Named, String::new()),
        Some(Saves::Data(folder)) => (Where::Data, folder.clone()),
        Some(Saves::Beside(folder)) => (Where::Beside, folder.clone()),
    };
    let mut chosen = now;
    ui.radio_value(
        &mut chosen,
        Where::Named,
        "In the player's application data, in a folder named for the game",
    );
    ui.radio_value(
        &mut chosen,
        Where::Data,
        "In the player's application data, in the folder named below",
    );
    ui.radio_value(
        &mut chosen,
        Where::Beside,
        "Beside the game's exe, in the folder named below, so the game keeps \
         everything in its own folder",
    );
    let mut changed = chosen != now;
    if changed && folder.is_empty() {
        folder = match chosen {
            Where::Beside => "saves".to_owned(),
            _ => wizard.project().name.clone(),
        };
    }
    if chosen != Where::Named {
        let label = ui.label("The save folder, its parts separated by /");
        changed |= ui
            .add(egui::TextEdit::singleline(&mut folder).desired_width(320.0))
            .labelled_by(label.id)
            .changed();
    }
    if changed {
        wizard.set_player_saves(match chosen {
            Where::Named => None,
            Where::Data => Some(Saves::Data(folder)),
            Where::Beside => Some(Saves::Beside(folder)),
        });
    }
}

fn build(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::page_title(ui, "Build");
    style::muted(
        ui,
        "Builds what the project file asks for, as placewright-cli build does. The project \
         is saved first.",
    );
    style::space_section(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Runtimes");
        ui.label(wizard.runtimes().display().to_string());
        let runtimes = Runtimes {
            folder: wizard.runtimes().to_owned(),
        };
        let (programs, web) = runtimes.present();
        let mut held = programs.join(", ");
        if web {
            held.push_str(if held.is_empty() { "" } else { ", " });
            held.push_str("the browser client");
        }
        if held.is_empty() {
            held = "nothing: every output would be skipped".to_owned();
        }
        style::muted(ui, &format!("Holds {held}."));
        if style::secondary_button(ui, "Change runtimes...", !wizard.is_building()).clicked() {
            if let Some(folder) = dialogs.pick_runtimes() {
                wizard.set_runtimes(&folder);
            }
        }
    });
    style::space_group(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Output folder");
        ui.label(wizard.out_folder().display().to_string());
        if style::secondary_button(ui, "Change output folder...", !wizard.is_building()).clicked() {
            if let Some(folder) = dialogs.pick_out() {
                wizard.set_out_folder(&folder);
            }
        }
    });
    style::space_group(ui);
    let building = wizard.is_building();
    if style::primary_button(
        ui,
        if building { "Building..." } else { "Build" },
        !building,
    )
    .clicked()
    {
        save_project(wizard, dialogs);
        if wizard.saved_path().is_some() && !wizard.changed() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.start_build();
        }
    }
    if !wizard.build_log().is_empty() {
        style::space_group(ui);
        style::card(ui, |ui| {
            style::card_title(ui, "Progress");
            for line in wizard.build_log() {
                ui.monospace(line);
            }
        });
    }
    let finished = wizard.build_report().cloned();
    match finished {
        None => {}
        Some(Err(why)) => {
            style::space_group(ui);
            style::card(ui, |ui| {
                style::card_title(ui, "The build failed");
                style::error_text(ui, &why);
            });
        }
        Some(Ok(report)) => {
            style::space_group(ui);
            style::card(ui, |ui| {
                style::card_title(ui, "Report");
                style::muted(ui, &format!("Build {}.", report.build));
                for line in &report.lines {
                    ui.monospace(line);
                }
                style::space_group(ui);
                if style::primary_button(ui, "Open output folder", true).clicked() {
                    dialogs.open_folder(&report.out);
                }
            });
        }
    }
}
