//! The loading screen, and the fault screen it turns into: the game's name, a moving
//! bar and the step in words while the game loads; a heading, what to do, the detail
//! and **Retry** and **Close** when it cannot.

use egui::text::LayoutJob;
use egui::{Align, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Vec2};

use crate::session::join::Fault;

/// What the screen shows.
pub enum Shown<'a> {
    /// Loading, on this step, and how far along it is, from 0 to 1, where that is
    /// known.
    Loading(&'a str, Option<f32>),
    /// A fault, and whether the game is in sight behind it.
    Failed(&'a Fault, bool),
}

/// What the player chose on the fault screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Retry,
    Close,
}

const BACKGROUND: Color32 = Color32::from_rgb(0x14, 0x17, 0x1c);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xea, 0xee);
const QUIET: Color32 = Color32::from_rgb(0xaa, 0xb2, 0xbf);
const DETAIL: Color32 = Color32::from_rgb(0x7c, 0x85, 0x94);
const TRACK: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x38);
/// The wizard's accent on its dark theme.
const ACCENT: Color32 = Color32::from_rgb(0x4d, 0x74, 0xff);
const FAULT: Color32 = Color32::from_rgb(0xd9, 0x53, 0x4f);

const BAR: Vec2 = Vec2::new(320.0, 6.0);
/// How long the moving part of the bar takes to cross it, in seconds.
const BAR_CROSSING: f64 = 1.2;
/// The widest text runs, in points.
const TEXT_WIDTH: f32 = 520.0;
const BUTTON: Vec2 = Vec2::new(120.0, 36.0);

/// Draws the screen over the whole of `ui` at `time` seconds; `name` is the game's.
/// Returns the player's choice, if a button was pressed.
pub fn draw(ui: &mut egui::Ui, name: &str, shown: &Shown, time: f64) -> Option<Choice> {
    let whole = ui.max_rect();
    let painter = ui.painter().clone();
    let over_game = matches!(shown, Shown::Failed(_, true));
    // A fault over the game leaves the game in sight behind it.
    let fill = if over_game {
        Color32::from_rgba_unmultiplied(0x14, 0x17, 0x1c, 214)
    } else {
        BACKGROUND
    };
    painter.rect_filled(whole, CornerRadius::ZERO, fill);
    let width = TEXT_WIDTH.min(whole.width() - 32.0).max(80.0);
    // Each run of words is centred, line by line, on the middle of the screen.
    let text = |words: &str, size: f32, colour: Color32| {
        let mut job =
            LayoutJob::simple(words.to_owned(), FontId::proportional(size), colour, width);
        job.halign = Align::Center;
        painter.layout_job(job)
    };

    // Everything is laid out first, so it can be put in the middle.
    let title = text(name, 28.0, TEXT);
    let mut rows = vec![Row::Text(title), Row::Gap(18.0), Row::Bar, Row::Gap(18.0)];
    match shown {
        Shown::Loading(step, _) => rows.push(Row::Text(text(step, 16.0, QUIET))),
        Shown::Failed(fault, _) => {
            rows.push(Row::Text(text(&fault.heading, 22.0, TEXT)));
            if !fault.advice.is_empty() {
                rows.push(Row::Gap(8.0));
                rows.push(Row::Text(text(&fault.advice, 16.0, QUIET)));
            }
            if !fault.detail.is_empty() {
                rows.push(Row::Gap(10.0));
                rows.push(Row::Text(text(&fault.detail, 12.0, DETAIL)));
            }
            rows.push(Row::Gap(22.0));
            rows.push(Row::Buttons);
        }
    }
    let height: f32 = rows.iter().map(Row::height).sum();
    let mut top = whole.center().y - height / 2.0;
    let middle = whole.center().x;
    let mut choice = None;
    for row in rows {
        let row_height = row.height();
        match row {
            Row::Gap(_) => {}
            Row::Text(galley) => painter.galley(Pos2::new(middle, top), galley, TEXT),
            Row::Bar => {
                let bar = Rect::from_center_size(Pos2::new(middle, top + BAR.y / 2.0), BAR);
                let round = CornerRadius::same(3);
                painter.rect_filled(bar, round, TRACK);
                match shown {
                    Shown::Loading(_, Some(share)) => {
                        // How far along, from the left.
                        let share = share.clamp(0.0, 1.0);
                        let done = Rect::from_min_size(
                            bar.min,
                            Vec2::new(bar.width() * share, bar.height()),
                        );
                        if done.width() > 0.0 {
                            painter.rect_filled(done, round, ACCENT);
                        }
                        ui.ctx().request_repaint();
                    }
                    Shown::Loading(_, None) => {
                        // A part a third as wide slides across it, easing in and out.
                        let part = bar.width() * 0.35;
                        let phase = ((time / BAR_CROSSING).fract()) as f32;
                        let eased = phase * phase * (3.0 - 2.0 * phase);
                        let left = bar.left() - part + eased * (bar.width() + part);
                        let moving = Rect::from_min_max(
                            Pos2::new(left.max(bar.left()), bar.top()),
                            Pos2::new((left + part).min(bar.right()), bar.bottom()),
                        );
                        if moving.width() > 0.0 {
                            painter.rect_filled(moving, round, ACCENT);
                        }
                        ui.ctx().request_repaint();
                    }
                    Shown::Failed(..) => {
                        painter.rect_filled(bar, round, FAULT);
                    }
                }
            }
            Row::Buttons => {
                let gap = 12.0;
                let left = middle - BUTTON.x - gap / 2.0;
                let retry = Rect::from_min_size(Pos2::new(left, top), BUTTON);
                let close = retry.translate(Vec2::new(BUTTON.x + gap, 0.0));
                if button(ui, retry, "Retry", ACCENT) {
                    choice = Some(Choice::Retry);
                }
                if button(ui, close, "Close", TRACK) {
                    choice = Some(Choice::Close);
                }
            }
        }
        top += row_height;
    }
    choice
}

enum Row {
    Text(std::sync::Arc<egui::Galley>),
    Gap(f32),
    Bar,
    Buttons,
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Text(galley) => galley.size().y,
            Row::Gap(gap) => *gap,
            Row::Bar => BAR.y,
            Row::Buttons => BUTTON.y,
        }
    }
}

/// A flat button with white words. Whether it was clicked.
fn button(ui: &mut egui::Ui, rect: Rect, words: &str, fill: Color32) -> bool {
    let response = ui.allocate_rect(rect, Sense::click());
    let fill = if response.is_pointer_button_down_on() {
        fill.lerp_to_gamma(Color32::BLACK, 0.15)
    } else if response.hovered() {
        fill.lerp_to_gamma(Color32::WHITE, 0.12)
    } else {
        fill
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), fill);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        words,
        FontId::proportional(16.0),
        Color32::WHITE,
    );
    response.clicked()
}
