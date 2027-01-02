//! What the editor has to say, the newest at the foot.

use egui::{RichText, Ui};

use crate::output::Level;
use crate::registry::Registry;
use crate::state::State;
use crate::theme::Use;

pub fn show(ui: &mut Ui, state: &mut State, _: &Registry) {
    let list = egui::ScrollArea::vertical()
        .auto_shrink(false)
        .stick_to_bottom(true);
    let lines = state.output.lines();
    let high = ui.text_style_height(&egui::TextStyle::Body);
    let drawn = list.show_rows(ui, high, lines.len(), |ui, shown| {
        for line in &lines[shown] {
            let colour = match line.level {
                Level::Plain => Use::Text,
                Level::Warning => Use::Warning,
                Level::Error => Use::Error,
            };
            let times = match line.times {
                1 => String::new(),
                times => format!(" ({times} times)"),
            };
            let words = format!("{}{times}", line.words.replace('\n', " "));
            let words = RichText::new(words).color(state.colour(colour));
            ui.add(egui::Label::new(words).truncate().selectable(true));
        }
    });
    let clear = egui::Id::unique("clear output");
    ui.interact(drawn.inner_rect, clear, egui::Sense::click())
        .context_menu(|ui| {
            if ui.button("Clear").clicked() {
                state.output.clear();
                ui.close();
            }
        });
}
