//! The list of every class that can be put in a place, to look through by name.

use egui::{Key, Rect, Role, Sense, TextStyle, WidgetInfo};

use super::parts::{self, ROW};
use super::style::semibold;
use crate::icons::of_class;
use crate::state::State;
use crate::theme::Use;

/// How many rows are in sight.
const ROWS: usize = 12;

/// Every class that can be made.
fn classes(state: &State) -> Vec<String> {
    let Some(document) = &state.document else {
        return Vec::new();
    };
    let all = document.model().class_db().classes().filter(|class| {
        let tags = class.tags();
        !tags.service && !tags.not_creatable && !tags.deprecated
    });
    let mut names: Vec<String> = all.map(|class| class.name().to_string()).collect();
    names.sort();
    names
}

/// The classes whose names hold what was typed: first those that begin with it.
fn found(names: Vec<String>, typed: &str) -> Vec<String> {
    let typed = typed.trim().to_lowercase();
    let mut found: Vec<_> = names
        .into_iter()
        .filter_map(|name| Some((name.to_lowercase().find(&typed)?, name)))
        .collect();
    found.sort_by_key(|(at, name)| (*at > 0, name.len() * usize::from(!typed.is_empty())));
    found.into_iter().map(|(_, name)| name).collect()
}

/// Draws the list over the view, while it is open.
pub fn show(ui: &mut egui::Ui, state: &mut State) {
    let Some(mut typed) = state.inserting.take() else {
        return;
    };
    let mut open = state.can_change();
    let mut chosen = None;
    let window = egui::Window::new("Insert an object")
        .title_bar(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO);
    window.show(ui.ctx(), |ui| {
        ui.set_width(300.0);
        ui.horizontal(|ui| {
            let heading = egui::RichText::new("Insert an object").font(semibold(13.0));
            ui.label(heading.color(state.colour(Use::TextStrong)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open &= !parts::cross(ui, state, "Close the list").clicked();
            });
        });
        let search = parts::search(ui, state, &mut typed, "Search classes");
        let entered = search.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if !search.has_focus() && !entered {
            search.request_focus();
        }
        let names = found(classes(state), &typed);
        if entered {
            chosen = names.first().cloned();
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let list = egui::ScrollArea::vertical()
            .max_height(ROW * ROWS as f32)
            .auto_shrink(false);
        list.show_rows(ui, ROW, names.len(), |ui, rows| {
            for n in rows {
                let first = n == 0 && !typed.is_empty();
                if row(ui, state, &names[n], first) {
                    chosen = Some(names[n].clone());
                }
            }
        });
    });
    match chosen {
        Some(class) => state.insert(&class, None),
        None if open => state.inserting = Some(typed),
        None => {}
    }
}

/// A class, and whether it was clicked. The `first` is what Enter puts in.
fn row(ui: &mut egui::Ui, state: &State, name: &str, first: bool) -> bool {
    let wide = egui::vec2(ui.available_width(), ROW);
    let (rect, response) = ui.allocate_exact_size(wide, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::ListBoxOption, true, name));
    if response.hovered() || first {
        let round = egui::CornerRadius::same(3);
        let ground = state.colour(Use::Hovered);
        ui.painter().rect_filled(rect, round, ground);
    }
    if let Some(document) = &state.document {
        let icon = of_class(document.model().class_db(), name);
        let at = rect.min + egui::vec2(4.0, 2.5);
        let square = Rect::from_min_size(at, egui::Vec2::splat(15.0));
        icon.paint(ui.painter(), square, state.colour(icon.colour()));
    }
    let words = Rect::from_min_max(rect.min + egui::vec2(25.0, 0.0), rect.max);
    parts::line(ui, words, name, TextStyle::Body, Use::Text, state);
    response.clicked()
}
