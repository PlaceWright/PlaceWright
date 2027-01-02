//! The wizard's look, in one place: colours for light and dark, spacing, titles,
//! cards and buttons. No screen calls a styling library; each calls these.
//!
//! It is drawn with `modern-egui`'s theme and widgets, with the accent taken from
//! the PlaceWright logo. That crate is young and follows one `egui` version, so it is
//! used here alone: to drop it, only this module changes.

use eframe::egui::{self, Color32, Response, RichText, Ui};
use modern_egui::theme::{self, Palette, UiButtons, UiMetrics, UiPanels};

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
    fonts(ctx);
    // A debug build marks in orange each box whose edge is between pixels, and
    // `modern-egui`'s spacing is in fractions of a point.
    // The field is only there in a debug build.
    #[cfg(debug_assertions)]
    ctx.all_styles_mut(|style| style.debug.show_unaligned = false);
}

/// The families of the heavier letters. `egui` has no weights: its `strong` is a colour.
const SEMIBOLD: &str = "semibold";
const BOLD: &str = "bold";

fn weight(name: &str) -> egui::FontFamily {
    egui::FontFamily::Name(name.into())
}

/// The wizard's letters, the documentation site's too: Wix Madefor Text in three weights,
/// and Roboto Mono for code. `egui`'s own fonts stand behind them, for the pictures.
fn fonts(ctx: &egui::Context) {
    use egui::{FontData, FontFamily, FontId, TextStyle};
    let wix: &[u8] = include_bytes!("../../../assets/fonts/WixMadeforText.ttf");
    let mono: &[u8] = include_bytes!("../../../assets/fonts/RobotoMono.ttf");
    let mut all = egui::FontDefinitions::default();
    let rest = all.families[&FontFamily::Proportional].clone();
    let faces = [
        ("wix-400", wix, 400.0, FontFamily::Proportional),
        ("wix-600", wix, 600.0, weight(SEMIBOLD)),
        ("wix-700", wix, 700.0, weight(BOLD)),
        ("mono-400", mono, 400.0, FontFamily::Monospace),
    ];
    for (name, bytes, wght, family) in faces {
        let tweak = egui::FontTweak {
            coords: egui::epaint::text::VariationCoords::new([(b"wght", wght)]),
            ..Default::default()
        };
        let data = FontData::from_static(bytes).tweak(tweak);
        all.font_data.insert(name.to_owned(), data.into());
        let mut chain = vec![name.to_owned()];
        chain.extend(rest.iter().cloned());
        all.families.insert(family, chain);
    }
    ctx.set_fonts(all);
    ctx.all_styles_mut(|style| {
        for (kind, size) in [
            (TextStyle::Body, 15.0),
            (TextStyle::Button, 15.0),
            (TextStyle::Small, 13.0),
        ] {
            style.text_styles.insert(kind, FontId::proportional(size));
        }
        let mono = FontId::monospace(13.5);
        style.text_styles.insert(TextStyle::Monospace, mono);
    });
}

/// A title, in letters of its own size and weight.
fn title(ui: &mut Ui, text: &str, size: f32, family: &str) -> Response {
    let colour = Palette::of(ui.ctx()).text_strong;
    let font = egui::FontId::new(size, weight(family));
    ui.label(RichText::new(text).font(font).color(colour))
}

/// The window's name, top left.
pub fn app_title(ui: &mut Ui, text: &str) -> Response {
    title(ui, text, 18.0, BOLD)
}

/// A page's title.
pub fn page_title(ui: &mut Ui, text: &str) -> Response {
    title(ui, text, 24.0, BOLD)
}

/// A card's title.
pub fn card_title(ui: &mut Ui, text: &str) -> Response {
    title(ui, text, 17.0, SEMIBOLD)
}

/// Text that explains, quieter than the rest.
pub fn muted(ui: &mut Ui, text: &str) -> Response {
    if !text.contains('`') {
        let colour = Palette::of(ui.ctx()).text_muted;
        return ui.label(RichText::new(text).size(13.0).color(colour));
    }
    let colour = Palette::of(ui.ctx()).text_muted;
    let text = with_code(ui, text, colour);
    ui.label(text)
}

/// The same on one line, whole in its hover text where it has no room.
pub fn muted_line(ui: &mut Ui, text: &str) -> Response {
    let colour = Palette::of(ui.ctx()).text_muted;
    let line = egui::Label::new(with_code(ui, text, colour)).truncate();
    ui.add(line).on_hover_text(text)
}

/// Plain text.
pub fn text(ui: &mut Ui, text: &str) -> Response {
    let text = with_code(ui, text, Palette::of(ui.ctx()).text);
    ui.label(text)
}

/// Text in which what is between backticks is code: something to be found or copied
/// exactly, in the letters of a typewriter on a tinted ground with round corners.
fn with_code(ui: &Ui, text: &str, colour: Color32) -> egui::WidgetText {
    if !text.contains('`') {
        return RichText::new(text).color(colour).into();
    }
    let palette = Palette::of(ui.ctx());
    let mut job = egui::text::LayoutJob::default();
    // Room for the grounds of two lines, one over the other.
    let line = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    for (at, part) in text.split('`').enumerate() {
        let is_code = at % 2 == 1;
        let style = match is_code {
            true => egui::TextStyle::Monospace,
            false => egui::TextStyle::Body,
        };
        let mut format = egui::TextFormat::simple(style.resolve(ui.style()), colour);
        format.line_height = Some(line.round());
        format.valign = egui::Align::Center;
        if is_code {
            format.background = palette.border;
            format.expand_bg = 0.0;
            format.background_margin = egui::Margin::symmetric(5, 2);
            format.background_corner_radius = egui::CornerRadius::same(4);
        }
        job.append(part, 0.0, format);
    }
    job.into()
}

/// Shows text while the pointer is over something.
pub fn hover(response: Response, help: &str) -> Response {
    response.on_hover_ui(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        text(ui, help);
    })
}

/// A bar that fills as work is done, with what it says beside it: text drawn on the bar
/// is cut off where the filled part ends.
pub fn progress(ui: &mut Ui, done: usize, of: usize, text: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::ProgressBar::new(done as f32 / of.max(1) as f32).desired_width(280.0));
        ui.label(text);
    });
}

/// A thin bar as wide as the page that fills as work is done. With `None`, for work whose
/// length is not known, a part of it runs from end to end instead.
pub fn wide_progress(ui: &mut Ui, done: Option<f32>) {
    let size = egui::vec2(ui.available_width(), 10.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let palette = Palette::of(ui.ctx());
    let (from, to) = match done {
        Some(done) => (0.0, done.clamp(0.0, 1.0)),
        None => {
            // Across in two seconds, coming in at one end and going out at the other.
            let part = 0.3;
            let time = ui.input(|input| input.time);
            let at = (time / 2.0).fract() as f32 * (1.0 + part);
            ((at - part).max(0.0), at.min(1.0))
        }
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 5.0, palette.border);
    let filled = egui::Rect::from_min_max(
        egui::pos2(rect.left() + from * rect.width(), rect.top()),
        egui::pos2(rect.left() + to * rect.width(), rect.bottom()),
    );
    painter.rect_filled(filled, 5.0, palette.accent);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Progress");
        info.value = done.map(|done| f64::from(done * 100.0).floor());
        info
    });
}

/// The stages of something long, in a row: those before the one numbered `at` are ticked,
/// it is marked, and those after it are quiet.
pub fn stages(ui: &mut Ui, names: &[&str], at: usize) {
    let palette = Palette::of(ui.ctx());
    ui.horizontal(|ui| {
        // At the page's right end what is drawn first stands last.
        let mut order: Vec<usize> = (0..names.len()).collect();
        if ui.layout().prefer_right_to_left() {
            order.reverse();
        }
        for (drawn, &n) in order.iter().enumerate() {
            let name = names[n];
            if drawn > 0 {
                ui.label(RichText::new("\u{2014}").color(palette.border_strong));
            }
            let (text, colour) = match n.cmp(&at) {
                std::cmp::Ordering::Less => (format!("\u{2714} {name}"), palette.success),
                std::cmp::Ordering::Equal => (format!("{}. {name}", n + 1), palette.text_strong),
                std::cmp::Ordering::Greater => (format!("{}. {name}", n + 1), palette.text_muted),
            };
            let text = RichText::new(text).color(colour);
            ui.label(if n == at {
                text.family(weight(SEMIBOLD))
            } else {
                text
            });
        }
    });
}

/// How something ended, which its colour and mark show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Not begun, or neither good nor bad.
    Plain,
    Done,
    Partly,
    Failed,
}

impl Tone {
    fn mark(self, ui: &Ui) -> (&'static str, Color32) {
        let palette = Palette::of(ui.ctx());
        match self {
            Tone::Plain => ("\u{2022}", palette.text_muted),
            Tone::Done => ("\u{2714}", palette.success),
            Tone::Partly => ("\u{26a0}", palette.warning),
            Tone::Failed => ("\u{2716}", palette.danger),
        }
    }
}

/// A card's title that says how something ended.
pub fn headline(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    let (mark, colour) = tone.mark(ui);
    ui.label(RichText::new(mark).size(18.0).color(colour));
    ui.label(
        RichText::new(text)
            .size(18.0)
            .family(weight(SEMIBOLD))
            .color(colour),
    )
}

/// Two things on one line, one at each end; the second is drawn first and keeps its room.
pub fn ends(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), left);
        });
    });
}

/// Text on one line, cut short where it has no room, whole in its hover text.
pub fn one_line(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Label::new(text).truncate())
        .on_hover_text(text)
}

/// A folder's path on one line, whole in its hover text. Where it has no room its start is
/// cut, as its end says more.
pub fn path_line(ui: &mut Ui, path: &std::path::Path) -> Response {
    let whole = path.display().to_string();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let fits = |ui: &Ui, text: &str| {
        let text = text.to_owned();
        let galley = ui
            .painter()
            .layout_no_wrap(text, font.clone(), Color32::WHITE);
        galley.size().x <= ui.available_width()
    };
    let mut shown = whole.clone();
    let mut rest = whole.as_str();
    while !fits(ui, &shown) {
        let Some(at) = rest
            .char_indices()
            .skip(1)
            .find(|(_, c)| "/\\".contains(*c))
        else {
            break;
        };
        rest = &rest[at.0..];
        shown = format!("\u{2026}{rest}");
    }
    ui.add(egui::Label::new(shown).truncate())
        .on_hover_text(whole)
}

/// A part of the page of this height that scrolls by itself.
pub fn scroll_box(ui: &mut Ui, name: &str, height: f32, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical()
        .id_salt(name)
        .auto_shrink([false, false])
        .max_height(height)
        .min_scrolled_height(height)
        .show(ui, add);
}

/// A part of the page as tall as what it holds, up to this height, past which it scrolls.
pub fn scroll_past(ui: &mut Ui, name: &str, height: f32, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical()
        .id_salt(name)
        .auto_shrink([false, true])
        .max_height(height)
        .show(ui, add);
}

/// The lines of a log in a part of the page of this height, which follows the newest line
/// unless it is scrolled away from it. Only the lines in sight are drawn.
pub fn log(ui: &mut Ui, name: &str, height: f32, lines: &[String]) {
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::both()
            .id_salt(name)
            .auto_shrink([false, false])
            .max_height(height)
            .min_scrolled_height(height)
            .stick_to_bottom(true)
            .show_rows(ui, row, lines.len(), |ui, shown| {
                for line in &lines[shown] {
                    let text = RichText::new(line).monospace();
                    ui.add(egui::Label::new(text).extend());
                }
            });
    });
}

/// A line of a report: a mark in the colour of how it went, then what it is about, and
/// what is said of it, quieter, on the same lines.
pub fn report_line(ui: &mut Ui, tone: Tone, subject: &str, about: &str) {
    let palette = Palette::of(ui.ctx());
    let (mark, colour) = tone.mark(ui);
    ui.scope(|ui| {
        // As tall as its words, and not as a button.
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(mark).color(colour));
            if !subject.is_empty() {
                ui.label(RichText::new(subject).color(palette.text_strong));
            }
            muted(ui, about);
        });
    });
}

/// Text that says something went wrong.
pub fn error_text(ui: &mut Ui, text: &str) -> Response {
    let colour = Palette::of(ui.ctx()).danger;
    let text = with_code(ui, text, colour);
    ui.label(text)
}

/// Text that says something was done.
pub fn done_text(ui: &mut Ui, text: &str) -> Response {
    let colour = Palette::of(ui.ctx()).success;
    let text = with_code(ui, text, colour);
    ui.label(text)
}

/// Text that says something may need looking at.
pub fn warning_text(ui: &mut Ui, text: &str) -> Response {
    let colour = Palette::of(ui.ctx()).warning;
    let text = with_code(ui, text, colour);
    ui.label(text)
}

/// A number and what it counts, side by side with others; `good` colours the number
/// as done or as wrong.
pub fn stat(ui: &mut Ui, count: usize, what: &str, good: Option<bool>) {
    let palette = Palette::of(ui.ctx());
    let mut number = RichText::new(count.to_string())
        .size(22.0)
        .family(weight(SEMIBOLD));
    match good {
        Some(true) => number = number.color(palette.success),
        Some(false) => number = number.color(palette.danger),
        None => {}
    }
    ui.label(number);
    muted(ui, what);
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

/// A box of its own inside a card, for one of several things that are alike: its title and
/// what tells it from the others stand on a band across its top.
pub fn part<R>(ui: &mut Ui, title: &str, about: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    const ROUND: u8 = 8;
    let palette = Palette::of(ui.ctx());
    let line = egui::Stroke::new(1.0, palette.border_strong);
    let frame = egui::Frame::new().stroke(line).corner_radius(ROUND);
    ui.add_space(6.0);
    let inner = frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let top = egui::CornerRadius {
            nw: ROUND,
            ne: ROUND,
            sw: 0,
            se: 0,
        };
        let band = egui::Frame::new()
            .fill(palette.accent.gamma_multiply(0.16))
            .corner_radius(top)
            .inner_margin(egui::Margin::symmetric(14, 9));
        band.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                card_title(ui, title);
                muted(ui, about);
            });
        });
        let held = egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 12));
        held.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = ui.ctx().global_style().spacing.item_spacing.y;
            add(ui)
        })
        .inner
    });
    ui.add_space(6.0);
    inner.inner
}

/// What a stage cannot go on without: marked out for as long as it is not given.
pub fn wanted<R>(ui: &mut Ui, is_wanted: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !is_wanted {
        return add(ui);
    }
    let accent = Palette::of(ui.ctx()).accent;
    let frame = egui::Frame::new()
        .fill(accent.gamma_multiply(0.1))
        .stroke(egui::Stroke::new(1.5, accent))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 12));
    frame
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The narrowest page that has room for two cards side by side.
const PAIR_WIDTH: f32 = 960.0;

/// Two cards side by side, each half the page wide, or one under the other where the page
/// is too narrow. Side by side the second is made as tall as the first, so the one that
/// holds more goes first.
pub fn card_pair(ui: &mut Ui, first: impl FnOnce(&mut Ui), second: impl FnOnce(&mut Ui)) {
    if ui.available_width() < PAIR_WIDTH {
        card(ui, first);
        space_group(ui);
        card(ui, second);
        return;
    }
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
        let label = hover(ui.label(name), help);
        ui.add_space((left + name_width - ui.cursor().left()).max(0.0));
        // What is as wide as it can be leaves room for the mark.
        let room = egui::vec2(ui.available_width() - 30.0, ui.available_height());
        let across = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(room, across, |ui| add(ui, &label));
        help_mark(ui, help);
    });
}

/// A value of ours for the developer to copy somewhere else: its name, `name_width` wide, a
/// button that copies it, and what it is.
pub fn copy_line(ui: &mut Ui, name: &str, name_width: f32, value: &str) {
    ui.horizontal(|ui| {
        let left = ui.cursor().left();
        ui.label(name);
        ui.add_space((left + name_width - ui.cursor().left()).max(0.0));
        copy_button(ui, name, value);
        text(ui, &format!("`{value}`"));
    });
}

/// A button that copies a value, and says to who hears it which.
pub fn copy_button(ui: &mut Ui, name: &str, value: &str) {
    let copy = ghost_button(ui, "Copy");
    copy.widget_info(|| {
        let says = format!("Copy {name}");
        egui::WidgetInfo::labeled(egui::Role::Button, true, says)
    });
    if copy.clicked() {
        ui.copy_text(value.to_owned());
    }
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
        egui::FontId::proportional(13.0),
        palette.text,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Help"));
    // A click shows it with no wait, until the pointer leaves the mark.
    let clicked = egui::Id::unique("help mark clicked");
    if response.clicked() {
        ui.data_mut(|data| data.insert_temp(clicked, response.id));
    }
    if ui.data(|data| data.get_temp::<egui::Id>(clicked)) != Some(response.id) {
        return hover(response, help);
    }
    if response.hovered() {
        // The same tooltip as the pointer brings, so it is as wide and in the same place.
        egui::Tooltip::for_widget(&response).show(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            text(ui, help);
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
        "New project" | "Add another key" | "Add the ids" | "Add places..." => "\u{2795}",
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

/// A button's words, with their picture, in heavier letters than what is round them.
fn button_text(text: &str) -> RichText {
    RichText::new(with_icon(text)).family(weight(SEMIBOLD))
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
        ui.secondary_button(button_text(text))
    })
    .inner
}

/// The button that goes on: one a page.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| ui.primary_button(button_text(text)))
        .inner
}

/// Any other button.
pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| ui.secondary_button(button_text(text)))
        .inner
}

/// A row's own action. It is drawn as any other button: with no outline it read as text.
pub fn ghost_button(ui: &mut Ui, text: &str) -> Response {
    ui.secondary_button(button_text(text))
}

/// A part of a page that opens when its title is clicked.
pub fn fold(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(title).show(ui, add);
}

/// A part of a page that opens when its arrow or its title is clicked, with more on the
/// title's line: `head` adds it, and says with `true` that the part is to open now.
pub fn fold_with(
    ui: &mut Ui,
    title: &str,
    title_width: f32,
    head: impl FnOnce(&mut Ui) -> bool,
    add: impl FnOnce(&mut Ui),
) {
    use egui::collapsing_header::{paint_default_icon, CollapsingState};

    let id = ui.make_persistent_id(("fold", title));
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let line = ui.horizontal(|ui| {
        let left = ui.cursor().left();
        state.show_toggle_button(ui, paint_default_icon);
        let name = egui::Label::new(title).sense(egui::Sense::click());
        if ui.add(name).clicked() {
            state.toggle(ui);
        }
        ui.add_space((left + title_width - ui.cursor().left()).max(0.0));
        if head(ui) {
            state.set_open(true);
        }
    });
    state.show_body_indented(&line.response, ui, add);
}

/// The line of one of several stages of setting something up.
pub struct StageLine<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub title_width: f32,
    /// Opens or shuts it now.
    pub open: Option<bool>,
}

/// One of several stages of setting something up: a line with its title and what `head`
/// says of it, what `under` draws under that, and what `add` draws where it is open.
/// `with` is lent to those two. Gives its line, to bring it into view by.
pub fn stage<T>(
    ui: &mut Ui,
    with: &mut T,
    line: &StageLine<'_>,
    head: impl FnOnce(&mut Ui),
    under: impl FnOnce(&mut Ui, &mut T),
    add: impl FnOnce(&mut Ui, &mut T),
) -> Response {
    use egui::collapsing_header::{paint_default_icon, CollapsingState};

    let StageLine {
        name,
        title,
        title_width,
        open,
    } = *line;
    let id = ui.make_persistent_id(("stage", name));
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
    if let Some(open) = open {
        state.set_open(open);
    }
    let line = ui.horizontal(|ui| {
        let left = ui.cursor().left();
        state.show_toggle_button(ui, paint_default_icon);
        let title = egui::Label::new(RichText::new(title).family(weight(SEMIBOLD)))
            .sense(egui::Sense::click());
        if ui.add(title).clicked() {
            state.toggle(ui);
        }
        ui.add_space((left + title_width - ui.cursor().left()).max(0.0));
        head(ui);
    });
    under(ui, with);
    state.show_body_indented(&line.response, ui, |ui| add(ui, with));
    line.response
}

/// What is said under a stage's line, in from it as what the stage holds is.
pub fn under_stage(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let left = egui::Margin {
        left: 18,
        ..egui::Margin::ZERO
    };
    egui::Frame::new().inner_margin(left).show(ui, add);
}

/// A box that opens a list to pick one of `choices` from, showing the one `chosen`. Gives
/// the one picked, if one was. `name` says what it chooses to a reader of the screen.
pub fn select(
    ui: &mut Ui,
    name: &str,
    enabled: bool,
    chosen: usize,
    choices: &[&str],
) -> Option<usize> {
    let mut picked = None;
    let shown = choices.get(chosen).copied().unwrap_or_default();
    ui.add_enabled_ui(enabled, |ui| {
        let list = egui::ComboBox::from_id_salt(("select", name))
            .selected_text(shown)
            .width(120.0)
            .show_ui(ui, |ui| {
                for (at, choice) in choices.iter().enumerate() {
                    if ui.selectable_label(at == chosen, *choice).clicked() {
                        picked = Some(at);
                    }
                }
            });
        list.response.widget_info(|| {
            let says = format!("{name}: {shown}");
            egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, says)
        });
    });
    picked.filter(|at| *at != chosen)
}

/// The place of a picture that is not there.
pub fn no_picture(ui: &mut Ui, size: egui::Vec2, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let palette = Palette::of(ui.ctx());
    let edge = egui::Stroke::new(1.0, palette.border_strong);
    let painter = ui.painter();
    painter.rect_stroke(rect, 4.0, edge, egui::StrokeKind::Inside);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(13.0),
        palette.text_muted,
    );
    response
}

/// A step's tab: the step shown is marked, one that cannot be reached yet is off.
pub fn step_tab(ui: &mut Ui, text: &str, selected: bool, enabled: bool) -> Response {
    ui.add_enabled(enabled, {
        let text = RichText::new(text);
        let text = if selected {
            text.family(weight(SEMIBOLD))
        } else {
            text
        };
        egui::Button::selectable(selected, text)
    })
}

/// Space between things that belong together.
pub fn space_group(ui: &mut Ui) {
    ui.space_group();
}

/// Space between parts of a page.
pub fn space_section(ui: &mut Ui) {
    ui.space_section();
}
