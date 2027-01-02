//! The bar on top: the menus, the buttons and the view's tools, and the shortcuts to all of
//! them.

use egui::{Button, Event, Key, KeyboardShortcut, Modifiers, Role, Ui, WidgetInfo};

use super::parts;
use crate::registry::{Action, MenuItem, Registry};
use crate::settings::PanelPrefers;
use crate::state::State;
use crate::theme::Use;

/// The menu that the panels are listed in, whoever added them.
const VIEW: &str = "View";

pub fn show(ui: &mut Ui, state: &mut State, registry: &Registry) {
    // As high as its buttons, so that the words are level with them.
    ui.spacing_mut().interact_size.y = parts::BUTTON;
    egui::MenuBar::new().ui(ui, |ui| {
        for name in registry.menu_names() {
            ui.menu_button(name, |ui| menu(ui, state, registry, name));
        }
        ui.separator();
        for button in registry.buttons.iter() {
            let Some(action) = registry.actions.get(&button.action) else {
                continue;
            };
            let on = action.on.as_ref().map(|on| on(state));
            let help = help(ui, registry, action);
            ui.add_enabled_ui(state.can(action), |ui| {
                let drawn = parts::icon_button(ui, state, button.icon, &action.name, on);
                if drawn.on_hover_text(help).clicked() {
                    state.act(&action.id);
                }
            });
        }
        if state.document.is_some() {
            ui.separator();
            for tool in registry.tools.iter() {
                let on = Some(state.tool == tool.id);
                let drawn = parts::icon_button(ui, state, tool.icon, &tool.name, on);
                let help = format!("{}\n{}", tool.name, tool.about);
                if drawn.on_hover_text(help).clicked() {
                    state.tool.clone_from(&tool.id);
                }
            }
        }
        let mut brings = false;
        if let Some(document) = state.edited() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let name = egui::RichText::new(document.title())
                    .font(super::style::semibold(13.0))
                    .color(state.colour(Use::TextStrong));
                ui.label(name)
                    .on_hover_text(document.path().display().to_string());
                if state.is_playing() {
                    let (words, about) = match state.shows_game() {
                        true => (
                            "playing",
                            "What you change now is changed in the running game alone",
                        ),
                        false => ("starting the game", "The game is not there yet"),
                    };
                    let words = egui::RichText::new(words);
                    ui.label(words.color(state.colour(Use::Link)))
                        .on_hover_text(about);
                }
                if document.can_be_brought_in() && !state.is_playing() {
                    let button = Button::new("Bring into the project").frame(true);
                    brings = ui.add(button.fill(state.colour(Use::Button))).clicked();
                }
                if !document.is_saved() {
                    let words = egui::RichText::new("not saved");
                    let why = match document.refused() {
                        [] => "Ctrl+S writes what was changed to the project's files".to_owned(),
                        refused => refused.join("\n"),
                    };
                    let colour = match document.refused().is_empty() {
                        true => Use::TextFaint,
                        false => Use::Warning,
                    };
                    ui.label(words.color(state.colour(colour)))
                        .on_hover_text(why);
                }
                if let Some(why) = document.only_looked_at() {
                    let words = egui::RichText::new("only to look at");
                    ui.label(words.color(state.colour(Use::Warning)))
                        .on_hover_text(why);
                }
            });
        }
        if brings {
            state.bring_in();
        }
    });
}

/// Lists what is in a menu.
pub fn menu(ui: &mut Ui, state: &mut State, registry: &Registry, name: &str) {
    ui.set_min_width(210.0);
    let mut group: Option<&str> = None;
    for entry in registry.menus.iter().filter(|entry| entry.menu == name) {
        if group.is_some_and(|group| group != entry.group) {
            ui.separator();
        }
        group = Some(&entry.group);
        match &entry.item {
            MenuItem::Drawn(draw) => draw(ui, state, registry),
            MenuItem::Action(id) => {
                if let Some(action) = registry.actions.get(id) {
                    action_entry(ui, state, registry, action);
                }
            }
        }
    }
    if name == VIEW && registry.panels.iter().next().is_some() {
        ui.separator();
        for panel in registry.panels.iter() {
            let PanelPrefers { shown, size } = state.panel(panel);
            let mut now = shown;
            if ui.checkbox(&mut now, &panel.name).changed() {
                state.set_panel(panel, PanelPrefers { shown: now, size });
            }
        }
    }
}

fn action_entry(ui: &mut Ui, state: &mut State, registry: &Registry, action: &Action) {
    let enabled = state.can(action);
    let keys = keys_of(ui, registry, action).unwrap_or_default();
    let name = action.called(state);
    let clicked = match &action.on {
        Some(on) => {
            let mut on = on(state);
            ui.add_enabled_ui(enabled, |ui| ui.checkbox(&mut on, name).changed())
                .inner
        }
        None => {
            let drawn = ui.add_enabled(enabled, Button::new(name.as_str()).shortcut_text(keys));
            drawn.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name.as_str()));
            drawn.clicked()
        }
    };
    if clicked {
        state.act(&action.id);
        ui.close();
    }
}

fn keys_of(ui: &Ui, registry: &Registry, action: &Action) -> Option<String> {
    let mut all = registry.shortcuts.iter();
    let found = all.find(|shortcut| shortcut.action == action.id)?;
    Some(ui.ctx().format_shortcut(&found.keys))
}

/// What is said of an action while the pointer is on its button.
pub(crate) fn help(ui: &Ui, registry: &Registry, action: &Action) -> String {
    let keys = keys_of(ui, registry, action).map_or(String::new(), |keys| format!(" ({keys})"));
    match action.about.is_empty() {
        true => format!("{}{keys}", action.name),
        false => format!("{}{keys}\n{}", action.name, action.about),
    }
}

/// The menu of what is done to what is selected, which a click with the right button opens.
pub const EDIT: &str = "Edit";

/// The keys that a box someone types in has its own use for, with Ctrl.
const OF_TYPING: &[Key] = &[Key::A, Key::C, Key::V, Key::X, Key::Y, Key::Z];

/// Has the actions done whose shortcuts were pressed. A key that types is left to what is
/// being typed in.
pub fn shortcuts(ui: &Ui, state: &mut State, registry: &Registry) {
    let typing = ui.ctx().text_edit_focused() || state.is_typing();
    if !typing {
        clipboard_keys(ui);
    }
    // Those of more keys first: Ctrl+Shift+F is not Ctrl+F.
    let mut all: Vec<_> = registry.shortcuts.iter().collect();
    let held = |keys: &KeyboardShortcut| {
        let Modifiers {
            alt,
            ctrl,
            shift,
            command,
            ..
        } = keys.modifiers;
        [alt, ctrl, shift, command]
            .into_iter()
            .filter(|held| *held)
            .count()
    };
    all.sort_by_key(|shortcut| std::cmp::Reverse(held(&shortcut.keys)));
    for shortcut in all {
        let plain = !shortcut.keys.modifiers.command && !shortcut.keys.modifiers.alt;
        let of_typing = plain || OF_TYPING.contains(&shortcut.keys.logical_key);
        if typing && of_typing {
            continue;
        }
        if ui.input_mut(|input| input.consume_shortcut(&shortcut.keys)) {
            state.act(&shortcut.action);
        }
    }
}

/// The window tells of Ctrl+C, Ctrl+X and Ctrl+V as what they do to words. Nobody types
/// words now, so they are keys like the others.
fn clipboard_keys(ui: &Ui) {
    ui.input_mut(|input| {
        for event in &mut input.events {
            let key = match event {
                Event::Copy => Key::C,
                Event::Cut => Key::X,
                Event::Paste(_) => Key::V,
                _ => continue,
            };
            *event = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            };
        }
    });
}
