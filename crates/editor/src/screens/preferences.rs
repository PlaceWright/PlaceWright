//! The window of what a person prefers, in every project: a tab for each group that is
//! registered. Each change is in force at once.

use egui::{vec2, DragValue, Margin, RichText, Role, Slider, SliderClamping, Ui, WidgetInfo};

use super::parts;
use super::style::semibold;
use crate::registry::Registry;
use crate::state::State;
use crate::theme::Use;

/// How wide the list of groups and one of them are, and how high.
const GROUPS: f32 = 130.0;
const GROUP: f32 = 440.0;
const HEIGHT: f32 = 300.0;

/// How long a slider is.
const SLIDER: f32 = 150.0;

pub fn show(ui: &mut Ui, state: &mut State, registry: &Registry) {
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
        ui.set_width(GROUPS + GROUP);
        ui.horizontal(|ui| {
            let title = RichText::new("Preferences").font(semibold(17.0));
            ui.label(title.color(state.colour(Use::TextStrong)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                closed |= parts::cross(ui, state, "Close the preferences").clicked();
            });
        });
        ui.add_space(8.0);
        let all = &registry.preferences;
        let Some(open) = all.get(&state.preferring_group).or(all.iter().next()) else {
            return;
        };
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(GROUPS);
                for group in all.iter() {
                    let is_open = group.id == open.id;
                    let name = group.name.as_str();
                    let tab = egui::Button::selectable(is_open, name);
                    let tab = ui.add(tab.min_size(vec2(GROUPS - 12.0, 26.0)).right_text(""));
                    tab.widget_info(|| WidgetInfo::selected(Role::Tab, true, is_open, name));
                    if tab.clicked() {
                        state.preferring_group.clone_from(&group.id);
                    }
                }
            });
            let list = egui::ScrollArea::vertical()
                .id_salt(&open.id)
                .max_height(HEIGHT)
                .min_scrolled_height(HEIGHT)
                .auto_shrink(false);
            list.show(ui, |ui| {
                ui.set_width(GROUP - 20.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.spacing_mut().slider_width = SLIDER;
                // Round what can be ticked, which is else told from the ground by very little.
                let edge = egui::Stroke::new(1.0, state.colour(Use::TextFaint));
                ui.visuals_mut().widgets.inactive.bg_stroke = edge;
                ui.vertical(|ui| (open.draw)(ui, state, registry));
            });
        });
    });
    state.preferring = !closed;
}

/// Rows of a name and what is set.
pub fn rows(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    egui::Grid::new("rows")
        .num_columns(2)
        .min_col_width(GROUP * 0.3)
        .show(ui, draw);
}

/// One of several names, in a grid.
pub fn choice(ui: &mut Ui, name: &str, chosen: &mut String, all: &[String]) {
    ui.label(name);
    let list = egui::ComboBox::from_id_salt(name).selected_text(chosen.as_str());
    let list = list.show_ui(ui, |ui| {
        for one in all {
            ui.selectable_value(chosen, one.clone(), one);
        }
    });
    ui.ctx()
        .accesskit_node_builder(list.response.id, |node| node.set_label(name));
    ui.end_row();
}

/// A number in a grid, to slide or to type. One out of reach from the file stays until it is changed.
pub fn number(ui: &mut Ui, name: &str, value: &mut f32, (least, most): (f32, f32), unit: &str) {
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
