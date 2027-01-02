//! Stories in any `egui`: [`Panel::show`] lays all of it out, and its parts, each a function,
//! may be put elsewhere. The pictures are images of the program's own, by [`Pane::id`], which
//! [`Stories::draw`] gives the window's renderer.

use egui::{
    Align, Align2, Color32, Event, EventFilter, FontId, ImeEvent, Layout, MouseWheelUnit, Pos2,
    Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextStyle, TextureId, Ui,
    Vec2, WidgetInfo,
};
use placewright_gui::Edit;
use placewright_script::{InputEvent, MouseButton, OutputLevel};

use crate::control::{Control, Kind};
use crate::keys;
use crate::play::Found;
use crate::stories::{Pane, Size, Stands, Stories};

/// The room between two pictures.
const GAP: f32 = 16.0;

/// How tall what is written over a picture is.
const HEADING: f32 = 22.0;

/// So many points of a wheel that turns smoothly are a notch.
const NOTCH: f32 = 50.0;

/// How large the pictures are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Zoom {
    /// So that all of them are seen, and none larger than it is.
    #[default]
    Fit,
    /// So many pixels of the window to one of the story's.
    Times(f32),
}

impl Zoom {
    const ALL: [Zoom; 4] = [
        Zoom::Fit,
        Zoom::Times(0.5),
        Zoom::Times(1.0),
        Zoom::Times(2.0),
    ];

    fn words(self) -> String {
        match self {
            Zoom::Fit => "Fit".to_owned(),
            Zoom::Times(times) => format!("{:.0}%", times * 100.0),
        }
    }
}

/// What the panel itself remembers.
#[derive(Default)]
pub struct Panel {
    pub zoom: Zoom,
    /// Only the stories with this in their names are listed.
    pub filter: String,
    /// The picture that was clicked, which the keyboard and the wheel go to.
    held: Option<u64>,
    /// The mouse's buttons that went down in a picture and are still held.
    down: Option<(u64, Vec<MouseButton>)>,
    /// Where the pointer last was in which picture.
    pointer: Option<(u64, [f32; 2])>,
    /// A size that is being written.
    size: String,
}

impl Panel {
    /// The list on the left, the controls on the right, what was written below, and the
    /// pictures between.
    pub fn show(&mut self, ui: &mut Ui, stories: &mut Stories) {
        egui::Panel::left("stories")
            .default_size(210.0)
            .size_range(130.0..=480.0)
            .show(ui, |ui| self.list(ui, stories));
        if !stories.controls.is_empty() || stories.summary.is_some() {
            egui::Panel::right("controls")
                .default_size(270.0)
                .size_range(180.0..=560.0)
                .show(ui, |ui| controls(ui, stories));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            self.bar(ui, stories);
            ui.separator();
            if stories.lines().next().is_some() {
                egui::Panel::bottom("written")
                    .default_size(110.0)
                    .size_range(50.0..=600.0)
                    .resizable(true)
                    .show(ui, |ui| written(ui, stories));
            }
            self.pictures(ui, stories);
        });
    }

    /// Every story, by storybook and folder.
    pub fn list(&mut self, ui: &mut Ui, stories: &mut Stories) {
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Find a story")
                .desired_width(f32::INFINITY),
        );
        let Some(listing) = &stories.listing else {
            if stories.trouble.is_none() {
                ui.weak("Looking for stories...");
            }
            return;
        };
        let wanted = self.filter.to_lowercase();
        let fits = |story: &&Found| {
            let path = story.path.iter().chain([&story.name]);
            path.into_iter()
                .any(|name| name.to_lowercase().contains(&wanted))
        };
        let mut chosen = None;
        let now = stories.chosen().map(|story| story.key.as_str());
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (at, book) in listing.books.iter().enumerate() {
                let all: Vec<&Found> = book.stories.iter().filter(fits).collect();
                if all.is_empty() && !wanted.is_empty() {
                    continue;
                }
                ui.add_space(6.0);
                ui.label(RichText::new(&book.name).strong());
                if let Some(wrong) = &book.wrong {
                    ui.colored_label(ui.visuals().error_fg_color, wrong);
                } else if all.is_empty() {
                    ui.weak("No stories");
                }
                ui.push_id(at, |ui| folder(ui, &all, 0, now, &mut chosen));
            }
            let all: Vec<&Found> = listing.others.iter().filter(fits).collect();
            if !all.is_empty() {
                ui.add_space(6.0);
                if !listing.books.is_empty() {
                    ui.label(RichText::new("In no storybook").strong());
                }
                ui.push_id("others", |ui| folder(ui, &all, 0, now, &mut chosen));
            }
            if listing.stories().is_empty() {
                ui.add_space(6.0);
                ui.weak("There are no stories. One is a module whose name ends in `.story`.");
            }
        });
        if let Some(story) = chosen {
            stories.choose(story, Vec::new());
        }
    }

    /// The sizes, how large they are shown, what is behind them, and loading again.
    pub fn bar(&mut self, ui: &mut Ui, stories: &mut Stories) {
        ui.horizontal(|ui| {
            self.sizes(ui, stories);
            egui::ComboBox::from_id_salt("zoom")
                .width(64.0)
                .selected_text(self.zoom.words())
                .show_ui(ui, |ui| {
                    for zoom in Zoom::ALL {
                        ui.selectable_value(&mut self.zoom, zoom, zoom.words());
                    }
                })
                .response
                .on_hover_text("How large the story is shown");
            let other = format!("{:?}", stories.backdrop.other());
            if ui
                .button(other)
                .on_hover_text("What is behind the story")
                .clicked()
            {
                stories.backdrop = stories.backdrop.other();
            }
            if ui
                .button("Reload")
                .on_hover_text("Load the story again, with its controls as they are. A saved file does that by itself")
                .clicked()
            {
                stories.reload();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let Some(story) = stories.chosen() else {
                    return;
                };
                let words = match stories.kind.is_empty() {
                    true => story.name.clone(),
                    false => format!("{} ({})", story.name, stories.kind),
                };
                ui.add(egui::Label::new(words).truncate())
                    .on_hover_text(&story.key);
            });
        });
    }

    fn sizes(&mut self, ui: &mut Ui, stories: &mut Stories) {
        let config = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let button = egui::containers::menu::MenuButton::new("Sizes").config(config);
        button.ui(ui, |ui| {
            let mut sizes: Vec<Size> = stories.panes.iter().map(|pane| pane.size.clone()).collect();
            let mut all = Size::all();
            let more = sizes.iter().filter(|size| !all.contains(size)).cloned();
            all.extend(more.collect::<Vec<Size>>());
            let mut other = false;
            for size in all {
                let mut on = sizes.contains(&size);
                if ui.checkbox(&mut on, size.words()).changed() {
                    other = true;
                    match on {
                        true => sizes.push(size),
                        false => sizes.retain(|known| *known != size),
                    }
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut self.size)
                    .hint_text("1024x768")
                    .desired_width(90.0);
                let written = ui.add(field);
                let entered =
                    written.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if ui.button("Add").clicked() || entered {
                    if let Some(size) = Size::read(&self.size) {
                        self.size.clear();
                        if !sizes.contains(&size) {
                            sizes.push(size);
                            other = true;
                        }
                    }
                }
            });
            if other {
                stories.set_sizes(sizes);
            }
        });
    }

    /// The story at each of its sizes.
    pub fn pictures(&mut self, ui: &mut Ui, stories: &mut Stories) {
        if let Some(why) = &stories.trouble {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        if stories.chosen().is_none() {
            return;
        }
        let dense = ui.ctx().pixels_per_point();
        let room = ui.available_size();
        let sizes: Vec<Vec2> = stories
            .panes
            .iter()
            .map(|pane| Vec2::from(pane.size.pixels.map(|side| side as f32 / dense)))
            .collect();
        let times = match self.zoom {
            Zoom::Times(times) => times,
            Zoom::Fit => fit(&sizes, room, dense),
        };
        // Once it is clicked, the wheel is the story's and not the list's around it.
        ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            let (places, whole) = flow(&sizes, times, room.x);
            let (around, _) =
                ui.allocate_exact_size(whole.max(ui.available_size()), Sense::hover());
            for (pane, place) in stories.panes.iter_mut().zip(places) {
                pane.show_at(times);
                let place = place.translate(around.min.to_vec2());
                self.pane(ui, pane, place);
            }
        });
    }

    fn pane(&mut self, ui: &mut Ui, pane: &mut Pane, place: Rect) {
        let heading = Rect::from_min_size(place.min, Vec2::new(place.width(), HEADING));
        // A picture's pixels are the window's own.
        let dense = ui.ctx().pixels_per_point();
        let corner = (Pos2::new(place.min.x, heading.max.y) * dense).round() / dense;
        let size = Vec2::new(place.width(), place.height() - HEADING);
        let at = Rect::from_min_size(corner, size);
        let words = pane.size.words();
        let painter = ui.painter().with_clip_rect(ui.clip_rect());
        painter
            .with_clip_rect(heading.intersect(ui.clip_rect()))
            .text(
                heading.left_center(),
                Align2::LEFT_CENTER,
                &words,
                TextStyle::Body.resolve(ui.style()),
                ui.visuals().weak_text_color(),
            );
        let response = ui.interact(
            at,
            ui.scope_id().with(("picture", pane.id())),
            Sense::click_and_drag(),
        );
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Canvas, true, &words));
        if pane.has_picture() {
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(TextureId::User(pane.id()), at, whole, Color32::WHITE);
        }
        let held = response.has_focus();
        let edge = match held {
            true => ui.visuals().selection.stroke,
            false => ui.visuals().widgets.noninteractive.bg_stroke,
        };
        painter.rect_stroke(at, 0.0, Stroke::new(1.0, edge.color), StrokeKind::Outside);
        match &pane.stands {
            Stands::Wrong(why) => {
                // Over the last picture, which is of what there was before.
                painter.rect_filled(at, 0.0, ui.visuals().extreme_bg_color.gamma_multiply(0.9));
                let galley = painter.layout(
                    why.clone(),
                    FontId::monospace(12.0),
                    ui.visuals().error_fg_color,
                    (at.width() - 16.0).max(40.0),
                );
                let inside = painter.with_clip_rect(at.intersect(ui.clip_rect()));
                inside.galley(at.min + Vec2::splat(8.0), galley, Color32::WHITE);
            }
            Stands::Loading if !pane.has_picture() => {
                let words = "Loading...";
                let colour = ui.visuals().weak_text_color();
                let font = TextStyle::Body.resolve(ui.style());
                painter.text(at.center(), Align2::CENTER_CENTER, words, font, colour);
            }
            _ => {}
        }
        self.hear(ui, pane, &response, at);
    }

    /// Hands a story what was done in its picture.
    fn hear(&mut self, ui: &Ui, pane: &Pane, response: &Response, at: Rect) {
        let id = pane.id();
        let times = pane.size.pixels[0] as f32 / at.width();
        let inside = |pos: Pos2| ((pos - at.min) * times).into();
        let is_held = self.holds(ui, pane, response);
        let over = response.contains_pointer();
        for event in ui.input(|input| input.events.clone()) {
            let has_down = self.down.as_ref().is_some_and(|(of, _)| *of == id);
            let was_over = self.pointer.is_some_and(|(of, _)| of == id);
            match event {
                Event::PointerMoved(pos) if has_down || over => self.point(pane, inside(pos)),
                // Once more as it leaves, so that what it was over hears of it.
                Event::PointerMoved(pos) if was_over => {
                    self.point(pane, inside(pos));
                    self.pointer = None;
                }
                Event::PointerGone if was_over && !has_down => {
                    self.point(pane, [-1.0, -1.0]);
                    self.pointer = None;
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    let Some(button) = keys::button(button) else {
                        continue;
                    };
                    if pressed && over && at.contains(pos) {
                        response.request_focus();
                        self.point(pane, inside(pos));
                        let down = self.down.get_or_insert_with(|| (id, Vec::new()));
                        if down.0 == id && !down.1.contains(&button) {
                            down.1.push(button);
                            pane.hear(InputEvent::MouseButtonDown(button));
                        }
                    } else if !pressed {
                        self.lift(pane, button, inside(pos));
                    }
                }
                Event::MouseWheel { unit, delta, .. } if is_held && over => {
                    let notches = match unit {
                        MouseWheelUnit::Point => delta.y / NOTCH,
                        MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                    };
                    pane.hear(InputEvent::MouseWheel(notches));
                }
                event if is_held => typed(ui, pane, event),
                _ => {}
            }
        }
        if is_held && over {
            ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
        }
    }

    /// Whether the keyboard is a picture's, which hears as it comes and goes.
    fn holds(&mut self, ui: &Ui, pane: &Pane, response: &Response) -> bool {
        let is_held = response.has_focus();
        let was_held = self.held == Some(pane.id());
        if is_held {
            ui.memory_mut(|memory| {
                let all = EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    // The way out with no mouse.
                    escape: false,
                };
                memory.set_focus_lock_filter(response.id, all);
            });
        }
        if is_held != was_held {
            self.held = is_held.then_some(pane.id()).or(match was_held {
                true => None,
                false => self.held,
            });
            pane.hear(match is_held {
                true => InputEvent::FocusGained,
                false => InputEvent::FocusLost,
            });
        }
        let runtime = pane.runtime().filter(|runtime| runtime.is_typing());
        if is_held && runtime.is_some() {
            ui.output_mut(|output| {
                output.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect: response.rect,
                    cursor_rect: response.rect,
                    should_interrupt_composition: false,
                });
            });
        }
        is_held
    }

    fn point(&mut self, pane: &Pane, to: [f32; 2]) {
        let from = self.pointer.filter(|(of, _)| *of == pane.id());
        let from = from.map_or(to, |(_, from)| from);
        self.pointer = Some((pane.id(), to));
        pane.hear(InputEvent::MouseMove {
            position: to,
            delta: [to[0] - from[0], to[1] - from[1]],
        });
    }

    fn lift(&mut self, pane: &Pane, button: MouseButton, to: [f32; 2]) {
        let Some((_, down)) = self.down.as_mut().filter(|(of, _)| *of == pane.id()) else {
            return;
        };
        let Some(at) = down.iter().position(|held| *held == button) else {
            return;
        };
        down.remove(at);
        if down.is_empty() {
            self.down = None;
        }
        self.point(pane, to);
        pane.hear(InputEvent::MouseButtonUp(button));
    }
}

/// Hands a story what was typed.
fn typed(ui: &Ui, pane: &Pane, event: Event) {
    let Some(runtime) = pane.runtime() else {
        return;
    };
    let edit = |edit: Edit| placewright_view::edit(runtime, false, edit);
    match event {
        Event::Key {
            key,
            physical_key,
            pressed,
            ..
        } => {
            if let Some(key) = keys::key(physical_key.unwrap_or(key)) {
                pane.hear(match pressed {
                    true => InputEvent::KeyDown(key),
                    false => InputEvent::KeyUp(key),
                });
            }
        }
        Event::Text(text) => {
            for letter in text.chars() {
                pane.hear(InputEvent::Text(letter));
            }
        }
        Event::Paste(text) => edit(Edit::Paste(text)),
        Event::Copy | Event::Cut => {
            let selected = runtime.gui().selected().filter(|text| !text.is_empty());
            if let Some(text) = selected {
                ui.ctx().copy_text(text);
                if event == Event::Cut {
                    edit(Edit::Cut);
                }
            }
        }
        Event::Ime(ImeEvent::Commit(text)) => edit(Edit::Commit(text)),
        Event::Ime(ImeEvent::Preedit {
            text,
            active_range_chars,
        }) => {
            let bytes = |at: usize| {
                let mut letters = text.char_indices().map(|(at, _)| at);
                letters.nth(at).unwrap_or(text.len())
            };
            let clause = active_range_chars.map(|part| (bytes(part.start), bytes(part.end)));
            edit(Edit::Compose { clause, text });
        }
        _ => {}
    }
}

/// Where each picture is when so many of the window's pixels are one of it, from left to
/// right and then below, and how much room they take.
fn flow(sizes: &[Vec2], times: f32, wide: f32) -> (Vec<Rect>, Vec2) {
    let (mut at, mut tall, mut whole) = (Pos2::ZERO, 0.0_f32, Vec2::ZERO);
    let mut places = Vec::new();
    for size in sizes {
        let size = *size * times + Vec2::new(0.0, HEADING);
        if at.x > 0.0 && at.x + size.x > wide {
            at = Pos2::new(0.0, at.y + tall + GAP);
            tall = 0.0;
        }
        let place = Rect::from_min_size(at + Vec2::splat(1.0), size);
        places.push(place);
        whole = whole.max(place.max.to_vec2() + Vec2::splat(1.0));
        at.x += size.x + GAP;
        tall = tall.max(size.y);
    }
    (places, whole)
}

/// The most that lets all of them be seen, and no more than their own size.
fn fit(sizes: &[Vec2], room: Vec2, dense: f32) -> f32 {
    let (mut fits, mut too_large) = (0.05_f32, dense.max(1.0));
    let all_seen = |times: f32| {
        let (_, whole) = flow(sizes, times, room.x);
        whole.x <= room.x && whole.y <= room.y
    };
    if all_seen(too_large) {
        return too_large;
    }
    for _ in 0..12 {
        let times = (fits + too_large) / 2.0;
        match all_seen(times) {
            true => fits = times,
            false => too_large = times,
        }
    }
    fits
}

/// The stories under a folder, in the order of their paths.
fn folder(
    ui: &mut Ui,
    stories: &[&Found],
    deep: usize,
    now: Option<&str>,
    chosen: &mut Option<Found>,
) {
    let mut at = 0;
    while let Some(story) = stories.get(at) {
        let Some(name) = story.path.get(deep) else {
            let is_chosen = now == Some(story.key.as_str());
            let row = ui.selectable_label(is_chosen, story.name.as_str());
            if row.on_hover_text(&story.key).clicked() && !is_chosen {
                *chosen = Some((*story).clone());
            }
            at += 1;
            continue;
        };
        let inside = stories[at..]
            .iter()
            .take_while(|story| story.path.get(deep) == Some(name))
            .count();
        egui::CollapsingHeader::new(name)
            .id_salt((name, at))
            .default_open(true)
            .show(ui, |ui| {
                folder(ui, &stories[at..at + inside], deep + 1, now, chosen);
            });
        at += inside;
    }
}

/// What the chosen story may be set to.
pub fn controls(ui: &mut Ui, stories: &mut Stories) {
    ui.add_space(4.0);
    if let Some(summary) = &stories.summary {
        ui.label(summary);
        ui.separator();
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        settings(ui, &mut stories.controls);
        if stories.controls.iter().any(Control::is_changed) {
            ui.add_space(8.0);
            if ui.button("Reset all").clicked() {
                stories.controls.iter_mut().for_each(Control::reset);
            }
        }
    });
}

fn settings(ui: &mut Ui, controls: &mut [Control]) {
    for (at, control) in controls.iter_mut().enumerate() {
        ui.push_id(at, |ui| {
            if let Kind::Group(inner) = &mut control.kind {
                egui::CollapsingHeader::new(&control.name)
                    .default_open(true)
                    .show(ui, |ui| settings(ui, inner));
                return;
            }
            ui.add_space(4.0);
            let is_changed = control.is_changed();
            let name = ui
                .horizontal(|ui| {
                    let name = ui.label(&control.name);
                    if is_changed && ui.small_button("Reset").clicked() {
                        control.reset();
                    }
                    name
                })
                .inner;
            setting(ui, &mut control.kind, &name);
        });
    }
}

fn setting(ui: &mut Ui, kind: &mut Kind, name: &Response) {
    match kind {
        Kind::Text(text) => {
            let field = egui::TextEdit::singleline(text).desired_width(f32::INFINITY);
            ui.add(field).labelled_by(name.id);
        }
        Kind::Number {
            value,
            min,
            max,
            step,
            slides,
        } => {
            let range = min.unwrap_or(f64::NEG_INFINITY)..=max.unwrap_or(f64::INFINITY);
            if *slides {
                ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
                let slider =
                    egui::Slider::new(value, range).custom_formatter(|number, _| short(number));
                let slider = match step {
                    Some(step) => slider.step_by(*step),
                    None => slider,
                };
                ui.add(slider).labelled_by(name.id);
            } else {
                let before = *value;
                let field = egui::DragValue::new(value)
                    .range(range.clone())
                    .custom_formatter(|number, _| short(number))
                    .speed(step.unwrap_or(0.1).max(0.01));
                ui.add(field).labelled_by(name.id);
                if let Some(step) = step.filter(|_| *value != before) {
                    let from = if range.start().is_finite() {
                        *range.start()
                    } else {
                        0.0
                    };
                    let stepped = ((*value - from) / step).round() * step + from;
                    *value = stepped.clamp(*range.start(), *range.end());
                }
            }
        }
        Kind::Flag(flag) => {
            ui.checkbox(flag, if *flag { "true" } else { "false" })
                .labelled_by(name.id);
        }
        Kind::Colour(colour) => {
            tint(ui, colour).labelled_by(name.id);
        }
        Kind::Clear(colour, clear) => {
            ui.horizontal(|ui| {
                tint(ui, colour).labelled_by(name.id);
                ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(40.0);
                let slider =
                    egui::Slider::new(clear, 0.0..=1.0).custom_formatter(|number, _| short(number));
                ui.add(slider).on_hover_text("Transparency");
            });
        }
        Kind::Choice { options, at } => {
            let now = at.and_then(|at| options.get(at)).map_or("", String::as_str);
            let list = egui::ComboBox::from_id_salt("choice")
                .width(ui.available_width() - 8.0)
                .selected_text(now)
                .show_ui(ui, |ui| {
                    for (place, option) in options.iter().enumerate() {
                        ui.selectable_value(at, Some(place), option);
                    }
                });
            list.response.labelled_by(name.id);
        }
        Kind::Object { class, path } => {
            let hint = format!("The full name of a {class}");
            let field = egui::TextEdit::singleline(path)
                .hint_text(hint)
                .desired_width(f32::INFINITY);
            ui.add(field).labelled_by(name.id);
        }
        Kind::Group(_) => {}
    }
}

/// A number with no more behind its point than it needs.
fn short(number: f64) -> String {
    ((number * 1e4).round() / 1e4).to_string()
}

/// A colour's button. It changes only what was chosen, as the button has 256 steps.
fn tint(ui: &mut Ui, colour: &mut [f32; 3]) -> Response {
    let before = colour.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    let mut now = before;
    let response = ui.color_edit_button_srgb(&mut now);
    if now != before {
        *colour = now.map(|part| f32::from(part) / 255.0);
    }
    response
}

/// What the story wrote.
pub fn written(ui: &mut Ui, stories: &mut Stories) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Output").strong());
        if ui.small_button("Clear").clicked() {
            stories.clear_lines();
        }
    });
    let show = ScrollArea::vertical()
        .auto_shrink(false)
        .stick_to_bottom(true);
    show.show(ui, |ui| {
        for line in stories.lines() {
            let colour = match line.level {
                OutputLevel::Error => ui.visuals().error_fg_color,
                OutputLevel::Warn => ui.visuals().warn_fg_color,
                _ => ui.visuals().text_color(),
            };
            let text = RichText::new(&line.text).monospace().color(colour);
            ui.add(egui::Label::new(text).wrap());
        }
    });
}
