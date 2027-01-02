//! The explorer: the place's tree, to look through, to search and to select in, to name what
//! is in it, and to put things in others by dragging them there.

use egui::{
    pos2, vec2, CornerRadius, Id, Key, Rect, Role, Sense, Shape, TextStyle, Ui, WidgetInfo,
};

use placewright_core::InstanceId;

use super::owner;
use crate::commands;
use crate::document::Document;
use crate::explorer::Row;
use crate::icons::Icon;
use crate::registry::Registry;
use crate::screens::bar;
use crate::screens::parts::{self, TypedBox, ROW};
use crate::selection::Pick;
use crate::state::{Inserting, State};
use crate::theme::Use;

/// How much further in each level of the tree starts, in points.
const STEP: f32 = 14.0;

/// How long what is carried is held over a row before the row folds open, in seconds.
const OPENS_AFTER: f64 = 0.6;

/// How near the top or the foot of the list what is carried scrolls it, in points.
const NEAR_EDGE: f32 = 24.0;

pub fn show(ui: &mut Ui, state: &mut State, registry: &Registry) {
    places(ui, state);
    let mut search = std::mem::take(&mut state.explorer.search);
    let hint = "Search, or is:Part";
    let typed = parts::search(ui, state, &mut search, hint).changed();
    state.explorer.search = search;
    let Some(document) = &state.document else {
        return;
    };
    if typed && state.explorer.search.is_empty() {
        // What was found stays in sight once the search is over.
        state.reveal_selected();
        return ui.ctx().request_repaint();
    }
    let rows = state
        .explorer
        .rows(document, state.preferences.every_service);
    if rows.is_empty() {
        parts::nothing(ui, state, "Nothing here has that name");
        return;
    }
    let list = ui.scope_id().with("list");
    let keyed = egui::Sense::focusable_noninteractive();
    ui.interact(ui.available_rect_before_wrap(), list, keyed);
    if ui.memory(|memory| memory.has_focus(list)) {
        keys(ui, state, &rows, list);
    }

    ui.spacing_mut().item_spacing.y = 0.0;
    let scroll = egui::ScrollArea::vertical().auto_shrink(false);
    let reveal = state.explorer.take_reveal();
    scroll.show_viewport(ui, |ui, viewport| {
        ui.set_height(ROW * rows.len() as f32);
        let corner = ui.max_rect().min;
        let wide = ui.max_rect().width();
        let line = |n: usize| {
            let at = pos2(corner.x, corner.y + ROW * n as f32);
            Rect::from_min_size(at, vec2(wide, ROW))
        };
        let revealed = reveal.and_then(|id| rows.iter().position(|row| row.id == id));
        if let Some(n) = revealed {
            // Only if it is out of sight, and then to the middle.
            let (top, bottom) = (ROW * n as f32, ROW * (n + 1) as f32);
            if top < viewport.top() || bottom > viewport.bottom() {
                let away = egui::style::ScrollAnimation::none();
                ui.scroll_to_rect_animation(line(n), Some(egui::Align::Center), away);
            }
        }
        let first = (viewport.top() / ROW).max(0.0) as usize;
        let last = ((viewport.bottom() / ROW).ceil() as usize).min(rows.len());
        for n in first..last {
            row(ui, state, registry, &rows, n, line(n), list);
        }
        carry(ui, state, &rows, viewport.translate(corner.to_vec2()));
    });
}

/// The place that is open, and the others of the project to go to.
fn places(ui: &mut Ui, state: &mut State) {
    let Some(name) = state.edited().map(Document::name) else {
        return;
    };
    if state.places.is_empty() {
        return;
    }
    let mut chosen = None;
    let list = egui::ComboBox::from_id_salt("places")
        .width(ui.available_width())
        .truncate()
        .selected_text(&name);
    let drawn = list.show_ui(ui, |ui| {
        for (name, place) in &state.places {
            if ui.selectable_label(state.is_place(place), name).clicked() {
                chosen = Some(place.clone());
            }
        }
    });
    drawn.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, "Place");
        info.current_text_value = Some(name.clone());
        info
    });
    if drawn.response.clicked() {
        state.find_places();
    }
    if let Some(place) = chosen {
        state.switch_place(&place);
    }
    ui.add_space(3.0);
}

/// The button at the end of a row that puts something new in what the row is of.
fn plus(ui: &Ui, state: &mut State, row: &Row, rect: Rect, selected: bool) {
    let button = ui.interact(rect, ui.scope_id().with((row.id, "plus")), Sense::click());
    let name = format!("Insert into {}", row.name);
    button.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    let colour = match (selected, button.hovered()) {
        (true, _) => Use::TextOnSelection,
        (false, true) => Use::TextStrong,
        (false, false) => Use::TextFaint,
    };
    Icon::Plus.paint(ui.painter(), rect.shrink(3.0), state.colour(colour));
    if button.clicked() {
        state.inserting = Some(Inserting {
            into: Some(row.id),
            at: Some(rect.left_bottom()),
            ..Inserting::default()
        });
    }
    button.on_hover_text(name);
}

/// Puts what is carried into the row it is let go over.
fn carry(ui: &mut Ui, state: &mut State, rows: &[Row], sight: Rect) {
    if state.explorer.carried.is_empty() {
        return;
    }
    let (at, down, now) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.time));
    let corner = ui.max_rect().min;
    let over = at.filter(|at| sight.intersect(ui.clip_rect()).contains(*at));
    let over = over.and_then(|at| {
        rows.get(((at.y - corner.y) / ROW) as usize)
            .map(|row| (at, row))
    });
    let takes = |state: &State, to: InstanceId| {
        let document = state.document.as_ref()?;
        let model = document.model();
        let within = |id: &InstanceId| *id == to || model.is_descendant_of(to, *id) == Ok(true);
        (!state.explorer.carried.iter().any(within)).then_some(())
    };
    let to = over.filter(|(_, row)| takes(state, row.id).is_some());
    if !down {
        let carried = std::mem::take(&mut state.explorer.carried);
        if let Some((_, row)) = to {
            put_in(state, &carried, row.id);
        }
        return;
    }
    ui.ctx().request_repaint();
    ui.ctx().set_cursor_icon(match to {
        Some(_) => egui::CursorIcon::Grabbing,
        None => egui::CursorIcon::NoDrop,
    });
    if let Some((_, row)) = to {
        let n = rows
            .iter()
            .position(|other| other.id == row.id)
            .unwrap_or(0);
        let at = pos2(corner.x, corner.y + ROW * n as f32);
        let rect = Rect::from_min_size(at, vec2(ui.max_rect().width(), ROW));
        let edge = egui::Stroke::new(1.5, state.colour(Use::Accent));
        let inside = egui::StrokeKind::Inside;
        ui.painter()
            .rect_stroke(rect, CornerRadius::same(3), edge, inside);
        // Held there a while, it opens.
        let id = ui.scope_id().with("held over");
        let since = ui.data(|data| data.get_temp::<(InstanceId, f64)>(id));
        match since.filter(|(held, _)| *held == row.id) {
            Some((_, since)) if now - since > OPENS_AFTER && row.holds && !row.open => {
                state.explorer.fold(row.id, true);
            }
            Some(_) => {}
            None => {
                ui.data_mut(|data| data.insert_temp(id, (row.id, now)));
            }
        }
    }
    let Some(at) = at else { return };
    let clip = ui.clip_rect();
    if at.y < clip.top() + NEAR_EDGE {
        ui.scroll_with_delta(vec2(0.0, 6.0));
    } else if at.y > clip.bottom() - NEAR_EDGE {
        ui.scroll_with_delta(vec2(0.0, -6.0));
    }
    let words = match &state.explorer.carried[..] {
        [one] => {
            let model = state.document.as_ref().map(|document| document.model());
            let name = model.and_then(|model| model.name(*one).ok());
            name.map_or_else(String::new, |name| name.to_string())
        }
        all => format!("{} instances", all.len()),
    };
    let tip = egui::Area::new(ui.scope_id().with("carried"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(at + vec2(14.0, 10.0));
    tip.show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(words));
    });
}

/// Gives these another parent, the last of whose children they become.
fn put_in(state: &mut State, ids: &[InstanceId], parent: InstanceId) {
    let moved = state.edit("Move in the tree", |edit| {
        for id in ids {
            if edit.model().parent(*id) != Ok(Some(parent)) {
                edit.set_parent(*id, parent)?;
            }
        }
        Ok(())
    });
    if moved.is_some() {
        state.reveal_selected();
    }
}

fn row(
    ui: &mut Ui,
    state: &mut State,
    registry: &Registry,
    rows: &[Row],
    n: usize,
    rect: Rect,
    list: Id,
) {
    let row = &rows[n];
    let response = ui.interact(rect, ui.scope_id().with(row.id), Sense::click_and_drag());
    let selected = state.selection.contains(row.id);
    response.widget_info(|| WidgetInfo::selected(Role::TreeItem, true, selected, &*row.name));
    let ground = match (selected, response.hovered()) {
        (true, _) => Some(Use::Selection),
        (false, true) => Some(Use::Hovered),
        (false, false) => None,
    };
    if let Some(ground) = ground {
        let round = CornerRadius::same(3);
        ui.painter().rect_filled(rect, round, state.colour(ground));
    }
    let left = rect.left() + STEP * row.depth as f32;
    let fold = Rect::from_min_size(pos2(left, rect.top()), vec2(STEP, ROW));
    if row.holds {
        let folding = ui.interact(fold, response.id.with("fold"), Sense::click());
        let name = format!("{} {}", if row.open { "Fold" } else { "Unfold" }, row.name);
        folding.widget_info(|| WidgetInfo::labeled(Role::DisclosureTriangle, true, &name));
        let colour = match (selected, folding.hovered()) {
            (true, _) => Use::TextOnSelection,
            (_, true) => Use::TextStrong,
            _ => Use::TextFaint,
        };
        triangle(ui, fold, row.open, state.colour(colour));
        if folding.clicked() {
            state.explorer.fold(row.id, !row.open);
        }
    }
    let icon = Rect::from_min_size(pos2(fold.right() + 1.0, rect.top() + 2.5), vec2(15.0, 15.0));
    let colour = match selected {
        true => Use::TextOnSelection,
        false => row.icon.colour(),
    };
    row.icon.paint(ui.painter(), icon, state.colour(colour));
    let mut name = Rect::from_min_max(pos2(icon.right() + 5.0, rect.top()), rect.max);
    let mark = owner::mark(state, row.id);
    if let Some((mark, _)) = mark {
        name.max.x -= 18.0;
        let at = Rect::from_min_size(pos2(name.right() + 2.0, rect.top() + 4.0), vec2(12.0, 12.0));
        let colour = match selected {
            true => Use::TextOnSelection,
            false => Use::TextFaint,
        };
        mark.paint(ui.painter(), at, state.colour(colour));
    }
    let colour = match (selected, row.found) {
        (true, _) => Use::TextOnSelection,
        (false, true) => Use::Text,
        (false, false) => Use::TextFaint,
    };
    if state.explorer.naming == Some(row.id) {
        return rename(ui, state, row, name);
    }
    // On what is under the pointer or selected, as in Studio.
    let pointed = selected || ui.rect_contains_pointer(rect);
    let has_plus = pointed && state.can_change() && state.explorer.carried.is_empty();
    let (name, end) = name.split_left_right_at_x(match has_plus {
        true => name.right() - ROW,
        false => name.right(),
    });
    parts::line(ui, name, &row.name, TextStyle::Body, colour, state);
    if has_plus {
        plus(ui, state, row, end, selected);
    }

    if response.drag_started_by(egui::PointerButton::Primary) && state.can_change() {
        if !selected {
            state.selection.pick(row.id, Pick::Only);
        }
        if let Some(document) = &state.document {
            let model = document.model();
            let mut ids = commands::outermost(model, state.selection.ids());
            ids.retain(|id| commands::may_leave(model, *id));
            state.explorer.carried = ids;
        }
    }
    if response.secondary_clicked() && !selected {
        state.selection.pick(row.id, Pick::Only);
    }
    response.context_menu(|ui| bar::menu(ui, state, registry, bar::EDIT));
    if response.double_clicked() && row.holds {
        state.explorer.fold(row.id, !row.open);
    } else if response.clicked() {
        let (toggle, range) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        let from = state.selection.last();
        let from = from.and_then(|id| rows.iter().position(|row| row.id == id));
        match from.filter(|_| range) {
            Some(from) => {
                // The one it began at stays the last, for the next to begin at too.
                let all = &rows[from.min(n)..=from.max(n)];
                let others = all
                    .iter()
                    .map(|row| row.id)
                    .filter(|id| *id != rows[from].id);
                state.selection.set(others.chain([rows[from].id]));
            }
            None if toggle => state.selection.pick(row.id, Pick::Toggle),
            None => state.select(row.id, Pick::Only),
        }
        // The arrow keys go on from here.
        ui.memory_mut(|memory| memory.request_focus(list));
    }
    let about = mark.map_or_else(String::new, |(_, words)| format!("\n{words}"));
    response.on_hover_text(format!("{} ({}){about}", row.name, row.class));
}

/// The box an instance is given another name in, where its name was.
fn rename(ui: &mut Ui, state: &mut State, row: &Row, rect: Rect) {
    let id = ui.scope_id().with("rename");
    let begun = state.typing.as_ref().is_some_and(|typing| typing.id == id);
    let mut within = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let of = TypedBox {
        id,
        name: "Name in the explorer",
        shown: &row.name,
        exact: &row.name,
        hint: "",
    };
    let named = row.id;
    if !begun {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    parts::typed_box(&mut within, state, &of, || {
        std::rc::Rc::new(move |state: &mut State, name: &str| {
            state.edit("Rename", |edit| edit.set(named, "Name", name.into()));
        })
    });
    // Beginning to type ends what was typed before, and with it what was being named.
    state.explorer.naming = Some(named);
}

fn triangle(ui: &Ui, rect: Rect, open: bool, colour: egui::Color32) {
    let at = rect.center();
    let points = match open {
        true => [(-4.0, -2.0), (4.0, -2.0), (0.0, 3.0)],
        false => [(-2.0, -4.0), (3.0, 0.0), (-2.0, 4.0)],
    };
    let points = points.map(|(x, y)| at + vec2(x, y)).to_vec();
    let none = egui::Stroke::NONE;
    ui.painter()
        .add(Shape::convex_polygon(points, colour, none));
}

/// The arrow keys, once a row has been clicked: up and down select, right folds open or goes
/// in, and left folds shut or goes out.
fn keys(ui: &mut Ui, state: &mut State, rows: &[Row], list: Id) {
    let ours = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..egui::EventFilter::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(list, ours));
    let Some(at) = state.selection.last() else {
        return;
    };
    let Some(n) = rows.iter().position(|row| row.id == at) else {
        return;
    };
    let pressed =
        |ui: &mut Ui, key: Key| ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
    let row = &rows[n];
    let to = if pressed(ui, Key::ArrowDown) {
        rows.get(n + 1)
    } else if pressed(ui, Key::ArrowUp) {
        n.checked_sub(1).map(|n| &rows[n])
    } else if pressed(ui, Key::ArrowRight) {
        if row.holds && !row.open {
            state.explorer.fold(row.id, true);
            return;
        }
        rows.get(n + 1).filter(|next| next.depth > row.depth)
    } else if pressed(ui, Key::ArrowLeft) {
        if row.open && state.explorer.search.is_empty() {
            state.explorer.fold(row.id, false);
            return;
        }
        rows[..n].iter().rfind(|other| other.depth < row.depth)
    } else {
        None
    };
    if let Some(to) = to {
        state.select_in_view(to.id, Pick::Only);
    }
}
