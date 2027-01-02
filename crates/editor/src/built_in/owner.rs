//! Who owns an instance, in the explorer's rows and above the properties: the file it is in
//! and who changes that, or what made it in the running game.

use std::path::Path;

use egui::{Button, RichText, Ui};
use placewright_core::InstanceId;

use super::play::KEEP;
use crate::document::Document;
use crate::icons::Icon;
use crate::owners::Owner;
use crate::playing::Made;
use crate::state::{Ask, State};
use crate::theme::Use;

/// What is known of who owns an instance.
enum Known {
    Owned(Owner),
    /// A script or a person made it in the running game, or the engine did.
    Running(Made),
}

fn known(state: &State, id: InstanceId) -> Option<Known> {
    let edited = state.edited()?;
    Some(match state.made(id) {
        None => Known::Owned(edited.owner(id)),
        Some(Made::Place(own)) => Known::Owned(edited.owner(own)),
        Some(made) => Known::Running(made),
    })
}

/// The mark at the end of an instance's row in the explorer, and what it says, for what is
/// not changed here or is in no file.
pub fn mark(state: &State, id: InstanceId) -> Option<(Icon, &'static str)> {
    match known(state, id)? {
        Known::Owned(Owner::Editor(_)) => None,
        Known::Owned(Owner::Code(_)) => Some((Icon::Code, "Code, which is changed in VS Code")),
        Known::Owned(Owner::PlaceFile(_)) => Some((
            Icon::PlaceFile,
            "In a place file, which is changed in Studio",
        )),
        Known::Running(_) => Some((Icon::Running, "In the running game alone")),
    }
}

/// Says above the properties who owns what is selected. What is to be done about it is
/// beside that.
pub fn show(ui: &mut Ui, state: &mut State) {
    if let [id] = *state.selection.ids() {
        if let (Some(known), Some(edited)) = (known(state, id), state.edited()) {
            let is_code = matches!(known, Known::Owned(Owner::Code(_)))
                || matches!(known, Known::Running(Made::Script { .. }));
            let (words, file, line) = words(edited, &known);
            let response = ui.add(
                egui::Label::new(RichText::new(&words).color(state.colour(Use::TextFaint)))
                    .truncate(),
            );
            response.on_hover_text(words);
            if let Some(file) = file.filter(|_| is_code) {
                if ui.button("Open in VS Code").clicked() {
                    state.ask(Ask::ShowCode(file, line));
                }
            }
        }
    }
    if state.shows_game() {
        ui.add_space(2.0);
        let words = RichText::new("Changes here are to the running game alone");
        ui.add(egui::Label::new(words.color(state.colour(Use::Warning))).wrap());
        let why = state.cannot_keep();
        let keep = ui.add_enabled(why.is_none(), Button::new("Keep in project"));
        if keep.clicked() {
            state.act(KEEP);
        }
        keep.on_hover_text("Write what you changed in it to its file")
            .on_disabled_hover_text(why.unwrap_or_default());
    }
    ui.add_space(4.0);
}

/// What is said of it, with the file and the line that are meant.
fn words(edited: &Document, known: &Known) -> (String, Option<std::path::PathBuf>, Option<usize>) {
    let name = |file: &Path| edited.file_name(file);
    let owned = |file: &Path| Some(file.to_path_buf());
    match known {
        Known::Owned(Owner::Editor(Some(file))) => (format!("In {}", name(file)), None, None),
        Known::Owned(Owner::Editor(None)) => ("In no file yet".to_owned(), None, None),
        Known::Owned(Owner::Code(Some(file))) => {
            (format!("Code, in {}", name(file)), owned(file), None)
        }
        Known::Owned(Owner::Code(None)) => ("Code, in no file yet".to_owned(), None, None),
        Known::Owned(Owner::PlaceFile(file)) => {
            let words = format!("In {}, which is changed in Studio", name(file));
            (words, None, None)
        }
        Known::Running(Made::Script {
            name: script,
            line,
            file,
        }) => {
            let script = file.as_deref().map_or_else(|| script.clone(), name);
            let words = format!("Made by {script}, line {line}");
            (words, file.as_deref().and_then(owned), Some(*line))
        }
        Known::Running(Made::Hand) => ("Made here, in the running game".to_owned(), None, None),
        Known::Running(_) => (
            "Made by the engine, in the running game".to_owned(),
            None,
            None,
        ),
    }
}
