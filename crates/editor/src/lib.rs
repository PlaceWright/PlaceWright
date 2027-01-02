//! The editor: a window with a place's world in the middle, drawn by the engine's own
//! renderer, and its tree and properties beside it.
//!
//! What it does is apart from how it is drawn: [`State`] holds all of it, [`Editor`] lays
//! it out with `egui`, which needs no window, and the [window](shell) is the one part that
//! a test cannot have. Every tool is an entry in the [`registry`], the editor's own too.

pub mod assets;
pub mod building;
mod built_in;
pub mod canvas;
pub mod commands;
pub mod document;
pub mod explorer;
pub mod handles;
pub mod icons;
pub mod making;
pub mod output;
pub mod owners;
pub mod pick;
pub mod playing;
pub mod properties;
mod recovering;
pub mod registry;
mod saving;
mod screens;
pub mod selection;
pub mod settings;
pub mod shell;
pub mod stage;
pub mod state;
mod steady;
pub mod theme;
pub mod themes;
pub mod values;
pub mod view;

use std::path::PathBuf;
use std::time::Duration;

use egui::Ui;

pub use registry::Registry;
pub use state::{Ask, State};

use document::Document;
use output::Level;
use settings::{Preferences, Settings};
use theme::Theme;
use themes::Themes;

/// Whom the editor's own tools are registered by.
pub const OURS: &str = "PlaceWright";

/// How often changed preferences are written, in seconds.
const SAVE_EVERY: f64 = 1.0;

/// How soon it is looked again whether something has come that is waited for.
const COMES: Duration = Duration::from_millis(40);

pub struct Editor {
    pub state: State,
    pub registry: Registry,
    settings: Settings,
    saved: f64,
    /// The theme `egui` was last given.
    styled: Option<Theme>,
}

impl Editor {
    /// An editor whose preferences and themes are kept in `folder`, or with `None` nowhere.
    pub fn new(folder: Option<PathBuf>) -> Editor {
        let (settings, preferences, fault) = Settings::open(folder);
        let themes = Themes::new(settings.themes());
        let mut state = State::new(preferences, themes);
        if let Some(fault) = fault {
            state.output.say(Level::Error, fault);
        }
        let mut registry = Registry::default();
        if let Err(clash) = built_in::add(&mut registry.adding(OURS)) {
            state.output.say(Level::Error, clash);
        }
        if let Some(tool) = registry.tools.iter().next() {
            state.tool.clone_from(&tool.id);
        }
        Editor {
            state,
            registry,
            settings,
            saved: 0.0,
            styled: None,
        }
    }

    /// Does what is due between two pictures: opens what was asked for, sees to the themes
    /// folder and keeps the preferences. `now` is in seconds on any clock that goes forward.
    /// Returns whether there is something new to show for it.
    pub fn tick(&mut self, now: f64) -> bool {
        let before = self.seen();
        self.state.finish_opening();
        self.state.play_turn();
        self.state.save_if_due(now);
        self.state.tick_assets();
        for (level, words) in self.state.themes.look(now) {
            self.state.output.say(level, words);
        }
        if now - self.saved >= SAVE_EVERY {
            self.saved = now;
            self.save();
        }
        before != self.seen()
    }

    /// What may be another after a tick, and is then to be drawn.
    fn seen(&self) -> (Theme, [u64; 2], bool, Option<(u64, u64)>) {
        let state = &self.state;
        let saved = state.edited().is_none_or(Document::is_saved);
        let document = state.document.as_ref();
        let shown = document.map(|document| (document.serial(), document.revision()));
        let said = [state.output.said(), state.assets.heard];
        (state.theme().clone(), said, saved, shown)
    }

    /// How long it may rest before the next [`tick`](Self::tick) at the most, in seconds.
    pub fn rests(&self) -> f64 {
        self.state.play_rests().unwrap_or(themes::LOOK_EVERY)
    }

    /// Writes the preferences, if they changed.
    pub fn save(&mut self) {
        if let Err(error) = self.settings.save(&self.state.preferences) {
            self.state.output.say(Level::Error, error);
        }
    }

    /// Does an action by its id, if there is one and it can be done now.
    pub fn act(&mut self, id: &str) -> bool {
        let found = self.registry.actions.get(id);
        let Some(action) = found.filter(|action| (action.can)(&self.state)) else {
            return false;
        };
        (action.run)(&mut self.state);
        true
    }

    /// Lays out the whole window, and does what the person did in it.
    pub fn ui(&mut self, ui: &mut Ui) {
        let dark = ui.ctx().system_theme() != Some(egui::Theme::Light);
        self.state.set_dark(dark);
        self.style(ui);
        let dropped = ui.input(|input| {
            let files = input.raw.dropped_files.iter();
            files.map(|file| file.path().to_owned()).collect()
        });
        self.state.take_dropped(dropped);
        self.state.assets.in_sight = false;
        screens::show(ui, &mut self.state, &self.registry);
        self.state.assets.pictures.run(ui.ctx());
        if self.state.assets.waits() {
            ui.ctx().request_repaint_after(COMES);
        }
        self.settle(ui);
        while let Some(action) = self.state.take_action() {
            self.act(&action);
        }
        if let Some(text) = self.state.copied.take() {
            ui.ctx().copy_text(text);
        }
    }

    /// Takes what was typed once the person is done with the box, and ends the step that a
    /// drag was once the pointer lets go.
    fn settle(&mut self, ui: &Ui) {
        let (down, called_off) = ui.input(|input| {
            (
                input.pointer.any_down(),
                input.key_pressed(egui::Key::Escape),
            )
        });
        let focused = ui.memory(|memory| memory.focused());
        let typing = self.state.typing.as_ref().map(|typing| typing.id);
        if typing.is_some() && typing != focused {
            self.state.end_typing(called_off);
        }
        if !down {
            self.state.held = None;
            self.state.finish();
        }
    }

    /// Gives `egui` the theme's colours, if the theme is another.
    fn style(&mut self, ui: &mut Ui) {
        let theme = self.state.theme();
        if self.styled.as_ref() == Some(theme) {
            return;
        }
        if self.styled.is_none() {
            screens::style::set_up(ui.ctx());
        }
        screens::style::apply(ui.ctx(), theme);
        self.styled = Some(theme.clone());
        let style = ui.ctx().global_style();
        ui.set_style(style);
        // What was laid out with the last one is laid out again.
        ui.ctx().request_repaint();
    }

    /// The preferences as they stand.
    pub fn preferences(&self) -> &Preferences {
        &self.state.preferences
    }
}
