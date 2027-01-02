//! The explorer: the place's tree, to look through, to search and to select in.

use egui::{
    pos2, vec2, CornerRadius, Id, Key, Rect, Role, Sense, Shape, TextStyle, Ui, WidgetInfo,
};

use crate::explorer::Row;
use crate::registry::Registry;
use crate::screens::parts::{self, ROW};
use crate::selection::Pick;
use crate::state::State;
use crate::theme::Use;

/// How much further in each level of the tree starts, in points.
const STEP: f32 = 14.0;

pub fn show(ui: &mut Ui, state: &mut State, _: &Registry) {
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
            row(ui, state, &rows, n, line(n), list);
        }
    });
}

fn row(ui: &mut Ui, state: &mut State, rows: &[Row], n: usize, rect: Rect, list: Id) {
    let row = &rows[n];
    let response = ui.interact(rect, ui.scope_id().with(row.id), Sense::click());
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
    let name = Rect::from_min_max(pos2(icon.right() + 5.0, rect.top()), rect.max);
    let colour = match (selected, row.found) {
        (true, _) => Use::TextOnSelection,
        (false, true) => Use::Text,
        (false, false) => Use::TextFaint,
    };
    parts::line(ui, name, &row.name, TextStyle::Body, colour, state);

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
            None => state.selection.pick(row.id, Pick::Only),
        }
        // The arrow keys go on from here.
        ui.memory_mut(|memory| memory.request_focus(list));
    }
    response.on_hover_text(format!("{} ({})", row.name, row.class));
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
