//! Play and Stop, and keeping in the project what was changed in the running game.

use egui::{Key, KeyboardShortcut, Modifiers};

use crate::icons::Icon;
use crate::registry::{Action, Adding, Button, MenuEntry, MenuItem, Shortcut};
use crate::state::State;

/// The action that keeps what was changed.
pub const KEEP: &str = "keep-in-project";

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    to.action(
        Action::new("play", "Play", State::play)
            .about("Play the place as it is here, saved or not")
            .can(State::can_play),
    )?;
    to.action(
        Action::new("stop", "Stop", State::stop)
            .about("End the game, and go back to the place as it was")
            .can(State::is_playing),
    )?;
    to.action(
        Action::new(KEEP, "Keep in project", State::keep_in_project)
            .about("Write what you changed in the running game to the project")
            .can(|state| state.cannot_keep().is_none()),
    )?;
    for (action, icon, modifiers) in [
        ("play", Icon::Play, Modifiers::NONE),
        ("stop", Icon::Stop, Modifiers::SHIFT),
    ] {
        to.button(Button {
            id: action.to_owned(),
            action: action.to_owned(),
            icon,
        })?;
        to.shortcut(Shortcut {
            keys: KeyboardShortcut::new(modifiers, Key::F5),
            action: action.to_owned(),
        })?;
    }
    for action in ["play", "stop", KEEP] {
        to.menu(MenuEntry {
            id: action.to_owned(),
            menu: "Game".to_owned(),
            group: if action == KEEP { "keep" } else { "play" }.to_owned(),
            item: MenuItem::Action(action.to_owned()),
        })?;
    }
    Ok(())
}
