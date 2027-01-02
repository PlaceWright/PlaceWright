//! The panel along the window's right.

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    vec2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Response, ScrollArea, Sense, Stroke,
    TextEdit, Ui, UiBuilder,
};

use super::{Inspector, Line, Selected, Tab};
use crate::say::{Control, Passed, PassedKind, Row, Side};
use crate::style::Style;

const ROW: f32 = 21.0;
const REMOTE_ROW: f32 = 40.0;
const INDENT: f32 = 14.0;
const TEXT: f32 = 13.0;
const SMALL: f32 = 11.5;
const NARROWEST: f32 = 340.0;
const MARGIN: f32 = 10.0;

/// How long it says that something was copied, in seconds.
const SAYS_COPIED: f64 = 1.5;

/// One line of text from `at`'s left, or its right, cut short to fit in it.
fn words(ui: &Ui, at: Rect, text: &str, size: f32, colour: Color32, right: bool) -> f32 {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), colour);
    job.wrap = TextWrapping {
        max_width: at.width().max(0.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    let (wide, high) = (galley.size().x, galley.size().y);
    let left = match right {
        true => at.right() - wide,
        false => at.left(),
    };
    let place = Pos2::new(left, at.center().y - high / 2.0);
    ui.painter().galley(place, galley, colour);
    wide
}

/// A button of a row of which one is chosen.
fn choice(ui: &mut Ui, style: &Style, chosen: bool, text: &str) -> Response {
    let (fill, colour) = match chosen {
        true => (style.accent, style.on_accent),
        false => (style.button, style.text),
    };
    let text = egui::RichText::new(text).size(TEXT).color(colour);
    ui.add(egui::Button::new(text).fill(fill))
}

/// How a row lies under the pointer, or when it is the one chosen.
fn ground(ui: &Ui, style: &Style, at: Rect, chosen: bool, hovered: bool, n: usize) {
    let fill = match (chosen, hovered, n % 2) {
        (true, ..) => style.selection,
        (false, true, _) => style.hovered,
        (false, false, 1) => style.stripe,
        _ => return,
    };
    ui.painter().rect_filled(at, 0.0, fill);
}

impl Inspector {
    pub(super) fn draw(&mut self, ui: &mut Ui, style: &Style, now: f64) {
        let window = ui.max_rect();
        let widest = (window.width() * 0.8).max(NARROWEST);
        self.width = self.width.clamp(NARROWEST, widest);
        self.area = Rect::from_min_max(
            Pos2::new(window.right() - self.width, window.top()),
            window.max,
        );
        let inside = self.area.shrink2(vec2(MARGIN, 8.0));
        let builder = UiBuilder::new().max_rect(inside).id_salt("inspector");
        let mut ui = ui.new_child(builder);
        style.lay_on(&mut ui);
        let ui = &mut ui;
        ui.painter().rect_filled(self.area, 0.0, style.panel);
        let edge = self.area.x_range().min;
        (ui.painter()).vline(edge, self.area.y_range(), Stroke::new(1.0, style.edge));
        let grip = Rect::from_x_y_ranges(edge - 3.0..=edge + 5.0, self.area.y_range());
        let grip = ui.interact(grip, Id::unique("inspector's edge"), Sense::drag());
        if grip.hovered() || grip.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            (ui.painter()).vline(edge, self.area.y_range(), Stroke::new(2.0, style.accent));
        }
        self.width -= grip.drag_delta().x;

        self.head(ui, style);
        self.sides(ui, style);
        self.search_field(ui, style);
        ui.add_space(2.0);
        let left = ui.available_rect_before_wrap();
        let tall = left.height();
        let top = Rect::from_min_size(left.min, vec2(left.width(), tall * self.split));
        let bottom = Rect::from_min_max(Pos2::new(left.left(), top.bottom() + 8.0), left.max);
        ui.scope_builder(UiBuilder::new().max_rect(top), |ui| {
            ui.set_clip_rect(top);
            match self.tab {
                Tab::Tree => self.tree(ui, style, top),
                Tab::Remotes => self.passed(ui, style, top),
            }
        });
        let between = Rect::from_x_y_ranges(left.x_range(), top.bottom()..=bottom.top());
        let split = ui.interact(between, Id::unique("inspector's split"), Sense::drag());
        let colour = match split.hovered() || split.dragged() {
            true => style.accent,
            false => style.edge,
        };
        (ui.painter()).hline(
            between.x_range(),
            between.center().y,
            Stroke::new(1.0, colour),
        );
        if split.hovered() || split.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        self.split = (self.split + split.drag_delta().y / tall.max(1.0)).clamp(0.15, 0.85);
        ui.scope_builder(UiBuilder::new().max_rect(bottom), |ui| {
            self.instance(ui, style, now);
        });
    }

    fn head(&mut self, ui: &mut Ui, style: &Style) {
        ui.horizontal(|ui| {
            for (tab, name) in [(Tab::Tree, "Tree"), (Tab::Remotes, "Remotes")] {
                if choice(ui, style, self.tab == tab, name).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.at_once();
                }
            }
            let stands = self.state.stands;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.toggle();
                }
                let step = ui.add_enabled(stands, egui::Button::new("Step"));
                if step.clicked() {
                    self.control(Control::Step);
                    self.at_once();
                }
                let (name, control) = match stands {
                    true => ("Resume", Control::Resume),
                    false => ("Pause", Control::Pause),
                };
                if ui.button(name).clicked() {
                    self.control(control);
                }
                if stands {
                    let text = egui::RichText::new("Paused").size(SMALL);
                    ui.label(text.color(style.changed));
                }
            });
        });
    }

    /// Whose tree is shown.
    fn sides(&mut self, ui: &mut Ui, style: &Style) {
        ui.horizontal_wrapped(|ui| {
            let servers = self.state.servers.clone();
            let at = self.server_side();
            for server in &servers {
                let side = Side::Server(server.number);
                let name = match servers.len() {
                    1 => "Server".to_owned(),
                    _ => format!("Server of {}", server.name),
                };
                let chosen = self.shows_server && at == Some(side);
                if choice(ui, style, chosen, &name).clicked() && !chosen {
                    self.server = Some(server.number);
                    self.show_side(true);
                }
            }
            let mut players = self.state.players.clone();
            players.sort_unstable();
            for player in players {
                let chosen = !self.shows_server && self.player == player;
                let name = match player == self.me && self.state.players.len() > 1 {
                    true => format!("Player {player} (this window)"),
                    false => format!("Player {player}"),
                };
                if choice(ui, style, chosen, &name).clicked() && !chosen {
                    self.player = player;
                    self.show_side(false);
                }
            }
        });
    }

    fn search_field(&mut self, ui: &mut Ui, style: &Style) {
        let (hint, search) = match self.tab {
            Tab::Tree => ("Search names and classes", &mut self.search),
            Tab::Remotes => ("Search the remotes", &mut self.search_remotes),
        };
        let hint = egui::RichText::new(hint).color(style.faint);
        let field = TextEdit::singleline(search)
            .id(Id::unique("inspector's search"))
            .hint_text(hint)
            .desired_width(f32::INFINITY);
        let field = ui.add(field);
        self.typing = field.has_focus();
        if field.changed() {
            self.rows_due = 0.0;
        }
    }

    fn tree(&mut self, ui: &mut Ui, style: &Style, at: Rect) {
        let Some(side) = self.shown() else {
            ui.label("The server has not started yet.");
            return;
        };
        let chosen = self.own_here();
        let Some(tree) = self.trees.get(&side) else {
            return;
        };
        let count = tree.rows.len() + usize::from(tree.more);
        if count == 0 {
            let words = match self.search.trim().is_empty() {
                true => "Nothing has come yet.",
                false => "Nothing is called that.",
            };
            ui.colored_label(style.faint, words);
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::vertical()
            .id_salt(("tree", side))
            .auto_shrink(false);
        let wanted = self.scrolls_to;
        let to = wanted.and_then(|own| tree.rows.iter().position(|row| row.own == own));
        if let Some(n) = to {
            area = area.vertical_scroll_offset((n as f32 * ROW - at.height() / 2.0).max(0.0));
            self.scrolls_to = None;
        }
        let mut clicked: Option<(Row, bool)> = None;
        area.show_rows(ui, ROW, count, |ui, range| {
            for n in range {
                let size = vec2(ui.available_width(), ROW);
                let (place, row) = ui.allocate_exact_size(size, Sense::click());
                let Some(of) = tree.rows.get(n) else {
                    let words_ = "There are more: search for what is not here.";
                    words(ui, place, words_, SMALL, style.faint, false);
                    continue;
                };
                let is_chosen = chosen == Some(of.own);
                ground(ui, style, place, is_chosen, row.hovered(), 0);
                let left = place.left() + 4.0 + f32::from(of.depth) * INDENT;
                let fold = Rect::from_min_size(Pos2::new(left, place.top()), vec2(14.0, ROW));
                let colour = match is_chosen {
                    true => style.on_selection,
                    false => style.text,
                };
                let faint = match is_chosen {
                    true => style.on_selection,
                    false => style.faint,
                };
                let searched = !of.within.is_empty();
                let is_open = tree.open.contains(&of.own);
                if of.has_children && self.search.trim().is_empty() {
                    triangle(ui, fold.center(), is_open, faint);
                }
                // One that only this side has is told apart.
                let alone = of.net.is_none() && of.depth > 0 && !self.shows_server;
                let room = place.with_min_x(fold.right() + 2.0).shrink2(vec2(4.0, 0.0));
                // Scripts find a service by its class, whatever it is called.
                let name = match of.depth == 0 && !searched {
                    true => &of.class,
                    false => &of.name,
                };
                let wide = words(ui, room, name, TEXT, colour, false);
                let mut note = String::new();
                if of.class != *name {
                    note.clone_from(&of.class);
                }
                if searched {
                    note = format!("{note} in {}", of.within);
                }
                if alone {
                    note.push_str(", this client's own");
                }
                let rest = room.with_min_x((room.left() + wide + 10.0).min(room.right()));
                words(ui, rest, note.trim_start_matches(", "), SMALL, faint, true);
                if row.clicked() {
                    let pointer = row.interact_pointer_pos();
                    let on_fold = pointer.is_some_and(|at| fold.expand(2.0).contains(at));
                    clicked = Some((of.clone(), on_fold && of.has_children));
                } else if row.double_clicked() {
                    clicked = Some((of.clone(), of.has_children));
                }
            }
        });
        if let Some((row, folds)) = clicked {
            if folds {
                let tree = self.trees.entry(side).or_default();
                if !tree.open.remove(&row.own) {
                    tree.open.insert(row.own);
                }
                self.rows_due = 0.0;
            } else {
                self.select(side, &row);
            }
        }
    }

    fn passed(&mut self, ui: &mut Ui, style: &Style, _: Rect) {
        let search = self.search_remotes.trim().to_lowercase();
        let is_found = |passed: &&Passed| {
            let has = |text: &str| text.to_lowercase().contains(&search);
            search.is_empty() || has(&passed.remote) || has(&passed.args)
        };
        let found: Vec<&Passed> = self.remotes.iter().filter(is_found).collect();
        if found.is_empty() {
            let words = match self.remotes.is_empty() {
                true => "No remote has passed since this was opened.",
                false => "No remote that has passed is called that.",
            };
            ui.colored_label(style.faint, words);
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut clicked = None;
        let area = ScrollArea::vertical()
            .id_salt("remotes")
            .auto_shrink(false)
            .stick_to_bottom(true);
        area.show_rows(ui, REMOTE_ROW, found.len(), |ui, range| {
            for n in range {
                let passed = found[n];
                let size = vec2(ui.available_width(), REMOTE_ROW);
                let (place, row) = ui.allocate_exact_size(size, Sense::click());
                let odd = usize::from(passed.number % 2 == 1);
                ground(ui, style, place, false, row.hovered(), odd);
                let room = place.shrink2(vec2(6.0, 3.0));
                let (first, second) = room.split_top_bottom_at_fraction(0.5);
                let time = format!("{}.{:02} s", passed.at / 100, passed.at % 100);
                let wide = words(ui, first, &time, SMALL, style.faint, true);
                let name = first.with_max_x(first.right() - wide - 8.0);
                words(ui, name, &passed.remote, TEXT, style.strong, false);
                let (how, colour) = told(passed, style);
                let wide = words(ui, second, &how, SMALL, colour, false);
                let args = second.with_min_x((second.left() + wide + 8.0).min(second.right()));
                words(ui, args, &passed.args, SMALL, style.text, false);
                if row.clicked() {
                    clicked = passed.own;
                }
            }
        });
        if let (Some(own), Some(number)) = (clicked, self.remotes_of) {
            self.choose(Selected {
                side: Side::Server(number),
                own,
                net: None,
                service: None,
            });
        }
    }

    /// What is selected: its name, its file and its properties on both sides.
    fn instance(&mut self, ui: &mut Ui, style: &Style, now: f64) {
        let sides = [&self.both.server, &self.both.player];
        let abouts = sides.map(|side| side.as_ref().and_then(|about| about.as_ref()));
        let Some(about) = abouts[0].or(abouts[1]) else {
            let words = match (&self.selected, sides.iter().all(|side| side.is_some())) {
                (None, _) => "Choose an instance to see its properties on both sides.",
                (Some(_), true) => "It is gone.",
                (Some(_), false) => "",
            };
            ui.colored_label(style.faint, words);
            return;
        };
        // One that has the other's name on the wire is learned of by either.
        if let Some(selected) = &mut self.selected {
            selected.net = selected.net.or(about.net);
        }
        let mut copies: Option<String> = None;
        let wide = ui.available_width();
        let line = |ui: &mut Ui, sense| ui.allocate_exact_size(vec2(wide, ROW), sense);
        let path = about.path.join(".");
        let (at, name) = line(ui, Sense::click());
        words(ui, at, &path, TEXT + 1.0, style.strong, false);
        if name.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            copies = Some(path);
        }
        let file = about.file.clone().or_else(|| self.file.clone());
        let (at, from) = line(ui, Sense::click());
        match &file {
            Some(file) => {
                let label = words(ui, at, "From", SMALL, style.faint, false);
                let at = at.with_min_x(at.left() + label + 6.0);
                let wide = words(ui, at, &file.file, TEXT, style.link, false);
                let rest = at.with_min_x((at.left() + wide + 8.0).min(at.right()));
                words(ui, rest, &file.part, SMALL, style.faint, false);
                if from.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    copies = Some(file.file.clone());
                }
            }
            None => {
                let words_ = match (abouts[0].is_some(), abouts[1].is_some()) {
                    (false, true) => "Made by this client as the game ran",
                    _ => "From no file: it was made as the game ran",
                };
                words(ui, at, words_, SMALL, style.faint, false);
            }
        }
        let differ = |line: &&Line| matches!(line, Line::Property { differs: true, .. });
        let count = self.lines.iter().filter(differ).count();
        ui.horizontal(|ui| {
            let (words, colour) = match (abouts, sides.iter().all(|side| side.is_some())) {
                (_, false) => (String::new(), style.faint),
                ([Some(_), None], _) => ("The player has none of it".to_owned(), style.faint),
                ([None, _], _) => ("The server has none of it".to_owned(), style.faint),
                _ if count == 0 => ("Both sides have the same".to_owned(), style.faint),
                _ if count == 1 => ("1 value differs".to_owned(), style.changed),
                _ => (format!("{count} values differ"), style.changed),
            };
            ui.label(egui::RichText::new(words).size(SMALL).color(colour));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = egui::RichText::new("Only what differs").size(SMALL);
                ui.checkbox(&mut self.only_different, text);
                if now < self.copied_until {
                    let text = egui::RichText::new("Copied").size(SMALL);
                    ui.label(text.color(style.faint));
                }
            });
        });
        let columns = |at: Rect| {
            let name = at.left() + at.width() * 0.36;
            let middle = at.left() + at.width() * 0.68;
            [
                Rect::from_x_y_ranges(at.left() + 6.0..=name - 4.0, at.y_range()),
                Rect::from_x_y_ranges(name..=middle - 6.0, at.y_range()),
                Rect::from_x_y_ranges(middle..=at.right() - 4.0, at.y_range()),
            ]
        };
        let (at, _) = line(ui, Sense::hover());
        ui.painter().rect_filled(at, 0.0, style.bar);
        let player = format!("Player {}", self.player);
        for (at, name) in columns(at).into_iter().zip(["Name", "Server", &player]) {
            words(ui, at, name, SMALL, style.faint, false);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let only = self.only_different;
        let lines: Vec<&Line> = (self.lines.iter())
            .filter(|line| !only || differ(line))
            .collect();
        let area = ScrollArea::vertical()
            .id_salt("properties")
            .auto_shrink(false);
        area.show_rows(ui, ROW, lines.len(), |ui, range| {
            for n in range {
                let size = vec2(ui.available_width(), ROW);
                let (at, row) = ui.allocate_exact_size(size, Sense::click());
                let (name, server, player, differs) = match lines[n] {
                    Line::Heading(name) => {
                        let at = at.shrink2(vec2(6.0, 0.0));
                        words(ui, at, name, SMALL, style.faint, false);
                        continue;
                    }
                    Line::Property {
                        name,
                        server,
                        player,
                        differs,
                    } => (name, server, player, *differs),
                };
                if differs {
                    ui.painter().rect_filled(at, 0.0, style.differs);
                    let mark = Rect::from_min_size(at.min, vec2(3.0, ROW));
                    ui.painter().rect_filled(mark, 0.0, style.changed);
                } else {
                    ground(ui, style, at, false, row.hovered(), n);
                }
                let [of_name, of_server, of_player] = columns(at);
                words(ui, of_name, name, TEXT, style.text, false);
                for (at, value) in [(of_server, server), (of_player, player)] {
                    let value = value.as_deref().unwrap_or("–");
                    let colour = match differs {
                        true => style.changed,
                        false => style.text,
                    };
                    words(ui, at, value, TEXT, colour, false);
                }
                let at = row.hover_pos();
                let under = match at {
                    Some(at) if at.x >= of_player.left() => player.as_ref(),
                    Some(at) if at.x >= of_server.left() => server.as_ref(),
                    _ => None,
                };
                if let Some(value) = under.filter(|value| !value.is_empty()) {
                    if row.clicked() {
                        copies = Some(value.clone());
                    }
                    row.on_hover_text(value);
                }
            }
        });
        if let Some(text) = copies {
            ui.ctx().copy_text(text);
            self.copied_until = now + SAYS_COPIED;
        }
    }
}

/// Which way a message went and how, in words.
fn told(passed: &Passed, style: &Style) -> (String, Color32) {
    let player = passed.player.as_deref();
    let way = match (passed.to_server, player) {
        (true, player) => format!("{} to the server", player.unwrap_or("A client")),
        (false, Some(player)) => format!("The server to {player}"),
        (false, None) => "The server to all".to_owned(),
    };
    match passed.kind {
        PassedKind::Fired => (way, style.faint),
        PassedKind::FiredUnreliably => (format!("{way}, unreliably"), style.faint),
        PassedKind::Invoked => (format!("{way}, asking"), style.faint),
        PassedKind::Returned => (format!("{way}, answering"), style.faint),
        PassedKind::Failed => (format!("{way}, with an error"), style.error),
    }
}

fn triangle(ui: &Ui, at: Pos2, open: bool, colour: Color32) {
    let corners = match open {
        true => [vec2(-4.0, -2.0), vec2(4.0, -2.0), vec2(0.0, 3.0)],
        false => [vec2(-2.0, -4.0), vec2(3.0, 0.0), vec2(-2.0, 4.0)],
    };
    let corners = corners.map(|corner| at + corner).to_vec();
    let shape = egui::Shape::convex_polygon(corners, colour, Stroke::NONE);
    ui.painter().add(shape);
}
