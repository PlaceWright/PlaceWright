//! The small things that several panels are made of, drawn in the theme's colours.

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align2, CornerRadius, Rect, Response, Role, Sense, Stroke, TextStyle, Ui, Vec2,
    WidgetInfo,
};

use crate::icons::Icon;
use crate::state::State;
use crate::theme::Use;

/// How high a line of a list is, in points.
pub const ROW: f32 = 20.0;

/// How wide and high a button that is a picture is, in points.
pub const BUTTON: f32 = 26.0;

/// A button that is a picture, with what it is called for the pointer and for who cannot see
/// it. `on` is whether what it stands for is on, if it is for that.
pub fn icon_button(
    ui: &mut Ui,
    state: &State,
    icon: Icon,
    name: &str,
    on: Option<bool>,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| match on {
        Some(on) => WidgetInfo::selected(Role::Button, enabled, on, name),
        None => WidgetInfo::labeled(Role::Button, enabled, name),
    });
    let ground = match (on, &response) {
        (Some(true), _) => Some(Use::Accent),
        (_, response) if response.is_pointer_button_down_on() => Some(Use::ButtonPressed),
        (_, response) if response.hovered() || response.has_focus() => Some(Use::ButtonHovered),
        _ => None,
    };
    if let Some(ground) = ground {
        let round = CornerRadius::same(4);
        ui.painter().rect_filled(rect, round, state.colour(ground));
    }
    let colour = match ground {
        Some(Use::Accent) => Use::TextOnAccent,
        _ => Use::Text,
    };
    icon.paint(ui.painter(), rect.shrink(5.0), state.colour(colour));
    response
}

/// A small cross that puts something away.
pub fn cross(ui: &mut Ui, state: &State, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let colour = match response.hovered() || response.has_focus() {
        true => Use::TextStrong,
        false => Use::TextFaint,
    };
    let line = Stroke::new(1.3, state.colour(colour));
    let at = rect.shrink(5.5);
    let painter = ui.painter();
    painter.line_segment([at.left_top(), at.right_bottom()], line);
    painter.line_segment([at.right_top(), at.left_bottom()], line);
    response.on_hover_text(name)
}

/// A panel's name on top of it, which brings it to the front.
pub fn tab(ui: &mut Ui, state: &State, name: &str, front: bool) -> Response {
    let font = super::style::semibold(12.5);
    let colour = state.colour(if front {
        Use::TextStrong
    } else {
        Use::TextFaint
    });
    let text = ui.painter().layout_no_wrap(name.to_owned(), font, colour);
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 8.0, 22.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, front, name));
    let at = pos2(rect.left() + 4.0, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(at, text, colour);
    response
}

/// Words on one line of at most this width, with an ellipsis where they have no room.
/// Returns whether all of them had.
pub fn line(ui: &Ui, rect: Rect, text: &str, style: TextStyle, colour: Use, state: &State) -> bool {
    let colour = state.colour(colour);
    let mut job = LayoutJob::simple_singleline(text.to_owned(), style.resolve(ui.style()), colour);
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let text = ui.painter().layout_job(job);
    let at = Align2::LEFT_CENTER
        .align_size_within_rect(text.size(), rect)
        .min;
    let whole = !text.elided;
    ui.painter().galley(at, text, colour);
    whole
}

/// A box to type what is looked for in, with a cross that empties it.
pub fn search(ui: &mut Ui, state: &State, text: &mut String, hint: &str) -> Response {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        Icon::Search.paint(ui.painter(), rect.shrink(2.5), state.colour(Use::TextFaint));
        let room = ui.available_width() - if text.is_empty() { 0.0 } else { 24.0 };
        let typed = egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(room);
        let response = ui.add(typed);
        let named = || WidgetInfo::labeled(Role::TextInput, true, hint);
        response.widget_info(named);
        if !text.is_empty() && cross(ui, state, "Clear").clicked() {
            text.clear();
        }
        response
    })
    .inner
}

/// A list or panel with nothing in it says why, in the middle.
pub fn nothing(ui: &mut Ui, state: &State, words: &str) {
    ui.add_space(18.0);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(words).color(state.colour(Use::TextFaint)));
    });
}
