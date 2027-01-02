//! The properties of what is selected, to read.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::document::Document;
use crate::properties::{self, Group, Property};
use crate::registry::Registry;
use crate::screens::parts::{self, ROW};
use crate::screens::style;
use crate::selection::Selection;
use crate::state::State;
use crate::theme::Use;
use egui::{pos2, vec2, CornerRadius, Rect, RichText, Role, Sense, TextStyle, Ui, WidgetInfo};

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
    let wanted = state.property_filter.trim().to_lowercase();
    ui.spacing_mut().item_spacing.y = 0.0;
    let list = egui::ScrollArea::vertical().auto_shrink(false);
    list.show(ui, |ui| {
        let mut any = false;
        for group in groups.iter() {
            let named = |p: &&Property| p.name.to_lowercase().contains(&wanted);
            let of_group: Vec<&Property> = group.properties.iter().filter(named).collect();
            if of_group.is_empty() {
                continue;
            }
            any = true;
            // While something is looked for, what is found is not folded away.
            if heading(ui, state, &group.name) || !wanted.is_empty() {
                for (n, property) in of_group.into_iter().enumerate() {
                    row(ui, state, registry, property, n);
                }
            }
        }
        if !any {
            parts::nothing(ui, state, "No property has that name");
        }
    });
}

/// The groups of what is selected, made again when it is another or was changed. `None` with
/// nothing selected.
fn groups(ui: &Ui, document: &Document, selection: &Selection) -> Option<Rc<Vec<Group>>> {
    type Made = ((u64, u64, u64), Rc<Vec<Group>>);
    if selection.is_empty() {
        return None;
    }
    let model = &document.model;
    let changes = selection
        .ids()
        .iter()
        .filter_map(|id| model.settings_revision(*id).ok());
    let key = (
        document.serial(),
        selection.revision(),
        changes.fold(0, |all: u64, change| {
            all.wrapping_mul(31).wrapping_add(change)
        }),
    );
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
            let name = document.model.name(*one);
            let class = document.model.class_name(*one);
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
    ui.add_space(2.0);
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
    if !whole {
        over_name.on_hover_text(&property.name);
    }
    let value = Rect::from_min_max(pos2(split, rect.top()), rect.max - vec2(4.0, 0.0));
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
