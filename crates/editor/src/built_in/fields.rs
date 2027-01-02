//! How each type of value is shown among the properties, and changed.

use std::rc::Rc;

use egui::{
    vec2, CornerRadius, Response, Role, Sense, StrokeKind, TextStyle, Ui, Vec2, WidgetInfo,
};
use placewright_core::{InstanceId, Value, ValueType};

use crate::icons::Icon;
use crate::properties::{self, Kind, Property};
use crate::registry::{Adding, Field};
use crate::screens::parts::{self, TypedBox};
use crate::selection::Pick;
use crate::state::{Picking, State, Typed};
use crate::theme::Use;
use crate::values;

/// What is shown where several instances have different values.
const DIFFERENT: &str = "different";

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    type Of = fn(&Property) -> bool;
    type Draw = fn(&mut Ui, &mut State, &Property);
    let all: [(&str, Of, Draw); 7] = [
        // What no other is for.
        ("words", |_| true, words),
        ("typed", |p| p.can_change && p.value_type.is_some(), typed),
        ("switch", |p| matches!(p.last, Value::Bool(_)), switch),
        (
            "choice",
            |p| matches!(p.value_type, Some(ValueType::Enum(_))),
            choice,
        ),
        ("colour", |p| colour_of(&p.last).is_some(), colour),
        (
            "instance",
            |p| matches!(p.last, Value::Instance(_)),
            instance,
        ),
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
fn line(ui: &mut Ui, state: &State, text: &str, colour: Use) -> Response {
    let size = vec2(ui.available_width(), ui.available_height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    match parts::line(ui, rect, text, TextStyle::Body, colour, state) {
        true => response,
        false => response.on_hover_text(text),
    }
}

/// Whether a value can be given now.
fn can(state: &State, property: &Property) -> bool {
    // The name of code is its file's, which is given another here.
    let named = property.name == "Name" && state.can_change();
    property.can_change && (named || state.can_set())
}

fn words(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some(document) = &state.document else {
        return;
    };
    match &property.value {
        Some(value) => {
            let text = properties::words(document.model(), value);
            line(ui, state, &text, Use::Text);
        }
        None => drop(line(ui, state, DIFFERENT, Use::TextFaint)),
    }
}

pub(super) fn typed(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some(document) = state.document.as_ref().filter(|_| can(state, property)) else {
        return words(ui, state, property);
    };
    let model = document.model();
    let (shown, exact) = match &property.value {
        Some(value) => {
            let Some(exact) = values::typed(model.class_db(), value) else {
                return words(ui, state, property);
            };
            (properties::words(model, value), exact)
        }
        None => <(String, String)>::default(),
    };
    let hint = if property.value.is_none() {
        DIFFERENT
    } else {
        ""
    };
    let of = TypedBox {
        id: ui.scope_id().with("typed"),
        name: &property.name,
        shown: &shown,
        exact: &exact,
        hint,
    };
    let ids = state.selection.ids().to_vec();
    let response = parts::typed_box(ui, state, &of, || takes(ids, property.clone()));
    if !response.has_focus() && !shown.is_empty() {
        response.on_hover_text(exact);
    }
}

/// Gives a property what was typed, if it is a value of its type.
fn takes(ids: Vec<InstanceId>, property: Property) -> Typed {
    Rc::new(move |state, text| {
        let (Some(of), Some(document)) = (&property.value_type, &state.document) else {
            return;
        };
        match values::read(document.model().class_db(), of, text) {
            Ok(value) => state.set_property(&ids, &property, &value),
            Err(why) => {
                let words = format!("{}: {why}", property.name);
                state.output.say(crate::output::Level::Error, words);
            }
        }
    })
}

fn switch(ui: &mut Ui, state: &mut State, property: &Property) {
    let on = match property.value {
        Some(Value::Bool(on)) => Some(on),
        _ => None,
    };
    let can = can(state, property);
    let sense = if can { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), sense);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::CheckBox, can, &property.name);
        // Neither on nor off where they differ, which a screen reader calls mixed.
        info.selected = on;
        info
    });
    let marked = response.hovered() || response.has_focus();
    let edge = if can && marked {
        Use::Text
    } else {
        Use::TextFaint
    };
    let edge = egui::Stroke::new(1.0, state.colour(edge));
    let filled = on != Some(false);
    let ground = state.colour(if filled { Use::Accent } else { Use::Field });
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(3),
        ground,
        edge,
        StrokeKind::Inside,
    );
    if filled {
        let line = egui::Stroke::new(1.8, state.colour(Use::TextOnAccent));
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * rect.width();
        let mark = match on {
            Some(_) => vec![at(0.22, 0.52), at(0.42, 0.72), at(0.78, 0.3)],
            None => vec![at(0.25, 0.5), at(0.75, 0.5)],
        };
        painter.add(egui::Shape::line(mark, line));
    }
    if on.is_none() {
        line(ui, state, DIFFERENT, Use::TextFaint);
    }
    if can && response.clicked() {
        let ids = state.selection.ids().to_vec();
        state.set_property(&ids, property, &Value::Bool(on != Some(true)));
    }
}

/// One of an enum's items, from a list of them.
fn choice(ui: &mut Ui, state: &mut State, property: &Property) {
    let (true, Some(ValueType::Enum(of))) = (can(state, property), &property.value_type) else {
        return words(ui, state, property);
    };
    let Some(info) = state
        .document
        .as_ref()
        .and_then(|document| document.model().class_db().enum_info(of))
    else {
        return words(ui, state, property);
    };
    let now = match &property.value {
        Some(Value::Enum(item)) => Some(item.value),
        _ => None,
    };
    let items: Vec<(Rc<str>, u32)> = info
        .items()
        .iter()
        .map(|item| (item.name.clone(), item.value))
        .collect();
    let named = items.iter().find(|(_, value)| Some(*value) == now);
    let text = match named {
        Some((name, _)) => egui::RichText::new(&**name),
        None => egui::RichText::new(DIFFERENT).color(state.colour(Use::TextFaint)),
    };
    let mut chosen = None;
    let list = egui::ComboBox::from_id_salt("choice")
        .width(ui.available_width())
        .selected_text(text)
        .truncate()
        .show_ui(ui, |ui| {
            for (name, value) in &items {
                if ui.selectable_label(Some(*value) == now, &**name).clicked() {
                    chosen = Some(*value);
                }
            }
        });
    list.response
        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &property.name));
    if let Some(value) = chosen {
        let value = Value::enum_item(of.clone(), value);
        let ids = state.selection.ids().to_vec();
        state.set_property(&ids, property, &value);
    }
}

/// The colour a value is, if it is one.
fn colour_of(value: &Value) -> Option<[f32; 3]> {
    match value {
        Value::Color3(colour) => Some(*colour),
        _ => None,
    }
}

/// A patch of the value itself, which is the place's colour and none of the editor's. A
/// click on it opens a picker.
fn colour(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some(value) = colour_of(&property.last) else {
        return;
    };
    let bytes = value.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8);
    let mut picked = bytes;
    let can = can(state, property);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size = vec2(22.0, 14.0);
            ui.add_enabled_ui(can, |ui| {
                egui::widgets::color_picker::color_edit_button_srgb(ui, &mut picked)
            })
        })
        .inner
        .inner;
    response.widget_info(|| {
        let name = format!("Pick {}", property.name);
        WidgetInfo::labeled(Role::ColorWell, can, name)
    });
    if can && picked != bytes {
        // While the pointer is held in the picker it is all one change.
        let held = ui.input(|input| input.pointer.any_down());
        if held && !state.is_changing() {
            state.begin(&format!("Change {}", property.name));
        }
        let ids = state.selection.ids().to_vec();
        let value = picked.map(|byte| f32::from(byte) / 255.0);
        state.set_property(&ids, property, &Value::Color3(value));
    }
    typed(ui, state, property);
}

/// Another instance: a click selects it, and it can be picked anew or let go of.
fn instance(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some(document) = &state.document else {
        return;
    };
    let can = can(state, property);
    let waits = state
        .picking
        .as_ref()
        .is_some_and(|picking| picking.property == property.name);
    let named = match &property.value {
        Some(Value::Instance(Some(id))) => {
            let model = document.model();
            let there = model.name(*id).ok().zip(model.full_name(*id).ok());
            Some((*id, there))
        }
        _ => None,
    };
    if can {
        let help = match (waits, &property.wants) {
            (true, _) => "Click what it is to be, in the view or the explorer. Esc stops".into(),
            (false, Some(class)) => format!("Pick a {class} in the view or the explorer"),
            (false, None) => "Pick an instance in the view or the explorer".to_owned(),
        };
        let name = format!("Pick {}", property.name);
        let on = waits.then_some(true);
        if parts::small_button(ui, state, Icon::Focus, &name, on)
            .on_hover_text(help)
            .clicked()
        {
            state.picking = match waits {
                true => None,
                false => Some(Picking {
                    ids: state.selection.ids().to_vec(),
                    property: property.name.clone(),
                    class: property.wants.clone(),
                }),
            };
        }
        // Nothing is in no place: that is deleting it, which is not done from here.
        let held = property.last != Value::Instance(None) || property.value.is_none();
        if held && property.name != "Parent" {
            let name = format!("Clear {}", property.name);
            if parts::cross(ui, state, &name).clicked() {
                let ids = state.selection.ids().to_vec();
                state.set_property(&ids, property, &Value::Instance(None));
                return;
            }
        }
    }
    match named {
        _ if waits => drop(line(ui, state, "click one\u{2026}", Use::TextFaint)),
        None if property.value.is_none() => drop(line(ui, state, DIFFERENT, Use::TextFaint)),
        None => drop(line(ui, state, "none", Use::TextFaint)),
        Some((_, None)) => drop(line(ui, state, "gone", Use::TextFaint)),
        Some((id, Some((name, path)))) => {
            let link = egui::RichText::new(&*name).color(state.colour(Use::Link));
            let link = ui.add(egui::Label::new(link).truncate().sense(Sense::click()));
            if link.on_hover_text(format!("Select {path}")).clicked() {
                state.select_in_view(id, Pick::Only);
            }
        }
    }
}
