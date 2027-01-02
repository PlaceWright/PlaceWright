//! What is in the menus and on the bar.

use std::rc::Rc;

use egui::{Key, KeyboardShortcut, Modifiers, Ui};

use crate::commands::{may_leave, History};
use crate::document::Document;
use crate::icons::Icon;
use crate::making::folder_name;
use crate::registry::{Action, Adding, Button, MenuEntry, MenuItem, Registry, Shortcut};
use crate::state::{Ask, State};

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    to.action(
        Action::new("open", "Open project\u{2026}", |state| {
            state.ask(Ask::ChooseProject);
        })
        .about("Open a project by its folder"),
    )?;
    to.action(Action::new("new", "New project\u{2026}", State::start_new))?;
    to.action(
        Action::new("import", "Import a place file\u{2026}", |state| {
            state.ask(Ask::ChoosePlace);
        })
        .about("Make a project of a .rbxl or .rbxlx file, which stays as it is"),
    )?;
    let can_bring = |state: &State| {
        let document = state.document.as_ref();
        document.is_some_and(Document::can_be_brought_in)
    };
    to.action(
        Action::new("bring-in", "Bring into the project", State::bring_in)
            .about("Make a folder of this place file in the project, to change it here")
            .can(can_bring),
    )?;
    to.action(
        Action::new("save", "Save", State::save_now)
            .about("Write what was changed to the project's files")
            .can(|state| state.document.as_ref().is_some_and(|it| !it.is_saved())),
    )?;
    to.action(
        Action::new("auto-save", "Save by itself", |state| {
            state.preferences.auto_save = !state.preferences.auto_save;
        })
        .about("Write each change to the project's files as it is made")
        .on(|state| state.preferences.auto_save),
    )?;
    to.action(Action::new("close", "Close", State::close).can(|state| state.document.is_some()))?;
    to.action(Action::new("quit", "Quit", State::quit))?;
    to.action(
        Action::new("focus", "Look at the selection", State::look_at_selected)
            .about("Bring the camera to what is selected")
            .can(|state| !state.selection.is_empty()),
    )?;
    to.action(
        Action::new("select-none", "Select nothing", |state| {
            // What is being done is called off first.
            if !state.call_off() {
                state.selection.clear();
            }
        })
        .can(|state| state.document.is_some()),
    )?;
    to.action(
        Action::new("undo", "Undo", State::undo)
            .named(|state| Some(format!("Undo {}", lower(history(state)?.undo_name()?))))
            .can(|state| history(state).is_some_and(|all| all.undo_name().is_some())),
    )?;
    to.action(
        Action::new("redo", "Redo", State::redo)
            .named(|state| Some(format!("Redo {}", lower(history(state)?.redo_name()?))))
            .can(|state| history(state).is_some_and(|all| all.redo_name().is_some())),
    )?;
    to.action(
        Action::new("rename", "Rename", |state| {
            state.reveal_selected();
            state.explorer.search.clear();
            state.explorer.naming = state.selection.last();
        })
        .can(|state| {
            let one = state.selection.ids().len() == 1;
            one && state.can_change() && can_leave(state)
        }),
    )?;
    to.action(
        Action::new("delete", "Delete", |state| {
            let ids = state.outermost_selected();
            state.edit("Delete", |edit| {
                ids.iter().try_for_each(|id| edit.remove(*id))
            });
        })
        .can(|state| state.can_change() && can_leave(state)),
    )?;
    to.action(
        Action::new("interfaces", "Show interfaces", |state| {
            state.preferences.interfaces = !state.preferences.interfaces;
        })
        .about("Show the place's own interfaces, in StarterGui and in the world")
        .can(|state| state.document.is_some())
        .on(|state| state.preferences.interfaces),
    )?;
    to.action(
        Action::new("every-service", "Show every service", |state| {
            state.preferences.every_service = !state.preferences.every_service;
        })
        .about("List the services that are the engine's own business too")
        .on(|state| state.preferences.every_service),
    )?;
    to.action(
        Action::new("themes-folder", "Open the themes folder", |state| {
            if let Some(folder) = state.themes.folder() {
                let folder = folder.to_owned();
                state.ask(Ask::ShowFolder(folder));
            }
        })
        .can(|state| state.themes.folder().is_some()),
    )?;

    for (action, icon) in [
        ("open", Icon::Open),
        ("undo", Icon::Undo),
        ("redo", Icon::Redo),
        ("focus", Icon::Focus),
        ("interfaces", Icon::Interfaces),
    ] {
        to.button(Button {
            id: action.to_owned(),
            action: action.to_owned(),
            icon,
        })?;
    }

    let of = |id: &str| MenuItem::Action(id.to_owned());
    let drawn = |draw: fn(&mut Ui, &mut State, &Registry)| MenuItem::Drawn(Rc::new(draw));
    for (menu, group, id, item) in [
        ("File", "place", "new", of("new")),
        ("File", "place", "open", of("open")),
        ("File", "place", "recent", drawn(recent)),
        ("File", "place", "import", of("import")),
        ("File", "place", "bring-in", of("bring-in")),
        ("File", "place", "close", of("close")),
        ("File", "save", "save", of("save")),
        ("File", "save", "auto-save", of("auto-save")),
        ("File", "leave", "quit", of("quit")),
        ("Edit", "history", "undo", of("undo")),
        ("Edit", "history", "redo", of("redo")),
        ("Edit", "change", "rename", of("rename")),
        ("Edit", "change", "delete", of("delete")),
        ("Edit", "selection", "select-none", of("select-none")),
        ("View", "camera", "focus", of("focus")),
        ("View", "camera", "camera-speed", drawn(camera_speed)),
        ("View", "shown", "interfaces", of("interfaces")),
        ("View", "shown", "every-service", of("every-service")),
        ("View", "look", "theme", drawn(theme)),
    ] {
        to.menu(MenuEntry {
            id: id.to_owned(),
            menu: menu.to_owned(),
            group: group.to_owned(),
            item,
        })?;
    }

    for (modifiers, key, action) in [
        (Modifiers::COMMAND, Key::N, "new"),
        (Modifiers::COMMAND, Key::O, "open"),
        (Modifiers::COMMAND, Key::S, "save"),
        (Modifiers::COMMAND, Key::Q, "quit"),
        (Modifiers::COMMAND, Key::Z, "undo"),
        (Modifiers::COMMAND, Key::Y, "redo"),
        (Modifiers::COMMAND | Modifiers::SHIFT, Key::Z, "redo"),
        (Modifiers::NONE, Key::F2, "rename"),
        (Modifiers::NONE, Key::Delete, "delete"),
        (Modifiers::NONE, Key::Backspace, "delete"),
        (Modifiers::NONE, Key::F, "focus"),
        (Modifiers::NONE, Key::Escape, "select-none"),
    ] {
        to.shortcut(Shortcut {
            keys: KeyboardShortcut::new(modifiers, key),
            action: action.to_owned(),
        })?;
    }
    Ok(())
}

fn history(state: &State) -> Option<&History> {
    state.document.as_ref().map(Document::history)
}

/// What a step is called within a line of a menu.
fn lower(name: &str) -> String {
    let mut letters = name.chars();
    let first = letters.next().map(|first| first.to_lowercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// Whether all that is selected may be deleted and named.
fn can_leave(state: &State) -> bool {
    let ids = state.selection.ids();
    let Some(document) = &state.document else {
        return false;
    };
    !ids.is_empty() && ids.iter().all(|id| may_leave(document.model(), *id))
}

/// The view's tools by the keys, as Studio has them.
pub fn tools(to: &mut Adding<'_>) -> Result<(), String> {
    for (tool, name, key) in [
        ("select", "Select", Key::Num1),
        ("move", "Move", Key::Num2),
        ("resize", "Resize", Key::Num3),
        ("turn", "Turn", Key::Num4),
    ] {
        let id = format!("tool-{tool}");
        let take = move |state: &mut State| tool.clone_into(&mut state.tool);
        to.action(
            Action::new(&id, name, take)
                .can(|state| state.document.is_some() && !state.is_changing())
                .on(move |state| state.tool == tool),
        )?;
        to.menu(MenuEntry {
            id: id.clone(),
            menu: "Build".to_owned(),
            group: "tools".to_owned(),
            item: MenuItem::Action(id.clone()),
        })?;
        to.shortcut(Shortcut {
            keys: KeyboardShortcut::new(Modifiers::COMMAND, key),
            action: id,
        })?;
    }
    Ok(())
}

fn recent(ui: &mut Ui, state: &mut State, _: &Registry) {
    let places = state.preferences.recent.clone();
    ui.add_enabled_ui(!places.is_empty(), |ui| {
        ui.menu_button("Opened lately", |ui| {
            for path in places {
                let entry = ui.button(folder_name(&path));
                if entry.on_hover_text(path.display().to_string()).clicked() {
                    state.open(path);
                    ui.close();
                }
            }
        });
    });
}

fn camera_speed(ui: &mut Ui, state: &mut State, _: &Registry) {
    ui.horizontal(|ui| {
        // In line with the words of the entries round it.
        ui.add_space(2.0);
        let label = ui.label("Camera speed");
        let speed = egui::DragValue::new(&mut state.preferences.camera_speed)
            .range(1.0..=1000.0)
            .speed(1.0)
            .suffix(" studs a second");
        ui.add(speed).labelled_by(label.id);
    });
}

/// The themes: the one for the computer's setting, or any by name; and which two go with that
/// setting.
fn theme(ui: &mut Ui, state: &mut State, registry: &Registry) {
    let names: Vec<String> = state
        .themes
        .all()
        .map(|theme| theme.name().to_owned())
        .collect();
    ui.menu_button("Theme", |ui| {
        ui.set_min_width(200.0);
        let chosen = &mut state.preferences.theme;
        if ui.radio(chosen.is_none(), "System").clicked() {
            *chosen = None;
        }
        for name in &names {
            if ui.radio(chosen.as_ref() == Some(name), name).clicked() {
                *chosen = Some(name.clone());
            }
        }
        ui.separator();
        for (title, of_system) in [
            ("System, when light", &mut state.preferences.light_theme),
            ("System, when dark", &mut state.preferences.dark_theme),
        ] {
            ui.menu_button(title, |ui| {
                for name in &names {
                    if ui.radio(of_system == name, name).clicked() {
                        of_system.clone_from(name);
                    }
                }
            });
        }
        ui.separator();
        if let Some(action) = registry.actions.get("themes-folder") {
            let button = egui::Button::new(&action.name);
            if ui.add_enabled(state.can(action), button).clicked() {
                state.act(&action.id);
                ui.close();
            }
        }
    });
}
