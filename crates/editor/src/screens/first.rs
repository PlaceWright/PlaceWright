//! What is shown with no place open: a way to open a project or make one, and those opened lately.

use egui::{vec2, Align2, Button, CornerRadius, Frame, Margin, RichText, Sense, TextStyle, Ui};

use super::{parts, style};
use crate::making::folder_name;
use crate::output::Level;
use crate::state::{Ask, State};
use crate::theme::Use;

const WIDTH: f32 = 460.0;

pub fn show(ui: &mut Ui, state: &mut State) {
    let ground = Frame::new().fill(state.colour(Use::Window));
    egui::CentralPanel::no_frame().frame(ground).show(ui, |ui| {
        if let Some(name) = state.tell_opening() {
            opening(ui, state, &name);
            return;
        }
        ui.add_space((ui.available_height() * 0.16).max(12.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(WIDTH);
            let name = RichText::new("PlaceWright").font(style::semibold(26.0));
            ui.label(name.color(state.colour(Use::TextStrong)));
            ui.add_space(14.0);
            let open = RichText::new("Open a project\u{2026}")
                .font(style::semibold(14.0))
                .color(state.colour(Use::TextOnAccent));
            let open = Button::new(open)
                .fill(state.colour(Use::Accent))
                .min_size(vec2(180.0, 34.0));
            if ui.add(open).clicked() {
                state.ask(Ask::ChooseProject);
            }
            ui.add_space(4.0);
            if ui.button("New project\u{2026}").clicked() {
                state.start_new();
            }
            if ui.button("Import a place file\u{2026}").clicked() {
                state.ask(Ask::ChoosePlace);
            }
            ui.add_space(6.0);
            let hint = "or drop a project's folder, a .rbxl or a .rbxlx here";
            ui.label(RichText::new(hint).color(state.colour(Use::TextFaint)));
            ui.add_space(18.0);
            recent(ui, state);
            troubles(ui, state);
        });
    });
}

fn recent(ui: &mut Ui, state: &mut State) {
    if state.preferences.recent.is_empty() {
        return;
    }
    let card = Frame::new()
        .fill(state.colour(Use::Panel))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10));
    card.show(ui, |ui| {
        ui.set_width(WIDTH - 20.0);
        ui.vertical(|ui| {
            let title = RichText::new("Opened lately").font(style::semibold(12.5));
            ui.label(title.color(state.colour(Use::TextFaint)));
            ui.add_space(2.0);
            for path in state.preferences.recent.clone() {
                let size = vec2(ui.available_width(), 38.0);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let name = folder_name(&path);
                let info = || egui::WidgetInfo::labeled(egui::Role::Button, true, &name);
                response.widget_info(info);
                if response.hovered() || response.has_focus() {
                    let round = CornerRadius::same(4);
                    ui.painter()
                        .rect_filled(rect, round, state.colour(Use::Hovered));
                }
                let inner = rect.shrink2(vec2(8.0, 3.0));
                let (top, bottom) = inner.split_top_bottom_at_fraction(0.55);
                parts::line(ui, top, &name, TextStyle::Body, Use::Text, state);
                let folder = path.parent().unwrap_or(&path).display().to_string();
                parts::line(ui, bottom, &folder, TextStyle::Small, Use::TextFaint, state);
                if response.clicked() {
                    state.open(path);
                }
            }
        });
    });
}

/// The last thing that went wrong, as there is no output to read it in.
fn troubles(ui: &mut Ui, state: &State) {
    let wrong = |line: &&crate::output::Line| line.level != Level::Plain;
    if let Some(line) = state.output.lines().iter().rfind(wrong) {
        let colour = match line.level {
            Level::Error => Use::Error,
            _ => Use::Warning,
        };
        ui.add_space(14.0);
        ui.label(RichText::new(&line.words).color(state.colour(colour)));
    }
}

fn opening(ui: &Ui, state: &State, name: &str) {
    ui.painter().text(
        ui.max_rect().center(),
        Align2::CENTER_CENTER,
        format!("Opening {name}\u{2026}"),
        style::semibold(16.0),
        state.colour(Use::Text),
    );
    ui.ctx().request_repaint();
}

/// Says that a dialog of the system's is waited for.
pub fn show_choosing(ui: &Ui, state: &State) {
    if !state.choosing {
        return;
    }
    let popup = Frame::popup(ui.style()).inner_margin(Margin::symmetric(16, 10));
    egui::Area::new(egui::Id::unique("choosing"))
        .anchor(Align2::CENTER_BOTTOM, [0.0, -24.0])
        .order(egui::Order::Tooltip)
        .show(ui.ctx(), |ui| {
            popup.show(ui, |ui| ui.label("Opening a window to choose in\u{2026}"));
        });
}

/// Says what is being done that everything else waits for.
pub fn show_busy(ui: &Ui, state: &State) {
    let Some(words) = state.assets.busy else {
        return;
    };
    let frame = Frame::popup(ui.style()).inner_margin(Margin::same(16));
    let waits = egui::Modal::new(egui::Id::unique("busy")).frame(frame);
    waits.show(ui.ctx(), |ui| ui.label(words));
}

/// Says what letting go of the files that are held over the window does.
pub fn show_dropping(ui: &Ui, state: &State) {
    if state.assets.game().is_none() || ui.input(|input| input.raw.hovered_files.is_empty()) {
        return;
    }
    let popup = Frame::popup(ui.style()).inner_margin(Margin::symmetric(16, 10));
    egui::Area::new(egui::Id::unique("dropping"))
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .order(egui::Order::Tooltip)
        .show(ui.ctx(), |ui| {
            popup.show(ui, |ui| {
                ui.label("Let go to add them to the project's assets")
            });
        });
}

/// The same over a place that is open still.
pub fn show_opening(ui: &mut Ui, state: &mut State) {
    let Some(name) = state.tell_opening() else {
        return;
    };
    let popup = Frame::popup(ui.style()).inner_margin(Margin::same(16));
    egui::Area::new(egui::Id::unique("opening"))
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            popup.show(ui, |ui| ui.label(format!("Opening {name}\u{2026}")));
        });
    ui.ctx().request_repaint();
}
