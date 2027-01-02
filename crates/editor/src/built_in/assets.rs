//! The project's assets: small pictures of them to look through and find one in, what uses
//! each, and a way to add, rename and use them.

use std::rc::Rc;

use egui::{
    pos2, vec2, Color32, CornerRadius, Rect, RichText, Role, Sense, Stroke, StrokeKind, TextStyle,
    TextureId, Ui, UiBuilder, Vec2, WidgetInfo,
};
use placewright_core::Value;

use crate::assets::{self, size, Pictures, Row, Shows, Sort};
use crate::icons::Icon;
use crate::properties::Property;
use crate::registry::{Action, Adding, Field, MenuEntry, MenuItem, Panel, Registry, Side};
use crate::screens::parts::{self, TypedBox};
use crate::screens::style::semibold;
use crate::state::{Ask, State};
use crate::theme::Use;

/// The bar's menu of them.
const MENU: &str = "Assets";

/// How large the picture in a tile is, and the tile with its name, in points.
const PICTURE: f32 = 64.0;
const TILE: Vec2 = vec2(92.0, 90.0);

/// How wide the details are, and how wide the panel has to be for them to be beside the list.
const DETAILS: f32 = 290.0;
const LEAST_WITH_DETAILS: f32 = 480.0;

/// How many of the places that use one are listed.
const MOST_USES: usize = 200;

/// No tint: the picture is as it is in the file. It is no colour of the editor's.
const AS_IT_IS: Color32 = Color32::WHITE;

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    let has_project = |state: &State| state.assets.game().is_some();
    to.action(
        Action::new("add-assets", "Add assets\u{2026}", |state| {
            state.ask(Ask::ChooseAssets);
        })
        .about("Copy images, sounds and other files into the project's assets")
        .can(has_project),
    )?;
    let shows: [(&str, &str, Shows); 2] = [
        ("unused-assets", "Show what is used nowhere", Shows::Unused),
        ("missing-assets", "Show what is missing", Shows::Missing),
    ];
    for (id, name, shows) in shows {
        to.action(
            Action::new(id, name, move |state| {
                state.assets.shows = shows;
                state.assets.search.clear();
                state.show_panel(assets::PANEL);
            })
            .can(has_project),
        )?;
    }
    to.action(
        Action::new("upload-assets", "Upload to Roblox\u{2026}", |state| {
            state.open_upload();
        })
        .about("For a game that is to be on Roblox too. Nothing here needs it")
        .can(has_project),
    )?;
    for (group, action) in [
        ("files", "add-assets"),
        ("look", "unused-assets"),
        ("look", "missing-assets"),
        ("roblox", "upload-assets"),
    ] {
        to.menu(MenuEntry {
            id: format!("assets-{action}"),
            menu: MENU.to_owned(),
            group: group.to_owned(),
            item: MenuItem::Action(action.to_owned()),
        })?;
    }
    to.field(Field {
        id: "asset".to_owned(),
        of: Rc::new(|property| assets::wanted(property).is_some()),
        draw: Rc::new(field),
    })?;
    to.panel(Panel {
        id: assets::PANEL.to_owned(),
        name: "Assets".to_owned(),
        side: Side::Below,
        size: 200.0,
        draw: Rc::new(show),
    })
}

/// What names an asset: typed, or picked from the panel.
fn field(ui: &mut Ui, state: &mut State, property: &Property) {
    let Some(sort) = assets::wanted(property) else {
        return;
    };
    if property.can_change && state.can_change() && state.assets.game().is_some() {
        let giving = state.assets.giving.as_ref();
        let waits = giving.is_some_and(|giving| giving.property.name == property.name);
        let help = match waits {
            true => "Click one among the assets. Esc stops".to_owned(),
            false => format!("Pick {} of the project", sort.one()),
        };
        let name = format!("Pick {}", property.name);
        let button = parts::small_button(ui, state, icon(sort), &name, waits.then_some(true));
        if button.on_hover_text(help).clicked() {
            let ids = state.selection.ids().to_vec();
            match waits {
                true => state.assets.giving = None,
                false => state.give_asset(ids, property.clone(), sort),
            }
        }
        let is_empty = match &property.last {
            Value::String(text) => text.is_empty(),
            value => state.document.as_ref().is_none_or(|document| {
                let text = crate::values::typed(document.model().class_db(), value);
                text.is_none_or(|text| text.is_empty())
            }),
        };
        if !is_empty || property.value.is_none() {
            let name = format!("Clear {}", property.name);
            if parts::cross(ui, state, &name).clicked() {
                let ids = state.selection.ids().to_vec();
                state.set_asset(&ids, property, "");
                return;
            }
        }
    }
    super::fields::typed(ui, state, property);
}

fn icon(sort: Sort) -> Icon {
    match sort {
        Sort::Image => Icon::Picture,
        Sort::Sound => Icon::Sound,
        Sort::Mesh => Icon::Mesh,
        Sort::Animation => Icon::Turn,
        Sort::Video => Icon::Camera,
        Sort::Font => Icon::Text,
        Sort::Model => Icon::Model,
        Sort::Other => Icon::Other,
    }
}

fn show(ui: &mut Ui, state: &mut State, _: &Registry) {
    state.assets.in_sight = true;
    if state.assets.game().is_none() {
        let words = "Assets belong to a project, and this place is open by itself";
        return parts::nothing(ui, state, words);
    }
    top(ui, state);
    if let Some(giving) = &state.assets.giving {
        let of = &giving.property.name;
        let words = format!("Click {} for {of}. Esc stops", giving.sort.one());
        ui.label(RichText::new(words).color(state.colour(Use::Link)));
    }
    let room = ui.available_rect_before_wrap();
    let chosen = state.assets.chosen.clone();
    let chosen = chosen.and_then(|name| state.assets.row(&name).cloned());
    let (list, details) = match &chosen {
        Some(_) if room.width() >= LEAST_WITH_DETAILS => {
            let (list, details) = room.split_left_right_at_x(room.right() - DETAILS);
            (list, Some(details.with_min_x(details.left() + 10.0)))
        }
        _ => (room, None),
    };
    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| tiles(ui, state));
    if let (Some(rect), Some(row)) = (details, chosen) {
        let line = Stroke::new(1.0, state.colour(Use::Edge));
        ui.painter().vline(rect.left() - 5.0, rect.y_range(), line);
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            about(ui, state, &row);
        });
    }
}

/// What is looked for, which are shown, and a button to add some.
fn top(ui: &mut Ui, state: &mut State) {
    ui.allocate_ui(vec2(ui.available_width(), 22.0), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Add\u{2026}").clicked() {
                state.ask(Ask::ChooseAssets);
            }
            let mut shows = state.assets.shows;
            let list = egui::ComboBox::from_id_salt("shows")
                .width(118.0)
                .selected_text(shows.name())
                .show_ui(ui, |ui| {
                    for one in Shows::all() {
                        ui.selectable_value(&mut shows, one, one.name());
                    }
                });
            list.response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Which assets"));
            state.assets.shows = shows;
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let mut search = std::mem::take(&mut state.assets.search);
                parts::search(ui, state, &mut search, "Find an asset");
                state.assets.search = search;
            });
        });
    });
}

fn tiles(ui: &mut Ui, state: &mut State) {
    let listed = state.assets.listed();
    if listed.is_empty() {
        let words = match state.assets.shows {
            _ if state.assets.waits() && state.assets.looked.rows.is_empty() => "Looking\u{2026}",
            _ if state.assets.looked.failed.is_some() => "They cannot be read. See the output",
            _ if !state.assets.search.trim().is_empty() => "No asset has that name",
            Shows::All => "No assets yet. Drop images, sounds or other files here",
            Shows::Unused if !state.assets.looked.with_uses => "Looking\u{2026}",
            Shows::Unused => "Every asset is used",
            Shows::Missing => "Nothing is missing",
            Shows::Of(_) => "There is none of these",
        };
        return parts::nothing(ui, state, words);
    }
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let across = ((ui.available_width() - 12.0) / TILE.x).floor().max(1.0) as usize;
    let mut list = egui::ScrollArea::vertical()
        .id_salt("assets")
        .auto_shrink(false);
    if state.assets.reveal {
        let name = state.assets.chosen.as_deref();
        let at = listed
            .iter()
            .position(|at| name == Some(&state.assets.looked.rows[*at].name));
        if let Some(at) = at {
            state.assets.reveal = false;
            list = list.vertical_scroll_offset((at / across) as f32 * TILE.y);
        }
    }
    let rows = listed.len().div_ceil(across);
    let mut clicked = None;
    list.show_rows(ui, TILE.y, rows, |ui, shown| {
        for row in shown {
            ui.horizontal(|ui| {
                for at in listed.iter().skip(row * across).take(across) {
                    if tile(ui, state, *at) {
                        clicked = Some(state.assets.looked.rows[*at].name.clone());
                    }
                }
            });
        }
    });
    if let Some(name) = clicked {
        state.choose_asset(&name);
    }
}

/// The name without the folders it is in.
fn last(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn tile(ui: &mut Ui, state: &mut State, at: usize) -> bool {
    let (rect, response) = ui.allocate_exact_size(TILE, Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let texture = picture_at(state, at);
    let row = &state.assets.looked.rows[at];
    let chosen = state.assets.chosen.as_ref() == Some(&row.name);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &row.name));
    let inner = rect.shrink(2.0);
    let marked = response.hovered() || response.has_focus();
    let round = CornerRadius::same(4);
    let ground = match (chosen, marked) {
        (true, _) => Some(Use::Selection),
        (_, true) => Some(Use::Hovered),
        _ => None,
    };
    if let Some(ground) = ground {
        ui.painter().rect_filled(inner, round, state.colour(ground));
    }
    let middle = pos2(rect.center().x, inner.top() + 4.0 + PICTURE / 2.0);
    picture(
        ui,
        state,
        row,
        texture,
        Rect::from_center_size(middle, Vec2::splat(PICTURE)),
    );
    let name = last(&row.name);
    let text = match (&row.note, chosen) {
        (Some(_), _) => Use::Warning,
        (None, true) => Use::TextOnSelection,
        (None, false) => Use::Text,
    };
    let line = Rect::from_min_max(pos2(inner.left() + 3.0, inner.bottom() - 17.0), inner.max);
    parts::line(
        ui,
        line.shrink2(vec2(2.0, 0.0)),
        name,
        TextStyle::Small,
        text,
        state,
    );
    let clicked = response.clicked();
    response.on_hover_ui(|ui| {
        ui.label(&row.name);
        let words = match (&row.file, row.uses.len()) {
            (None, _) => "it has no file".to_owned(),
            (_, 0) if !state.assets.looked.with_uses => row.about.clone(),
            (_, 0) => format!("{}, used nowhere", row.about),
            (_, 1) => format!("{}, used once", row.about),
            (_, count) => format!("{}, used {count} times", row.about),
        };
        ui.label(RichText::new(words).color(state.colour(Use::TextFaint)));
    });
    clicked
}

fn picture_at(state: &mut State, at: usize) -> Option<TextureId> {
    let assets = &mut state.assets;
    picture_of(&mut assets.pictures, &assets.looked.rows[at])
}

fn picture_of(pictures: &mut Pictures, row: &Row) -> Option<TextureId> {
    let of = row.file.as_ref().filter(|_| row.sort == Sort::Image)?;
    pictures.get(of)
}

/// The small picture of an asset, or what stands for its kind.
fn picture(ui: &Ui, state: &State, row: &Row, texture: Option<TextureId>, rect: Rect) {
    let painter = ui.painter();
    let round = CornerRadius::same(3);
    painter.rect_filled(rect, round, state.colour(Use::Field));
    match texture {
        Some(texture) => {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture, rect, whole, AS_IT_IS);
        }
        None => {
            let icon = icon(row.sort);
            let colour = match row.file {
                Some(_) => icon.colour(),
                None => Use::Warning,
            };
            icon.paint(
                painter,
                rect.shrink(rect.width() * 0.3),
                state.colour(colour),
            );
        }
    }
    if row.file.is_none() {
        let edge = Stroke::new(1.0, state.colour(Use::Warning));
        painter.rect_stroke(rect, round, edge, StrokeKind::Inside);
    }
}

/// All there is to say of one, and what can be done with it.
fn about(ui: &mut Ui, state: &mut State, row: &Row) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let list = egui::ScrollArea::vertical()
        .id_salt("about")
        .auto_shrink(false);
    list.show(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(PICTURE), Sense::hover());
            let texture = picture_of(&mut state.assets.pictures, row);
            picture(ui, state, row, texture, rect);
            ui.vertical(|ui| {
                let name = RichText::new(last(&row.name)).font(semibold(13.0));
                ui.add(egui::Label::new(name.color(state.colour(Use::TextStrong))).truncate());
                let size = row.file.as_ref().map(|(_, bytes, _)| size(*bytes));
                let words = [Some(row.about.clone()), size];
                let words: Vec<String> = words.into_iter().flatten().collect();
                let faint = state.colour(Use::TextFaint);
                ui.label(RichText::new(words.join(", ")).color(faint));
                ui.horizontal(|ui| {
                    let has_name = !row.reference.is_empty();
                    let copy = ui.add_enabled(has_name, egui::Button::new("Copy path"));
                    let help = format!("{}\nWhat names it in a script", row.reference);
                    if copy.on_hover_text(help).clicked() {
                        state.give_clipboard(Some(row.reference.clone()));
                    }
                    let folder = row.file.as_ref().and_then(|(path, ..)| path.parent());
                    if let Some(folder) = folder {
                        if ui.button("Show file").clicked() {
                            state.ask(Ask::ShowFolder(folder.to_owned()));
                        }
                    }
                });
            });
        });
        if let Some(note) = &row.note {
            ui.label(RichText::new(note).color(state.colour(Use::Warning)));
        }
        if let Some(path) = &row.path {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Path").color(state.colour(Use::TextFaint)));
                let of = TypedBox {
                    id: egui::Id::unique("asset path"),
                    name: "Path of the asset",
                    shown: path,
                    exact: path,
                    hint: "",
                };
                let from = path.clone();
                parts::typed_box(ui, state, &of, || {
                    Rc::new(move |state, to| state.rename_asset(&from, to))
                })
                .on_hover_text("Another path here renames it, with all that names it");
            });
        }
        stands(ui, state, row);
        used_by(ui, state, row);
    });
}

/// Where it stands on Roblox, for a project that has anything there.
fn stands(ui: &mut Ui, state: &State, row: &Row) {
    let looked = &state.assets.looked;
    let (Some((to, items)), false) = (&looked.stands, looked.owners.is_empty()) else {
        return;
    };
    let item = items
        .iter()
        .find(|item| Some(&item.file) == row.path.as_ref());
    let Some(item) = item else {
        return;
    };
    let id = item
        .id
        .map_or_else(String::new, |id| format!(", rbxassetid://{id}"));
    let words = format!("On Roblox, for {to}: {}{id}", item.state);
    ui.label(RichText::new(words).color(state.colour(Use::TextFaint)));
}

fn used_by(ui: &mut Ui, state: &State, row: &Row) {
    let faint = state.colour(Use::TextFaint);
    if !state.assets.looked.with_uses {
        ui.label(RichText::new("Looking for what uses it\u{2026}").color(faint));
        return;
    }
    let heading = match (row.uses.len(), row.added, &row.path) {
        (0, true, _) => "Nothing names it, and the project file keeps it",
        (0, _, Some(_)) => "Used nowhere. It is in the built game all the same",
        (0, _, None) => "Used nowhere",
        _ => "Used by",
    };
    ui.label(RichText::new(heading).color(faint));
    for line in row.uses.iter().take(MOST_USES) {
        ui.add(egui::Label::new(line).truncate())
            .on_hover_text(line);
    }
    if let Some(more) = row
        .uses
        .len()
        .checked_sub(MOST_USES)
        .filter(|more| *more > 0)
    {
        ui.label(RichText::new(format!("and {more} more")).color(faint));
    }
}
