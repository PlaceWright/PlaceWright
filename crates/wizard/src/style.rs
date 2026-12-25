//! The wizard's look, in one place: colours for light and dark, spacing, titles,
//! cards and buttons. No screen calls a styling library; each calls these.
//!
//! It is drawn with `modern-egui`'s theme and widgets, with the accent taken from
//! the PlaceWright logo. That crate is young and follows one `egui` version, so it is
//! used here alone: to drop it, only this module changes.

use eframe::egui::{self, Color32, Response, RichText, Ui};
use modern_egui::theme::{self, Palette, UiButtons, UiMetrics, UiPanels, UiText};

/// The logo's blue, the accent of the light theme.
const LOGO_BLUE: Color32 = Color32::from_rgb(0x00, 0x32, 0xef);
/// A lighter blue for the dark theme, where the logo's is too dark to read.
const LIGHT_BLUE: Color32 = Color32::from_rgb(0x4d, 0x74, 0xff);

/// Puts the look on a context, light and dark, following the system's choice.
pub fn apply(ctx: &egui::Context) {
    let mut dark = Palette::dark();
    dark.accent = LIGHT_BLUE;
    dark.accent_hover = Color32::from_rgb(0x70, 0x90, 0xff);
    dark.accent_active = Color32::from_rgb(0x2f, 0x5b, 0xff);
    let mut light = Palette::light();
    light.accent = LOGO_BLUE;
    light.accent_hover = Color32::from_rgb(0x00, 0x28, 0xc0);
    light.accent_active = Color32::from_rgb(0x00, 0x1e, 0x90);
    theme::apply_with(ctx, dark, light);
    // A debug build marks in orange each box whose edge is between pixels, and
    // `modern-egui`'s spacing is in fractions of a point.
    // The field is only there in a debug build.
    #[cfg(debug_assertions)]
    ctx.all_styles_mut(|style| style.debug.show_unaligned = false);
}

/// The window's name, top left.
pub fn app_title(ui: &mut Ui, text: &str) -> Response {
    ui.section_title(text)
}

/// A page's title.
pub fn page_title(ui: &mut Ui, text: &str) -> Response {
    ui.page_title(text)
}

/// A card's title.
pub fn card_title(ui: &mut Ui, text: &str) -> Response {
    ui.card_title(text)
}

/// Text that explains, quieter than the rest.
pub fn muted(ui: &mut Ui, text: &str) -> Response {
    ui.muted_label(text)
}

/// Text that says something went wrong.
pub fn error_text(ui: &mut Ui, text: &str) -> Response {
    let colour = Palette::of(ui.ctx()).danger;
    ui.label(RichText::new(text).color(colour))
}

/// Text that says something was done.
pub fn done_text(ui: &mut Ui, text: &str) -> Response {
    let colour = Palette::of(ui.ctx()).success;
    ui.label(RichText::new(text).color(colour))
}

/// A number and what it counts, side by side with others; `good` colours the number
/// as done or as wrong.
pub fn stat(ui: &mut Ui, count: usize, what: &str, good: Option<bool>) {
    let palette = Palette::of(ui.ctx());
    let mut number = RichText::new(count.to_string()).size(22.0).strong();
    match good {
        Some(true) => number = number.color(palette.success),
        Some(false) => number = number.color(palette.danger),
        None => {}
    }
    ui.label(number);
    ui.muted_label(what);
    ui.add_space(18.0);
}

/// A card: a bordered box that holds one thing, as wide as the page.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.card(|ui| {
        ui.set_min_width(ui.available_width());
        add(ui)
    })
    .inner
}

/// Two cards side by side, each half the page wide. The second is made as tall as the
/// first, so the one that holds more goes first.
pub fn card_pair(ui: &mut Ui, first: impl FnOnce(&mut Ui), second: impl FnOnce(&mut Ui)) {
    ui.columns(2, |halves| {
        let height = card(&mut halves[0], |ui| {
            first(ui);
            ui.min_rect().height()
        });
        card(&mut halves[1], |ui| {
            ui.set_min_height(height);
            second(ui);
        });
    });
}

/// One setting on one line: its name, `name_width` wide so the settings of a card line
/// up, then what `add` draws, given the name to label it by, then a mark to point at.
/// `help` shows while the pointer is over the name or the mark.
pub fn setting(
    ui: &mut Ui,
    name: &str,
    name_width: f32,
    help: &str,
    add: impl FnOnce(&mut Ui, &Response),
) {
    ui.horizontal(|ui| {
        let left = ui.cursor().left();
        let label = ui.label(name).on_hover_text(help);
        ui.add_space((left + name_width - ui.cursor().left()).max(0.0));
        // What is as wide as it can be leaves room for the mark.
        let room = egui::vec2(ui.available_width() - 30.0, ui.available_height());
        let across = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(room, across, |ui| add(ui, &label));
        help_mark(ui, help);
    });
}

/// A small question mark on a grey disc that shows `help` while the pointer is over it,
/// and at once when it is clicked.
pub fn help_mark(ui: &mut Ui, help: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(18.0), egui::Sense::click());
    let palette = Palette::of(ui.ctx());
    let disc = if response.hovered() {
        palette.border_strong
    } else {
        palette.border
    };
    let painter = ui.painter();
    painter.circle_filled(rect.center(), 8.0, disc);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "?",
        egui::FontId::proportional(12.0),
        palette.text,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Help"));
    // A click shows it with no wait, until the pointer leaves the mark.
    let clicked = egui::Id::unique("help mark clicked");
    if response.clicked() {
        ui.data_mut(|data| data.insert_temp(clicked, response.id));
    }
    if ui.data(|data| data.get_temp::<egui::Id>(clicked)) != Some(response.id) {
        return response.on_hover_text(help);
    }
    if response.hovered() {
        // The same tooltip as the pointer brings, so it is as wide and in the same place.
        egui::Tooltip::for_widget(&response).show(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.label(help);
        });
    } else {
        ui.data_mut(|data| data.remove::<egui::Id>(clicked));
    }
    response
}

/// A button's words with the picture that goes with them, if they have one. The
/// pictures are in `egui`'s own fonts.
fn with_icon(text: &str) -> String {
    let icon = match text {
        "Back" => "\u{2b05}",
        "Next" => return format!("{text}  \u{27a1}"),
        "Save" | "Save as..." => "\u{1f4be}",
        "Build" | "Building..." => "\u{1f528}",
        "New project" | "Add another key" | "Add the ids" | "Add place files..." => "\u{2795}",
        "Remove" | "Clear the cache" => "\u{1f5d1}",
        "Choose icon..." => "\u{1f5bc}",
        "Attach a file..." => "\u{1f4ce}",
        _ if text.starts_with("Download") => "\u{2b07}",
        _ if text.starts_with("Retry") => "\u{1f504}",
        "Look again" | "Replace" => "\u{1f504}",
        "Stop" | "Cancel" => "\u{2716}",
        _ if text.starts_with("Open") || text.starts_with("Change") => "\u{1f4c2}",
        _ if text.starts_with("Take ") => "\u{1f5d1}",
        _ if text.starts_with("Use ") => "\u{2714}",
        _ => return text.to_owned(),
    };
    format!("{icon}  {text}")
}

/// The button that saves the project: in a quiet green, so it is told from the buttons
/// that move between steps.
pub fn save_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let green = Palette::of(ui.ctx()).success;
    ui.add_enabled_ui(enabled, |ui| {
        let visuals = &mut ui.style_mut().visuals.widgets;
        for state in [
            &mut visuals.inactive,
            &mut visuals.hovered,
            &mut visuals.active,
        ] {
            state.bg_stroke.color = green.gamma_multiply(0.7);
            state.fg_stroke.color = green;
        }
        ui.secondary_button(with_icon(text))
    })
    .inner
}

/// The button that goes on: one a page.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| ui.primary_button(with_icon(text)))
        .inner
}

/// Any other button.
pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| ui.secondary_button(with_icon(text)))
        .inner
}

/// A row's own action. It is drawn as any other button: with no outline it read as text.
pub fn ghost_button(ui: &mut Ui, text: &str) -> Response {
    ui.secondary_button(with_icon(text))
}

/// A part of a page that opens when its title is clicked.
pub fn fold(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(title).show(ui, add);
}

/// A step's tab: the step shown is marked, one that cannot be reached yet is off.
pub fn step_tab(ui: &mut Ui, text: &str, selected: bool, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::selectable(selected, text))
}

/// Space between things that belong together.
pub fn space_group(ui: &mut Ui) {
    ui.space_group();
}

/// Space between parts of a page.
pub fn space_section(ui: &mut Ui) {
    ui.space_section();
}
