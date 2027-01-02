//! The bar on top: the menus, the buttons and the view's tools, and the shortcuts to all of
//! them.

use egui::{Button, KeyboardShortcut, Modifiers, Ui};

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
        if let Some(document) = &state.document {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let name = egui::RichText::new(document.name())
                    .font(super::style::semibold(13.0))
                    .color(state.colour(Use::TextStrong));
                ui.label(name)
                    .on_hover_text(document.path().display().to_string());
            });
        }
    });
}

fn menu(ui: &mut Ui, state: &mut State, registry: &Registry, name: &str) {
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
    let clicked = match &action.on {
        Some(on) => {
            let mut on = on(state);
            ui.add_enabled_ui(enabled, |ui| ui.checkbox(&mut on, &action.name).changed())
                .inner
        }
        None => {
            let button = Button::new(&action.name).shortcut_text(keys);
            ui.add_enabled(enabled, button).clicked()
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
fn help(ui: &Ui, registry: &Registry, action: &Action) -> String {
    let keys = keys_of(ui, registry, action).map_or(String::new(), |keys| format!(" ({keys})"));
    match action.about.is_empty() {
        true => format!("{}{keys}", action.name),
        false => format!("{}{keys}\n{}", action.name, action.about),
    }
}

/// Has the actions done whose shortcuts were pressed. A key that types is left to what is
/// being typed in.
pub fn shortcuts(ui: &Ui, state: &mut State, registry: &Registry) {
    let typing = ui.ctx().text_edit_focused();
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
        if typing && plain {
            continue;
        }
        if ui.input_mut(|input| input.consume_shortcut(&shortcut.keys)) {
            state.act(&shortcut.action);
        }
    }
}
