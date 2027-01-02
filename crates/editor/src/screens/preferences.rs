//! The window of what a person prefers, in every project. Each change is in force at once.

use egui::{DragValue, Margin, RichText, Slider, SliderClamping, Ui};

use super::parts;
use super::style::semibold;
use crate::state::State;
use crate::theme::Use;

const WIDTH: f32 = 440.0;

/// How long a slider is.
const SLIDER: f32 = 150.0;

pub fn show(ui: &mut Ui, state: &mut State) {
    if !state.preferring {
        return;
    }
    let mut closed = ui.input(|input| input.key_pressed(egui::Key::Escape));
    let window = egui::Window::new("Preferences")
        .title_bar(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ui.ctx().content_rect().center())
        .frame(egui::Frame::window(ui.style()).inner_margin(Margin::same(18)));
    window.show(ui.ctx(), |ui| {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.spacing_mut().slider_width = SLIDER;
        // Round what can be ticked, which is else told from the ground by very little.
        let edge = egui::Stroke::new(1.0, state.colour(Use::TextFaint));
        ui.visuals_mut().widgets.inactive.bg_stroke = edge;
        ui.horizontal(|ui| {
            let title = RichText::new("Preferences").font(semibold(17.0));
            ui.label(title.color(state.colour(Use::TextStrong)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                closed |= parts::cross(ui, state, "Close the preferences").clicked();
            });
        });
        heading(ui, state, "The editor");
        egui::Grid::new("preferences of the editor")
            .num_columns(2)
            .min_col_width(WIDTH * 0.3)
            .show(ui, |ui| theme(ui, state));
        ui.checkbox(
            &mut state.preferences.auto_save,
            "Save by itself, as things are changed",
        );
        heading(ui, state, "The view");
        egui::Grid::new("preferences of the view")
            .num_columns(2)
            .min_col_width(WIDTH * 0.3)
            .show(ui, |ui| {
                let prefers = &mut state.preferences;
                number(
                    ui,
                    "Camera speed",
                    &mut prefers.camera_speed,
                    (1.0, 1000.0),
                    " studs a second",
                );
                number(
                    ui,
                    "Move by",
                    &mut prefers.move_step,
                    (0.01, 1000.0),
                    " studs",
                );
                number(
                    ui,
                    "Turn by",
                    &mut prefers.turn_step,
                    (0.01, 180.0),
                    "\u{b0}",
                );
            });
        ui.checkbox(&mut state.preferences.snap, "Move and turn in those steps");
    });
    state.preferring = !closed;
}

fn heading(ui: &mut Ui, state: &State, words: &str) {
    ui.add_space(4.0);
    let words = RichText::new(words).font(semibold(13.0));
    ui.label(words.color(state.colour(Use::TextStrong)));
}

/// A number, to slide or to type. One out of reach from the file stays until it is changed.
fn number(ui: &mut Ui, name: &str, value: &mut f32, (least, most): (f32, f32), unit: &str) {
    ui.label(name);
    ui.horizontal(|ui| {
        let slider = ui.add(
            Slider::new(value, least..=most)
                .logarithmic(true)
                .max_decimals(2)
                .clamping(SliderClamping::Edits)
                .show_value(false),
        );
        let box_ = DragValue::new(value)
            .range(least..=most)
            .clamp_existing_to_range(false)
            .max_decimals(2)
            .suffix(unit);
        for drawn in [slider, ui.add(box_)] {
            ui.ctx()
                .accesskit_node_builder(drawn.id, |node| node.set_label(name));
        }
    });
    ui.end_row();
}

fn theme(ui: &mut Ui, state: &mut State) {
    let names: Vec<String> = (state.themes.all())
        .map(|theme| theme.name().to_owned())
        .collect();
    let label = ui.label("Theme");
    let chosen = &mut state.preferences.theme;
    let shown = chosen.clone().unwrap_or_else(|| "System".to_owned());
    let list = egui::ComboBox::from_id_salt("theme").selected_text(shown);
    let list = list.show_ui(ui, |ui| {
        ui.selectable_value(chosen, None, "System");
        for name in names {
            ui.selectable_value(chosen, Some(name.clone()), name);
        }
    });
    list.response.labelled_by(label.id);
    ui.end_row();
}
