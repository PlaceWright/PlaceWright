//! A question over the window, which waits for one of its answers.

use egui::{vec2, Button, Margin, RichText, Ui};

use super::style::semibold;
use crate::state::State;
use crate::theme::Use;

const WIDTH: f32 = 480.0;

/// How many lines of a list are shown before it scrolls.
const LIST: f32 = 180.0;

pub fn show(ui: &mut Ui, state: &mut State) {
    let Some(question) = state.question.take() else {
        return;
    };
    let frame = egui::Frame::popup(ui.style()).inner_margin(Margin::same(18));
    let asked = egui::Modal::new(egui::Id::unique("question")).frame(frame);
    let mut called_off = ui.input(|input| input.key_pressed(egui::Key::Escape));
    let mut answer = None;
    asked.show(ui.ctx(), |ui| {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 7.0;
        let heading = RichText::new(&question.heading).font(semibold(17.0));
        ui.label(heading.color(state.colour(Use::TextStrong)));
        ui.label(&question.words);
        if !question.list.is_empty() {
            egui::ScrollArea::vertical()
                .max_height(LIST)
                .show(ui, |ui| {
                    for line in &question.list {
                        ui.label(RichText::new(line).color(state.colour(Use::TextFaint)));
                    }
                });
        }
        if let Some(why) = &question.failed {
            ui.label(RichText::new(why).color(state.colour(Use::Error)));
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (n, (name, does)) in question.answers.iter().enumerate() {
                let button = match n {
                    0 => Button::new(
                        RichText::new(name)
                            .font(semibold(13.0))
                            .color(state.colour(Use::TextOnAccent)),
                    )
                    .fill(state.colour(Use::Accent)),
                    _ => Button::new(name),
                };
                if ui.add(button.min_size(vec2(90.0, 28.0))).clicked() {
                    answer = Some(does.clone());
                }
            }
            let cancel = Button::new("Cancel").min_size(vec2(80.0, 28.0));
            called_off |= ui.add(cancel).clicked();
        });
    });
    match answer {
        Some(does) => does(state),
        None if called_off => {}
        None => state.question = Some(question),
    }
}
