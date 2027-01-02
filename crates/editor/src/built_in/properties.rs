//! The properties of what is selected, to read and to change, with its attributes and tags.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::owner;
use crate::document::Document;
use crate::icons::Icon;
use crate::properties::{self, Group, Kind, Property, ATTRIBUTES, TAGS};
use crate::registry::Registry;
use crate::screens::bar;
use crate::screens::parts::{self, ROW};
use crate::screens::style;
use crate::selection::Selection;
use crate::state::State;
use crate::theme::Use;
use egui::{pos2, vec2, CornerRadius, Rect, RichText, Role, Sense, TextStyle, Ui, WidgetInfo};
use placewright_core::value::{CFrame, NumberRange, UDim, UDim2};
use placewright_core::Value;

/// A type an attribute can be made of: its value to begin with, and what it is called.
type AttributeType = (&'static str, fn() -> Value);

const ATTRIBUTE_TYPES: &[AttributeType] = &[
    ("string", || Value::string("")),
    ("boolean", || Value::Bool(false)),
    ("number", || Value::Number(0.0)),
    ("Color3", || Value::Color3([1.0; 3])),
    ("Vector3", || Value::Vector3([0.0; 3])),
    ("Vector2", || Value::Vector2([0.0; 2])),
    ("CFrame", || Value::CFrame(CFrame::IDENTITY)),
    ("UDim2", || Value::UDim2(UDim2::default())),
    ("UDim", || Value::UDim(UDim::default())),
    ("NumberRange", || {
        Value::NumberRange(NumberRange { min: 0.0, max: 1.0 })
    }),
    ("Rect", || {
        Value::Rect(placewright_core::value::Rect::default())
    }),
];

/// How much of the width the names have.
const NAMES: f32 = 0.42;

pub fn show(ui: &mut Ui, state: &mut State, registry: &Registry) {
    let mut filter = std::mem::take(&mut state.property_filter);
    parts::search(ui, state, &mut filter, "Filter properties");
    state.property_filter = filter;
    let Some(document) = &state.document else {
        return;
    };
    let Some(groups) = groups(ui, document, &state.selection) else {
        parts::nothing(ui, state, "Nothing is selected");
        return;
    };
    title(ui, state);
    owner::show(ui, state);
    state.find_settable();
    let wanted = state.property_filter.trim().to_lowercase();
    ui.spacing_mut().item_spacing.y = 0.0;
    let list = egui::ScrollArea::vertical().auto_shrink(false);
    list.show(ui, |ui| {
        let mut any = false;
        // These two are there to be added to though there is nothing in them.
        let added: Vec<Group> = [ATTRIBUTES, TAGS]
            .into_iter()
            .filter(|name| state.can_set() && !groups.iter().any(|group| group.name == *name))
            .map(|name| Group {
                name: name.to_owned(),
                properties: Vec::new(),
            })
            .collect();
        for group in groups.iter().chain(&added) {
            let named = |p: &&Property| p.name.to_lowercase().contains(&wanted);
            let of_group: Vec<&Property> = group.properties.iter().filter(named).collect();
            let adds = match &*group.name {
                ATTRIBUTES => Some(add_attribute as fn(&mut Ui, &mut State)),
                TAGS => Some(add_tag as fn(&mut Ui, &mut State)),
                _ => None,
            };
            let adds = adds.filter(|_| state.can_set() && wanted.is_empty());
            if of_group.is_empty() && adds.is_none() {
                continue;
            }
            any = true;
            // While something is looked for, what is found is not folded away.
            if heading(ui, state, &group.name) || !wanted.is_empty() {
                for (n, property) in of_group.into_iter().enumerate() {
                    row(ui, state, registry, property, n);
                }
                if let Some(adds) = adds {
                    adds(ui, state);
                }
            }
        }
        if !any {
            parts::nothing(ui, state, "No property has that name");
        }
    });
}

/// The row below the attributes, which gives what is selected another.
fn add_attribute(ui: &mut Ui, state: &mut State) {
    add_row(ui, |ui| {
        let plus = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let plus = parts::small_button(ui, state, Icon::Plus, "Add attribute", None);
            let (kind, _) = ATTRIBUTE_TYPES[state.new_attribute.1];
            let list = egui::ComboBox::from_id_salt("type")
                .width(92.0)
                .selected_text(kind)
                .show_ui(ui, |ui| {
                    for (n, (name, _)) in ATTRIBUTE_TYPES.iter().enumerate() {
                        ui.selectable_value(&mut state.new_attribute.1, n, *name);
                    }
                });
            list.response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Attribute type"));
            let hint = "New attribute";
            let faint = state.colour(Use::TextFaint);
            let entered = new_name(ui, &mut state.new_attribute.0, hint, faint);
            plus.clicked() || entered
        });
        if !plus.inner || state.new_attribute.0.trim().is_empty() {
            return;
        }
        let (_, value) = ATTRIBUTE_TYPES[state.new_attribute.1];
        let (name, value) = (state.new_attribute.0.trim().to_owned(), value());
        let ids = state.selection.ids().to_vec();
        let added = state.edit(&format!("Add attribute {name}"), |edit| {
            for id in &ids {
                edit.set_attribute(*id, &name, Some(&value))?;
            }
            Ok(())
        });
        if added.is_some() {
            state.new_attribute.0.clear();
        }
    });
}

/// The row below the tags, which gives what is selected another.
fn add_tag(ui: &mut Ui, state: &mut State) {
    add_row(ui, |ui| {
        let plus = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let plus = parts::small_button(ui, state, Icon::Plus, "Add tag", None);
            let faint = state.colour(Use::TextFaint);
            let entered = new_name(ui, &mut state.new_tag, "New tag", faint);
            plus.clicked() || entered
        });
        let tag = state.new_tag.trim().to_owned();
        if !plus.inner || tag.is_empty() {
            return;
        }
        let ids = state.selection.ids().to_vec();
        state.edit(&format!("Add tag {tag}"), |edit| {
            for id in &ids {
                edit.add_tag(*id, &tag)?;
            }
            Ok(())
        });
        state.new_tag.clear();
    });
}

fn add_row(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    ui.add_space(2.0);
    ui.allocate_ui(vec2(ui.available_width(), ROW), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        draw(ui);
    });
}

/// A box for the name of something new. Returns whether Enter was pressed in it.
fn new_name(ui: &mut Ui, text: &mut String, hint: &str, faint: egui::Color32) -> bool {
    let typed = egui::TextEdit::singleline(text)
        .hint_text(RichText::new(hint).color(faint))
        .margin(egui::Margin::symmetric(4, 1))
        .desired_width(ui.available_width());
    let response = ui.add(typed);
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, hint));
    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

/// The groups of what is selected, made again when it is another or was changed. `None` with
/// nothing selected.
fn groups(ui: &Ui, document: &Document, selection: &Selection) -> Option<Rc<Vec<Group>>> {
    type Made = ([u64; 4], Rc<Vec<Group>>);
    if selection.is_empty() {
        return None;
    }
    let model = document.model();
    let changes = selection
        .ids()
        .iter()
        .filter_map(|id| model.settings_revision(*id).ok());
    let key = [
        document.serial(),
        selection.revision(),
        // Where a part is does not count as one of its settings.
        document.revision(),
        changes.fold(0, |all: u64, change| {
            all.wrapping_mul(31).wrapping_add(change)
        }),
    ];
    let id = ui.scope_id().with("groups");
    // Not `Send`, as instances are not, so it is kept on this thread.
    thread_local! {
        static MADE: std::cell::RefCell<BTreeMap<u64, Made>> = const {
            std::cell::RefCell::new(BTreeMap::new())
        };
    }
    MADE.with_borrow_mut(|all| {
        let made = all.get(&id.value()).filter(|(of, _)| *of == key);
        if let Some((_, groups)) = made {
            return Some(Rc::clone(groups));
        }
        let groups = Rc::new(properties::of(model, selection.ids()));
        all.insert(id.value(), (key, Rc::clone(&groups)));
        Some(groups)
    })
}

/// What is selected, in words.
fn title(ui: &mut Ui, state: &State) {
    let Some(document) = &state.document else {
        return;
    };
    let words = match state.selection.ids() {
        [one] => {
            let name = document.model().name(*one);
            let class = document.model().class_name(*one);
            match (name, class) {
                (Ok(name), Ok(class)) if name != class => format!("{class} \u{201c}{name}\u{201d}"),
                (_, Ok(class)) => class.to_string(),
                _ => String::new(),
            }
        }
        all => format!("{} instances", all.len()),
    };
    ui.add_space(2.0);
    let words = RichText::new(words).color(state.colour(Use::TextFaint));
    ui.add(egui::Label::new(words).truncate());
}

/// A group's name, which folds it. Returns whether it is open.
fn heading(ui: &mut Ui, state: &State, name: &str) -> bool {
    let id = egui::Id::unique(("property group", name));
    let shut = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    let size = vec2(ui.available_width(), ROW + 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, !shut, name));
    if response.clicked() {
        ui.data_mut(|data| data.insert_temp(id, !shut));
    }
    let painter = ui.painter();
    let ground = if response.hovered() {
        Use::ButtonHovered
    } else {
        Use::Bar
    };
    painter.rect_filled(
        rect.shrink2(vec2(0.0, 1.0)),
        CornerRadius::same(3),
        state.colour(ground),
    );
    let colour = state.colour(Use::TextStrong);
    let text = painter.layout_no_wrap(name.to_owned(), style::semibold(12.0), colour);
    let at = pos2(rect.left() + 18.0, rect.center().y - text.size().y / 2.0);
    painter.galley(at, text, colour);
    let middle = pos2(rect.left() + 9.0, rect.center().y);
    let points = match shut {
        false => [(-4.0, -2.0), (4.0, -2.0), (0.0, 3.0)],
        true => [(-2.0, -4.0), (3.0, 0.0), (-2.0, 4.0)],
    };
    painter.add(egui::Shape::convex_polygon(
        points.map(|(x, y)| middle + vec2(x, y)).to_vec(),
        state.colour(Use::TextFaint),
        egui::Stroke::NONE,
    ));
    !shut
}

fn row(ui: &mut Ui, state: &mut State, registry: &Registry, property: &Property, n: usize) {
    let size = vec2(ui.available_width(), ROW);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    if n % 2 == 1 {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, state.colour(Use::Stripe));
    }
    let split = rect.left() + rect.width() * NAMES;
    let name = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.top()),
        pos2(split - 6.0, rect.bottom()),
    );
    let whole = parts::line(
        ui,
        name,
        &property.name,
        TextStyle::Body,
        Use::TextFaint,
        state,
    );
    let over_name = ui.interact(
        name,
        ui.scope_id().with(("name", &property.name)),
        Sense::hover(),
    );
    let switch = registry.actions.iter().find(|action| {
        property.kind == Kind::Property && action.switches.as_ref() == Some(&property.name)
    });
    if let Some(action) = switch {
        over_name.on_hover_text(bar::help(ui, registry, action));
    } else if !whole {
        over_name.on_hover_text(&property.name);
    }
    let value = Rect::from_min_max(pos2(split, rect.top()), rect.max - vec2(4.0, 0.0));
    let mut value = value;
    if property.kind != Kind::Property && state.can_set() {
        value.max.x -= 20.0;
        let at = Rect::from_min_size(pos2(value.right() + 2.0, rect.top()), vec2(18.0, ROW));
        let mut end = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("remove", &property.name, property.kind == Kind::Tags))
                .max_rect(at),
        );
        let name = format!("Remove {}", property.name);
        if parts::cross(&mut end, state, &name).clicked() {
            remove(state, property);
        }
    }
    let mut within = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("value", &property.name))
            .max_rect(value)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    within.set_clip_rect(value.intersect(ui.clip_rect()));
    if let Some(field) = registry.field(property) {
        (field.draw)(&mut within, state, property);
    }
}

/// Takes an attribute or a tag from what is selected.
fn remove(state: &mut State, property: &Property) {
    let ids = state.selection.ids().to_vec();
    let name = &property.name;
    state.edit(&format!("Remove {name}"), |edit| {
        for id in &ids {
            match property.kind {
                Kind::Tags => edit.remove_tag(*id, name)?,
                _ => edit.set_attribute(*id, name, None)?,
            }
        }
        Ok(())
    });
}
