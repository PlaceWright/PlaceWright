//! How each type of value is shown among the properties.

use std::rc::Rc;

use egui::{vec2, CornerRadius, Role, Sense, StrokeKind, TextStyle, Ui, Vec2, WidgetInfo};
use placewright_core::Value;

use crate::properties::{self, Kind, Property};
use crate::registry::{Adding, Field};
use crate::screens::parts;
use crate::selection::Pick;
use crate::state::State;
use crate::theme::Use;

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    type Of = fn(&Property) -> bool;
    type Draw = fn(&mut Ui, &mut State, &Property);
    let all: [(&str, Of, Draw); 6] = [
        // What no other is for.
        ("words", |_| true, words),
        (
            "switch",
            |p| matches!(p.value, Some(Value::Bool(_))),
            switch,
        ),
        (
            "colour",
            |p| matches!(p.value, Some(Value::Color3(_))),
            colour,
        ),
        (
            "instance",
            |p| matches!(p.value, Some(Value::Instance(Some(_)))),
            instance,
        ),
        ("several", |p| p.value.is_none(), several),
        ("tag", |p| p.kind == Kind::Tags, |_, _, _| {}),
    ];
    for (id, of, draw) in all {
        to.field(Field {
            id: id.to_owned(),
            of: Rc::new(of),
            draw: Rc::new(draw),
        })?;
    }
    Ok(())
}

/// Words that are whole in their hover text where they have no room.
fn line(ui: &mut Ui, state: &State, text: &str, colour: Use) {
    let size = vec2(ui.available_width(), ui.available_height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    if !parts::line(ui, rect, text, TextStyle::Body, colour, state) {
        response.on_hover_text(text);
    }
}

fn words(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some((value, document)) = property.value.as_ref().zip(state.document.as_ref()) else {
        return;
    };
    let text = properties::words(&document.model, value);
    line(ui, state, &text, Use::Text);
}

fn several(ui: &mut Ui, state: &mut State, _: &Property) {
    line(ui, state, "different", Use::TextFaint);
}

fn switch(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some(Value::Bool(on)) = property.value else {
        return;
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &property.name));
    let edge = egui::Stroke::new(1.0, state.colour(Use::TextFaint));
    let ground = state.colour(if on { Use::Accent } else { Use::Field });
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(3),
        ground,
        edge,
        StrokeKind::Inside,
    );
    if on {
        let line = egui::Stroke::new(1.8, state.colour(Use::TextOnAccent));
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * rect.width();
        let tick = vec![at(0.22, 0.52), at(0.42, 0.72), at(0.78, 0.3)];
        painter.add(egui::Shape::line(tick, line));
    }
}

/// A patch of the value itself, which is the place's colour and none of the editor's.
fn colour(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some(Value::Color3(value)) = property.value else {
        return;
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let [r, g, b] = value.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8);
    let edge = egui::Stroke::new(1.0, state.colour(Use::Edge));
    let patch = egui::Color32::from_rgb(r, g, b);
    ui.painter()
        .rect(rect, CornerRadius::same(3), patch, edge, StrokeKind::Inside);
    line(ui, state, &properties::colour(value), Use::Text);
}

/// Another instance, which a click selects.
fn instance(ui: &mut Ui, state: &mut State, property: &Property) {
    let (Some(Value::Instance(Some(id))), Some(document)) = (&property.value, &state.document)
    else {
        return;
    };
    let (Ok(name), Ok(path)) = (document.model.name(*id), document.model.full_name(*id)) else {
        return line(ui, state, "gone", Use::TextFaint);
    };
    let link = egui::Label::new(egui::RichText::new(&*name).color(state.colour(Use::Link)));
    let link = ui.add(link.truncate().sense(Sense::click()));
    if link.on_hover_text(format!("Select {path}")).clicked() {
        state.select_in_view(*id, Pick::Only);
    }
}
