//! The core menu: the round button with the PlaceWright mark at the top left of the
//! game, and the menu it opens over the game: rows for fullscreen, the graphics quality,
//! the player's look where the game lets it be chosen, the subscriptions of one who has any
//! and the player's account, with
//! **Delete account** where there is one to delete and **Logoff** in a game with a login
//! screen; and under them **Leave**, **Reset** and **Resume**.
//! It is laid out as the menu players know from Roblox, with nothing of
//! Roblox's in it.
//!
//! It is given the input of the game before the game is, and says what of it is its
//! own; see [`Menu::takes`].

use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, CornerRadius, FontId, Galley, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use placewright_core::input::TouchPhase;
use placewright_gui::bar::{BUTTON, BUTTON_TOP, EDGE as BAR_EDGE};
use placewright_render::Quality;
use placewright_script::{InputEvent, Key};

use super::ui::picture;

/// What the player chose in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The button at the top left: opens the menu, or closes it.
    Toggle,
    Resume,
    /// Resets the character.
    Reset,
    /// Chooses how the player looks.
    Look,
    /// Shows the subscriptions the player has in the game.
    Subscriptions,
    /// Opens the game's privacy policy.
    Policy,
    Leave,
    /// Logs the player off, back to the login screen.
    Logoff,
    /// Leads to where the player deletes their account.
    Delete,
    /// Fills the screen, or goes back to a window.
    Fullscreen,
    /// Draws in this much detail from now on.
    Quality(Quality),
}

/// The button's corner, in points, which are the game's pixels.
const BUTTON_AT: [f32; 2] = [BAR_EDGE, BUTTON_TOP];

/// The mark's height on the button, in points.
const MARK_HIGH: f32 = 26.0;

/// The menu's size, in points, where the window has room for it.
const SIZE: Vec2 = Vec2::new(640.0, 264.0);

/// How much higher each row that not every game has makes it.
const ROW: f32 = 64.0;

const BUTTON_FILL: Color32 = Color32::from_rgba_premultiplied(17, 17, 20, 235);
const DIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);
const PANEL: Color32 = Color32::from_rgba_premultiplied(31, 32, 37, 245);
const EDGE: Color32 = Color32::from_rgb(0x55, 0x57, 0x60);
const TEXT: Color32 = Color32::WHITE;
const QUIET: Color32 = Color32::from_rgb(0xb8, 0xba, 0xc2);

/// What the game's scripts let the menu have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowed {
    /// The button at the top left, which goes with the top bar.
    pub button: bool,
    pub reset: bool,
    /// Whether the player may choose how it looks.
    pub look: bool,
    /// Whether the player has subscriptions in the game, or may have.
    pub subscriptions: bool,
    /// Whether the game has a privacy policy to read.
    pub policy: bool,
    /// Whether the player logged in, and so may log off.
    pub logoff: bool,
    /// Whether the game's server keeps an account of the player, a guest's too.
    pub delete: bool,
}

impl Default for Allowed {
    fn default() -> Self {
        Allowed {
            button: true,
            reset: false,
            look: false,
            subscriptions: false,
            policy: false,
            logoff: false,
            delete: false,
        }
    }
}

/// The menu, open or closed, and the input it has taken for its own.
#[derive(Default)]
pub struct Menu {
    open: bool,
    allowed: Allowed,
    /// The name of the player, once it is known.
    player: Option<String>,
    /// Whose Escape is, while it is down: the menu's or the game's. A key held down is
    /// told of over and over.
    escape_is_ours: Option<bool>,
    /// The fingers that came down on the menu.
    fingers: Vec<u64>,
    /// Whether it is on a device held in the hand, which has no keys to name and whose
    /// screen a game always fills.
    in_hand: bool,
}

impl Menu {
    pub fn new(in_hand: bool) -> Menu {
        Menu {
            in_hand,
            ..Menu::default()
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What it has from now on.
    pub fn allow(&mut self, allowed: Allowed) {
        self.allowed = allowed;
    }

    pub fn allowed(&self) -> Allowed {
        self.allowed
    }

    /// Whom it says plays from now on.
    pub fn name_player(&mut self, name: Option<String>) {
        self.player = name;
    }

    /// Whether a place in the picture is on the button, if there is one.
    fn on_button(&self, at: [f32; 2]) -> bool {
        self.allowed.button && on_button(at)
    }

    /// Opens a closed menu and closes an open one.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// Closes it and forgets what was held, as when the game goes.
    pub fn close(&mut self) {
        self.open = false;
        self.escape_is_ours = None;
        self.fingers.clear();
    }

    /// Whether an event is the menu's and not the game's to hear: Escape, what is done on
    /// the button, and, while the menu is open, all but what lets go. `pointer` is where
    /// the mouse is, in points; while the player is `typing` in the game, Escape ends
    /// that and does not open the menu.
    pub fn takes(&mut self, event: &InputEvent, pointer: [f32; 2], typing: bool) -> bool {
        match *event {
            InputEvent::KeyDown(Key::Escape) => {
                if let Some(ours) = self.escape_is_ours {
                    return ours;
                }
                let ours = self.open || !typing;
                self.escape_is_ours = Some(ours);
                if ours {
                    self.toggle();
                }
                ours
            }
            InputEvent::KeyUp(Key::Escape) => self.escape_is_ours.take().unwrap_or(false),
            InputEvent::FocusLost => {
                self.escape_is_ours = None;
                self.fingers.clear();
                false
            }
            InputEvent::Touch {
                id,
                phase,
                position,
            } => {
                if phase == TouchPhase::Began && (self.open || self.on_button(position)) {
                    self.fingers.push(id);
                }
                let ours = self.fingers.contains(&id);
                if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    self.fingers.retain(|finger| *finger != id);
                }
                ours || self.open
            }
            InputEvent::MouseButtonDown(_) => self.open || self.on_button(pointer),
            _ => self.open && event.is_play(),
        }
    }

    /// Draws the button, and the menu if it is open, over the whole of `ui`; the game's
    /// pixels are counted from `corner`, `fullscreen` is whether the window fills the screen, and `quality` how much detail is drawn.
    /// Returns what the player chose.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        corner: [f32; 2],
        fullscreen: bool,
        quality: Quality,
    ) -> Option<Choice> {
        let whole = ui.max_rect();
        if self.open {
            ui.painter().rect_filled(whole, CornerRadius::ZERO, DIM);
        }
        let pressed = self.allowed.button && self.button(ui, corner);
        let mut choice = pressed.then_some(Choice::Toggle);
        if !self.open {
            return choice;
        }
        // Drawn smaller where the window has no room for it.
        let account = self.allowed.logoff || self.allowed.delete;
        let allowed = self.allowed;
        let rows = [allowed.look, allowed.subscriptions, allowed.policy, account];
        let more = ROW * rows.into_iter().filter(|has| *has).count() as f32;
        let less = if self.in_hand { ROW } else { 0.0 };
        let size = SIZE + Vec2::new(0.0, more - less);
        let room = (whole.size() - Vec2::splat(16.0)) / size;
        let k = room.x.min(room.y).clamp(0.1, 1.0);
        let all = Rect::from_center_size(whole.center(), size * k);
        let part = |left: f32, top: f32, wide: f32, high: f32| {
            Rect::from_min_size(
                all.min + Vec2::new(left, top) * k,
                Vec2::new(wide, high) * k,
            )
        };

        // The one page there is, as a tab over it.
        let tab = part(0.0, 0.0, SIZE.x, 48.0);
        let painter = ui.painter().clone();
        let font = |size: f32| FontId::proportional(size * k);
        painter.rect_filled(tab, CornerRadius::same((8.0 * k) as u8), PANEL);
        painter.text(
            tab.center(),
            Align2::CENTER_CENTER,
            "Settings",
            font(18.0),
            TEXT,
        );
        let line = part(SIZE.x / 2.0 - 50.0, 45.0, 100.0, 3.0);
        painter.rect_filled(line, CornerRadius::ZERO, TEXT);

        let round = CornerRadius::same((8.0 * k) as u8);
        // A device held in the hand is always filled.
        if !self.in_hand {
            let row = part(0.0, 60.0, SIZE.x, 56.0);
            let (response, lit) = pressable(ui, row, "core-menu-fullscreen");
            painter.rect_filled(row, CornerRadius::same((8.0 * k) as u8), over(PANEL, lit));
            let middle = row.center().y;
            let left = Pos2::new(row.left() + 20.0 * k, middle);
            let value = Pos2::new(row.right() - 130.0 * k, middle);
            let words = Words::new(&painter, "Fullscreen", 18.0, Some("F11"), k);
            // Up to the arrow on the left of the value.
            let words = words.within(value.x - 110.0 * k - left.x);
            words.draw(&painter, left);
            let state = if fullscreen { "On" } else { "Off" };
            painter.text(value, Align2::CENTER_CENTER, state, font(18.0), TEXT);
            for side in [-1.0, 1.0] {
                arrow(&painter, value, side, k, QUIET);
            }
            if response {
                choice = Some(Choice::Fullscreen);
            }
        }

        // Pressed on the left of its value it goes down, and on the right up.
        let row = part(0.0, 124.0 - less, SIZE.x, 56.0);
        painter.rect_filled(row, CornerRadius::same((8.0 * k) as u8), PANEL);
        let middle = row.center().y;
        let left = Pos2::new(row.left() + 20.0 * k, middle);
        let name = "Graphics quality";
        painter.text(left, Align2::LEFT_CENTER, name, font(18.0), TEXT);
        let value = Pos2::new(row.right() - 130.0 * k, middle);
        let state = quality
            .number()
            .map_or("Automatic".to_owned(), |level| level.to_string());
        for (side, id) in [
            (-1.0, "core-menu-quality-down"),
            (1.0, "core-menu-quality-up"),
        ] {
            let half = Rect::from_center_size(
                value + Vec2::new(side * 62.0, 0.0) * k,
                Vec2::new(124.0, 48.0) * k,
            );
            let next = quality.beside(side > 0.0);
            let (pressed, lit) = pressable(ui, half, id);
            let ends = next == quality;
            if !ends {
                painter.rect_filled(half, CornerRadius::same((6.0 * k) as u8), over(PANEL, lit));
            }
            arrow(&painter, value, side, k, if ends { EDGE } else { QUIET });
            if pressed && !ends {
                choice = Some(Choice::Quality(next));
            }
        }
        painter.text(value, Align2::CENTER_CENTER, state, font(18.0), TEXT);

        let mut top = 188.0 - less;
        for (has, id, name, value, chosen) in [
            (
                self.allowed.look,
                "core-menu-look",
                "Your look",
                "Change",
                Choice::Look,
            ),
            (
                self.allowed.subscriptions,
                "core-menu-subscriptions",
                "Subscriptions",
                "See",
                Choice::Subscriptions,
            ),
            (
                self.allowed.policy,
                "core-menu-policy",
                "Privacy policy",
                "Read",
                Choice::Policy,
            ),
        ] {
            if !has {
                continue;
            }
            let row = part(0.0, top, SIZE.x, 56.0);
            top += ROW;
            let (pressed, lit) = pressable(ui, row, id);
            painter.rect_filled(row, round, over(PANEL, lit));
            let left = Pos2::new(row.left() + 20.0 * k, row.center().y);
            painter.text(left, Align2::LEFT_CENTER, name, font(18.0), TEXT);
            let at = Pos2::new(row.right() - 130.0 * k, row.center().y);
            painter.text(at, Align2::CENTER_CENTER, value, font(18.0), TEXT);
            if pressed {
                choice = Some(chosen);
            }
        }

        if account {
            let row = part(0.0, top, SIZE.x, 56.0);
            painter.rect_filled(row, round, PANEL);
            let mut right = row.right() - 50.0 * k;
            for (has, id, words, chosen) in [
                (
                    self.allowed.logoff,
                    "core-menu-logoff",
                    "Logoff",
                    Choice::Logoff,
                ),
                (
                    self.allowed.delete,
                    "core-menu-delete",
                    "Delete account",
                    Choice::Delete,
                ),
            ] {
                if !has {
                    continue;
                }
                let middle = Pos2::new(right - 80.0 * k, row.center().y);
                let rect = Rect::from_center_size(middle, Vec2::new(160.0, 40.0) * k);
                if labelled(ui, rect, id, (words, 18.0, None), k) {
                    choice = Some(chosen);
                }
                right = rect.left() - 16.0 * k;
            }
            let name = match &self.player {
                Some(name) if self.allowed.logoff => format!("Logged in as {name}"),
                Some(name) => format!("Playing as {name}"),
                None => "Account".to_owned(),
            };
            // A name too long for its place ends in dots.
            let left = row.left() + 20.0 * k;
            let mut words = LayoutJob::simple_singleline(name, font(18.0), TEXT);
            words.wrap = TextWrapping::truncate_at_width(right - left);
            let words = painter.layout_job(words);
            let at = Pos2::new(left, row.center().y - words.size().y / 2.0);
            painter.galley(at, words, TEXT);
        }

        let escape = (!self.in_hand).then_some("Esc");
        let reset = ("core-menu-reset", "Reset", None, Choice::Reset);
        let mut choices = vec![
            ("core-menu-leave", "Leave", None, Choice::Leave),
            ("core-menu-resume", "Resume", escape, Choice::Resume),
        ];
        if self.allowed.reset {
            choices.insert(1, reset);
        }
        let many = choices.len() as f32;
        let wide = (SIZE.x - 16.0 * (many - 1.0)) / many;
        for (index, (id, words, hint, chosen)) in choices.into_iter().enumerate() {
            let left = index as f32 * (wide + 16.0);
            let rect = part(left, 204.0 + more - less, wide, 60.0);
            if labelled(ui, rect, id, (words, 20.0, hint), k) {
                choice = Some(chosen);
            }
        }
        choice
    }

    /// The round button with the mark. Whether it was clicked.
    fn button(&mut self, ui: &mut egui::Ui, corner: [f32; 2]) -> bool {
        let pixel = 1.0 / ui.ctx().pixels_per_point();
        let [left, top] = [0, 1].map(|axis| corner[axis] + BUTTON_AT[axis]);
        let rect = Rect::from_min_size(Pos2::new(left, top), Vec2::splat(BUTTON));
        let (clicked, lit) = pressable(ui, rect, "core-menu-button");
        // A pixel of the mark is a pixel of the picture, so its edges stay sharp.
        let high = (MARK_HIGH / pixel).round() as usize;
        let drawn = |high| Some(mark(high));
        let Some(mark) = picture(ui.ctx(), "core-menu-mark", high, drawn) else {
            return clicked;
        };
        let painter = ui.painter();
        let fill = over(BUTTON_FILL, lit);
        painter.circle_filled(rect.center(), rect.width() / 2.0, fill);
        let [wide, high] = mark.resolution().map(|side| side as f32 * pixel);
        let whole = |n: f32| (n / pixel).round() * pixel;
        let corner = Pos2::new(
            whole(left + (BUTTON - wide) / 2.0),
            whole(top + (BUTTON - high) / 2.0),
        );
        let at = Rect::from_min_size(corner, Vec2::new(wide, high));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(mark.id(), at, uv, Color32::WHITE);
        clicked
    }
}

/// The arrow on one side of a value: the right for a `side` of 1, the left for -1.
fn arrow(painter: &egui::Painter, value: Pos2, side: f32, k: f32, colour: Color32) {
    let tip = value + Vec2::new(side * 96.0, 0.0) * k;
    let back = |down: f32| tip + Vec2::new(side * -7.0, down) * k;
    let stroke = Stroke::new(2.0 * k, colour);
    painter.line_segment([back(-7.0), tip], stroke);
    painter.line_segment([tip, back(7.0)], stroke);
}

/// Whether a place in the picture is on the button.
fn on_button(at: [f32; 2]) -> bool {
    (0..2).all(|i| (BUTTON_AT[i]..BUTTON_AT[i] + BUTTON).contains(&at[i]))
}

/// A place to press: whether it was clicked, and how much brighter it is for the
/// pointer on it.
fn pressable(ui: &egui::Ui, rect: Rect, id: &str) -> (bool, f32) {
    let response = ui.interact(rect, Id::unique(id), Sense::click());
    let lit = if response.is_pointer_button_down_on() {
        0.05
    } else if response.hovered() {
        0.14
    } else {
        0.0
    };
    (response.clicked(), lit)
}

fn over(fill: Color32, lit: f32) -> Color32 {
    fill.lerp_to_gamma(Color32::WHITE, lit)
}

/// A button with an edge: its words, how high they are and the key that does the same, in
/// the middle of it. Whether it was clicked.
fn labelled(
    ui: &egui::Ui,
    rect: Rect,
    id: &str,
    (words, high, hint): (&str, f32, Option<&str>),
    k: f32,
) -> bool {
    let (clicked, lit) = pressable(ui, rect, id);
    let painter = ui.painter();
    let round = CornerRadius::same((8.0 * k) as u8);
    painter.rect_filled(rect, round, over(PANEL, lit));
    painter.rect_stroke(rect, round, Stroke::new(k, EDGE), StrokeKind::Inside);
    let words = Words::new(painter, words, high, hint, k).within(rect.width() - 24.0 * k);
    words.draw(painter, rect.center() - Vec2::new(words.wide() / 2.0, 0.0));
    clicked
}

/// Words, and after them the name of a key in a small box.
struct Words {
    words: Arc<Galley>,
    key: Option<Arc<Galley>>,
    k: f32,
}

impl Words {
    fn new(painter: &egui::Painter, words: &str, high: f32, key: Option<&str>, k: f32) -> Words {
        let lay = |text: &str, high: f32, colour| {
            painter.layout_no_wrap(text.to_owned(), FontId::proportional(high * k), colour)
        };
        Words {
            words: lay(words, high, TEXT),
            key: key.map(|name| lay(name, 12.0, QUIET)),
            k,
        }
    }

    /// The same with no key, if with it they are wider than this.
    fn within(mut self, wide: f32) -> Words {
        if self.wide() > wide {
            self.key = None;
        }
        self
    }

    /// How large the box round the key's name is.
    fn box_size(&self, key: &Galley) -> Vec2 {
        key.size() + Vec2::new(12.0, 6.0) * self.k
    }

    fn wide(&self) -> f32 {
        let key = self.key.as_ref();
        let key = key.map_or(0.0, |key| 12.0 * self.k + self.box_size(key).x);
        self.words.size().x + key
    }

    /// Draws them with their left middle at `at`.
    fn draw(&self, painter: &egui::Painter, at: Pos2) {
        let size = self.words.size();
        let corner = at - Vec2::new(0.0, size.y / 2.0);
        painter.galley(corner, self.words.clone(), TEXT);
        if let Some(key) = &self.key {
            let size_of_box = self.box_size(key);
            let left = at + Vec2::new(self.wide() - size_of_box.x, -size_of_box.y / 2.0);
            let rect = Rect::from_min_size(left, size_of_box);
            let round = CornerRadius::same((4.0 * self.k) as u8);
            painter.rect_stroke(rect, round, Stroke::new(self.k, QUIET), StrokeKind::Inside);
            painter.galley(rect.center() - key.size() / 2.0, key.clone(), QUIET);
        }
    }
}

/// The three pieces of the mark, as `branding/placewright.svg` has them.
const PIECES: [&[[f32; 2]]; 3] = [
    &[[23.0, 24.0], [62.0, 5.0], [80.0, 15.0], [40.0, 34.0]],
    &[
        [19.0, 28.0],
        [40.0, 40.0],
        [40.0, 92.0],
        [32.0, 97.0],
        [19.0, 89.0],
    ],
    &[
        [46.0, 44.0],
        [53.0, 35.0],
        [83.0, 20.0],
        [83.0, 56.0],
        [46.0, 75.0],
        [46.0, 62.0],
        [71.0, 49.0],
        [71.0, 37.0],
        [46.0, 50.0],
    ],
];

/// The mark in white, `high` pixels high, each pixel as clear as the share of it outside the pieces.
fn mark(high: usize) -> egui::ColorImage {
    const FROM: [f32; 2] = [19.0, 5.0];
    const TO: [f32; 2] = [83.0, 97.0];
    /// How many places of a pixel are looked at, across and down.
    const LOOKS: usize = 8;
    let unit = (TO[1] - FROM[1]) / high as f32;
    let wide = ((TO[0] - FROM[0]) / unit).ceil() as usize;
    let along = |pixel: usize, look: usize| pixel as f32 + (look as f32 + 0.5) / LOOKS as f32;
    let share = |x: usize, y: usize| {
        let inside = (0..LOOKS * LOOKS).filter(|look| {
            let at = [
                FROM[0] + along(x, look % LOOKS) * unit,
                FROM[1] + along(y, look / LOOKS) * unit,
            ];
            PIECES.iter().any(|piece| holds(piece, at))
        });
        inside.count() as f32 / (LOOKS * LOOKS) as f32
    };
    let pixels = (0..wide * high)
        .map(|i| Color32::from_white_alpha((share(i % wide, i / wide) * 255.0).round() as u8))
        .collect();
    egui::ColorImage::new([wide, high], pixels)
}

/// Whether a shape holds a place: a line from it to the right crosses the shape's edge an
/// odd number of times.
fn holds(shape: &[[f32; 2]], [x, y]: [f32; 2]) -> bool {
    let edges = shape.iter().zip(shape.iter().cycle().skip(1));
    let crossed = edges.filter(|(a, b)| {
        (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
    });
    crossed.count() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};
    use placewright_render::Level;
    use placewright_script::MouseButton;

    const AWAY: [f32; 2] = [400.0, 300.0];
    const ON: [f32; 2] = [30.0, 30.0];

    #[test]
    fn escape_opens_and_closes_it_once_a_press() {
        let mut menu = Menu::default();
        let (down, up) = (
            InputEvent::KeyDown(Key::Escape),
            InputEvent::KeyUp(Key::Escape),
        );
        // Held, the key is told of again and again.
        assert!((0..3).all(|_| menu.takes(&down, AWAY, false)));
        assert!(menu.is_open());
        assert!(menu.takes(&up, AWAY, false));
        assert!(menu.takes(&down, AWAY, false) && !menu.is_open());
        assert!(menu.takes(&up, AWAY, false));
        // Typing, it is the game's until it comes up, though the typing has ended.
        assert!(!menu.takes(&down, AWAY, true));
        assert!(!menu.takes(&down, AWAY, false) && !menu.is_open());
        assert!(!menu.takes(&up, AWAY, false));
    }

    #[test]
    fn the_game_hears_nothing_but_what_lets_go_while_it_is_open() {
        let mut menu = Menu::default();
        let left = MouseButton::Left;
        let press = InputEvent::MouseButtonDown(left);
        let w = InputEvent::KeyDown(Key::W);
        assert!(!menu.takes(&press, AWAY, false) && !menu.takes(&w, AWAY, false));
        assert!(menu.takes(&press, ON, false), "a click on the button");
        menu.toggle();
        assert!(menu.takes(&press, AWAY, false) && menu.takes(&w, AWAY, false));
        for goes in [
            InputEvent::MouseButtonUp(left),
            InputEvent::KeyUp(Key::W),
            InputEvent::FocusLost,
        ] {
            assert!(!menu.takes(&goes, AWAY, false), "{goes:?}");
        }
    }

    #[test]
    fn a_finger_that_came_down_on_the_button_is_never_the_games() {
        let mut menu = Menu::default();
        let touch = |phase, position| InputEvent::Touch {
            id: 7,
            phase,
            position,
        };
        assert!(menu.takes(&touch(TouchPhase::Began, ON), ON, false));
        assert!(menu.takes(&touch(TouchPhase::Moved, AWAY), ON, false));
        assert!(menu.takes(&touch(TouchPhase::Ended, AWAY), ON, false));
        assert!(!menu.takes(&touch(TouchPhase::Began, AWAY), ON, false));
    }

    /// Clicks at `at`, in points, and gives what was chosen.
    fn click(menu: &mut Menu, size: [f32; 2], at: Pos2) -> Option<Choice> {
        click_at(menu, size, at, Quality::Automatic)
    }

    fn click_at(menu: &mut Menu, size: [f32; 2], at: Pos2, quality: Quality) -> Option<Choice> {
        let context = egui::Context::default();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut chosen = None;
        for events in [
            vec![Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ] {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size.into())),
                events,
                ..Default::default()
            };
            let mut full = context.run_ui(input, |ui| {
                chosen = chosen.or(menu.show(ui, [0.0; 2], true, quality))
            });
            full.textures_delta.clear();
        }
        chosen
    }

    #[test]
    fn in_the_hand_it_has_no_row_for_a_screen_that_is_always_filled() {
        let mut menu = Menu::new(true);
        menu.toggle();
        let size = [1280.0, 720.0];
        let chosen = |menu: &mut Menu, down: f32| {
            click(menu, size, Pos2::new(640.0 + 190.0 + 62.0, 360.0 + down))
        };
        let mut all = Vec::new();
        for down in (-100..=100).step_by(4) {
            all.extend(chosen(&mut menu, down as f32));
        }
        all.dedup();
        let up = Quality::Automatic.beside(true);
        assert_eq!(all, [Choice::Quality(up), Choice::Resume]);
    }

    #[test]
    fn each_of_its_buttons_is_pressed_where_it_is_drawn() {
        for size in [[1280.0, 720.0], [320.0, 180.0]] {
            let mut menu = Menu::default();
            let middle = Pos2::new(size[0] / 2.0, size[1] / 2.0);
            assert_eq!(click(&mut menu, size, ON.into()), Some(Choice::Toggle));
            assert_eq!(click(&mut menu, size, middle), None, "it is closed");
            menu.toggle();
            assert_eq!(click(&mut menu, size, ON.into()), Some(Choice::Toggle));
            let k = ((size[0] - 16.0) / SIZE.x).min(1.0);
            let low = Vec2::new(0.0, 102.0 * k);
            let high = Vec2::new(0.0, -44.0 * k);
            let fills = click(&mut menu, size, middle + high);
            assert_eq!(fills, Some(Choice::Fullscreen));
            // Below it the quality: down on the left of its value and up on the right.
            let level = |n| Quality::Fixed(Level::new(n).unwrap());
            let value = middle + Vec2::new(190.0, 20.0) * k;
            let side = Vec2::new(90.0 * k, 0.0);
            for (now, down, up) in [
                (Quality::Automatic, None, Some(level(1))),
                (level(1), Some(Quality::Automatic), Some(level(2))),
                (level(10), Some(level(9)), None),
            ] {
                let lower = click_at(&mut menu, size, value - side, now);
                assert_eq!(lower, down.map(Choice::Quality));
                let higher = click_at(&mut menu, size, value + side, now);
                assert_eq!(higher, up.map(Choice::Quality));
            }
            let leave = click(&mut menu, size, middle + low - side);
            assert_eq!(leave, Some(Choice::Leave));
            let resume = click(&mut menu, size, middle + low + side);
            assert_eq!(resume, Some(Choice::Resume));
            menu.allow(Allowed {
                button: false,
                reset: true,
                look: false,
                subscriptions: false,
                policy: false,
                logoff: false,
                delete: false,
            });
            let reset = click(&mut menu, size, middle + low);
            assert_eq!(reset, Some(Choice::Reset));
            assert_eq!(click(&mut menu, size, ON.into()), None, "no button");
            menu.toggle();
            assert!(!menu.takes(&InputEvent::MouseButtonDown(MouseButton::Left), ON, false));
        }
    }

    /// What is drawn in a window this large, in points, at a scale: each text with where
    /// it is, and each box.
    fn drawn(menu: &mut Menu, size: [f32; 2], scale: f32) -> (Vec<(String, Rect)>, Vec<Rect>) {
        let context = egui::Context::default();
        context.set_pixels_per_point(scale);
        let mut shapes = Vec::new();
        // The scale is taken up at the second frame.
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size.into())),
                ..Default::default()
            };
            let mut full = context.run_ui(input, |ui| {
                menu.show(ui, [0.0; 2], true, Quality::Automatic);
            });
            full.textures_delta.clear();
            shapes = full.shapes;
        }
        assert_eq!(context.pixels_per_point(), scale);
        let (mut texts, mut boxes) = (Vec::new(), Vec::new());
        for shape in shapes {
            match shape.shape {
                egui::Shape::Text(text) => {
                    let at = Rect::from_min_size(text.pos, text.galley.size());
                    // As it is shown: a text cut short has its dots.
                    let rows = text.galley.rows.iter();
                    let shown = rows.flat_map(|row| row.glyphs.iter().map(|glyph| glyph.chr));
                    texts.push((shown.collect(), at));
                }
                egui::Shape::Rect(rect) => boxes.push(rect.rect),
                _ => {}
            }
        }
        (texts, boxes)
    }

    /// The smallest box round the middle of a text.
    fn box_of(text: Rect, boxes: &[Rect]) -> Rect {
        let round = boxes.iter().filter(|rect| rect.contains(text.center()));
        *round.min_by(|a, b| a.area().total_cmp(&b.area())).unwrap()
    }

    /// Windows in points with their scale: usual, narrow, low, and one shown very large.
    const WINDOWS: [([f32; 2], f32); 5] = [
        ([1280.0, 720.0], 1.0),
        ([2560.0, 1600.0], 1.0),
        ([320.0, 700.0], 1.0),
        ([700.0, 180.0], 1.5),
        ([427.0, 240.0], 3.0),
    ];

    #[test]
    fn three_buttons_are_under_the_rows_and_no_key_leaves_its_button() {
        for (size, scale) in WINDOWS {
            for logoff in [false, true] {
                let mut menu = Menu::default();
                menu.toggle();
                menu.allow(Allowed {
                    reset: true,
                    logoff,
                    ..Allowed::default()
                });
                let (texts, boxes) = drawn(&mut menu, size, scale);
                let at = |words: &str| texts.iter().find(|(text, _)| text == words).unwrap().1;
                let foot = box_of(at("Leave"), &boxes);
                let row = texts
                    .iter()
                    .filter(|(_, at)| foot.y_range().contains(at.center().y));
                let row: Vec<&str> = row.map(|(text, _)| text.as_str()).collect();
                assert_eq!(row, ["Leave", "Reset", "Resume", "Esc"], "{size:?}");
                assert_eq!(texts.iter().any(|(text, _)| text == "Logoff"), logoff);
                for (words, key) in [("Resume", "Esc"), ("Fullscreen", "F11")] {
                    let button = box_of(at(words), &boxes);
                    let key = box_of(at(key), &boxes);
                    assert!(button.contains_rect(key), "{size:?} {button:?} {key:?}");
                    assert!(key.left() > at(words).right(), "{size:?}");
                }
                // The two are in the middle together.
                let (button, key) = (box_of(at("Resume"), &boxes), box_of(at("Esc"), &boxes));
                let sides = (
                    at("Resume").left() - button.left(),
                    button.right() - key.right(),
                );
                assert!((sides.0 - sides.1).abs() < 0.5, "{size:?} {sides:?}");
            }
        }
    }

    #[test]
    fn a_key_with_no_room_is_left_out_and_the_words_stay_whole() {
        let context = egui::Context::default();
        let mut full = context.run_ui(RawInput::default(), |ui| {
            let words = || Words::new(ui.painter(), "Resume", 20.0, Some("Esc"), 1.0);
            let whole = words().wide();
            assert!(words().within(whole).key.is_some());
            let less = words().within(whole - 1.0);
            assert!(less.key.is_none());
            assert_eq!(less.wide(), words().words.size().x);
        });
        full.textures_delta.clear();
    }

    #[test]
    fn logoff_has_the_last_row_where_the_player_logged_in() {
        for (size, scale) in WINDOWS {
            for look in [false, true] {
                let mut menu = Menu::default();
                menu.toggle();
                menu.allow(Allowed {
                    look,
                    logoff: true,
                    ..Allowed::default()
                });
                let (texts, boxes) = drawn(&mut menu, size, scale);
                let at = |words: &str| texts.iter().find(|(text, _)| text == words).unwrap().1;
                let above = at(if look {
                    "Your look"
                } else {
                    "Graphics quality"
                });
                let (label, logoff) = (at("Account"), at("Logoff"));
                assert!(above.bottom() < label.top() && label.bottom() < at("Leave").top());
                assert!(logoff.left() > label.right());
                let button = box_of(logoff, &boxes);
                assert!(box_of(label, &boxes).contains_rect(button));
                let chosen = click(&mut menu, size, logoff.center());
                assert_eq!(chosen, Some(Choice::Logoff), "{size:?}");
                assert_eq!(
                    click(&mut menu, size, label.center()),
                    None,
                    "the row itself"
                );
                // It says who is logged in, and a long name does not reach the button.
                menu.name_player(Some("Ada".to_owned()));
                let (texts, _) = drawn(&mut menu, size, scale);
                assert!(texts.iter().any(|(text, _)| text == "Logged in as Ada"));
                menu.name_player(Some("W".repeat(50)));
                let (texts, _) = drawn(&mut menu, size, scale);
                let long = texts
                    .iter()
                    .find(|(text, _)| text.starts_with("Logged in as W"));
                let (text, long) = long.unwrap();
                assert!(
                    text.ends_with('…') && long.right() < button.left(),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn deleting_the_account_is_beside_logoff_and_alone_for_a_guest() {
        for (size, scale) in WINDOWS {
            for logoff in [false, true] {
                let mut menu = Menu::default();
                menu.toggle();
                menu.allow(Allowed {
                    logoff,
                    delete: true,
                    ..Allowed::default()
                });
                menu.name_player(Some("W".repeat(50)));
                let (texts, boxes) = drawn(&mut menu, size, scale);
                let at = |words: &str| texts.iter().find(|(text, _)| text == words).unwrap().1;
                let delete = at("Delete account");
                let button = box_of(delete, &boxes);
                assert!(button.contains_rect(delete), "{size:?}");
                let says = if logoff {
                    "Logged in as W"
                } else {
                    "Playing as W"
                };
                let name = texts.iter().find(|(text, _)| text.starts_with(says));
                assert!(name.unwrap().1.right() < button.left(), "{size:?}");
                if logoff {
                    assert!(button.right() < box_of(at("Logoff"), &boxes).left());
                }
                let chosen = click(&mut menu, size, delete.center());
                assert_eq!(chosen, Some(Choice::Delete), "{size:?}");
            }
        }
    }

    #[test]
    fn the_look_has_a_row_where_it_may_be_chosen() {
        let mut menu = Menu::default();
        menu.toggle();
        let size = [1280.0, 720.0];
        // Under the quality, in a menu as much higher as the row is.
        let row = Pos2::new(640.0, 360.0 - (SIZE.y + ROW) / 2.0 + 216.0);
        assert_eq!(click(&mut menu, size, row), None);
        menu.allow(Allowed {
            look: true,
            ..Allowed::default()
        });
        assert_eq!(click(&mut menu, size, row), Some(Choice::Look));
        let low = Pos2::new(700.0, 360.0 + (SIZE.y + ROW) / 2.0 - 30.0);
        assert_eq!(click(&mut menu, size, low), Some(Choice::Resume));
        // The privacy policy's has the same place, and the one under it where both are there.
        menu.allow(Allowed {
            policy: true,
            ..Allowed::default()
        });
        assert_eq!(click(&mut menu, size, row), Some(Choice::Policy));
        menu.allow(Allowed {
            look: true,
            policy: true,
            ..Allowed::default()
        });
        let row = row - Vec2::new(0.0, ROW / 2.0);
        assert_eq!(click(&mut menu, size, row), Some(Choice::Look));
        let under = row + Vec2::new(0.0, ROW);
        assert_eq!(click(&mut menu, size, under), Some(Choice::Policy));
    }

    #[test]
    fn the_subscriptions_have_a_row_between_the_look_and_the_policy() {
        let mut menu = Menu::new(true);
        menu.toggle();
        menu.allow(Allowed {
            look: true,
            subscriptions: true,
            policy: true,
            ..Allowed::default()
        });
        let size = [1280.0, 720.0];
        // The fullscreen row is not there, and three others are.
        let top = 360.0 - (SIZE.y + ROW * 2.0) / 2.0 + 152.0;
        let row = |at: f32| Pos2::new(640.0, top + ROW * at);
        let rows = [0.0, 1.0, 2.0].map(|at| click(&mut menu, size, row(at)));
        let all = [Choice::Look, Choice::Subscriptions, Choice::Policy];
        assert_eq!(rows, all.map(Some));
    }

    #[test]
    fn the_mark_is_white_and_has_the_logos_pieces() {
        let image = mark(26);
        let [wide, _] = image.resolution();
        assert_eq!(image.resolution(), [19, 26]);
        let at = |x: usize, y: usize| image.pixels()[y * wide + x].a();
        // The stem, the hollow of the bowl, and beside the foot.
        assert_eq!((at(3, 16), at(11, 12), at(15, 24)), (255, 0, 0));
        assert!(image
            .pixels()
            .iter()
            .all(|p| p.r() == p.a() && p.b() == p.a()));
    }
}
