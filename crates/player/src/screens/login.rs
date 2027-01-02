//! The login screen: the ways the game lets its players log in, over the loading
//! screen's background; and the same where the player deletes their account, for which they
//! show anew who they are. The Steam and Google buttons are the ones each provider gives out
//! for this, drawn as they are; see `assets/signin/SOURCES.md`.

use egui::text::{ByteIndex, CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::text_selection::text_cursor_state::{
    byte_index_from_char_index, char_index_from_byte_index,
};
use egui::{Align2, Color32, CornerRadius, FontId, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind};
use egui::{TextEdit, Vec2};
use placewright_gui::{Edit, TextKind, Typed};
use placewright_pack::image::decode_png;
use placewright_pack::Logins;

use super::screen::{self, ACCENT, BACKGROUND, DETAIL, FAULT, QUIET, TEXT, TRACK};
use super::ui;

const STEAM: &[u8] = include_bytes!("../../../../assets/signin/steam.png");
const GOOGLE: &[u8] = include_bytes!("../../../../assets/signin/google.png");

/// The size each provider's button is shown at, in points: the picture's own shape.
const STEAM_SIZE: Vec2 = Vec2::new(180.0, 35.0);
const GOOGLE_SIZE: Vec2 = Vec2::new(180.0, 40.0);

const WIDE: f32 = 300.0;
const HIGH: f32 = 36.0;
const GAP: f32 = 10.0;

/// What is typed in.
pub struct Form {
    /// Whether an account is being made, and not logged in to.
    pub registering: bool,
    pub email: String,
    pub name: String,
    pub password: String,
    /// Whether its first box is still to be given the keyboard.
    fresh: bool,
    /// The box that Enter goes on to. It has the keyboard from the next frame, as it would
    /// take the same Enter as its own.
    next: Option<&'static str>,
}

impl Default for Form {
    fn default() -> Form {
        Form {
            registering: false,
            email: String::new(),
            name: String::new(),
            password: String::new(),
            fresh: true,
            next: None,
        }
    }
}

/// The id of each box.
const EMAIL: &str = "login-email";
const NAME: &str = "login-name";
const PASSWORD: &str = "login-password";

impl Form {
    /// Has Enter go on to the `next` box while there is no password yet. Whether it does.
    fn goes_on(&mut self, next: &'static str) -> bool {
        let goes = self.password.is_empty();
        if goes {
            self.next = Some(next);
        }
        goes
    }

    /// The box that has the keyboard, what it is for and its words.
    fn focused(&mut self, context: &egui::Context) -> Option<(Id, TextKind, &mut String)> {
        let has = context.memory(|memory| memory.focused())?;
        [
            (EMAIL, TextKind::Email, &mut self.email),
            (NAME, TextKind::Username, &mut self.name),
            (PASSWORD, TextKind::Password, &mut self.password),
        ]
        .into_iter()
        .map(|(id, kind, words)| (Id::unique(id), kind, words))
        .find(|(id, ..)| *id == has)
    }

    /// The same as a keyboard that keeps the text itself is told of it: the box, what it is
    /// for, its words and where the caret is.
    pub fn typed(&mut self, context: &egui::Context) -> Option<(Id, TextKind, Typed)> {
        let (id, kind, words) = self.focused(context)?;
        let range = TextEditState::load(context, id).and_then(|state| state.cursor.char_range());
        let place = |at: CCursor| byte_index_from_char_index(words, at.index).0;
        let caret = range.map_or(words.len(), |range| place(range.primary));
        let other = range.map_or(caret, |range| place(range.secondary));
        let typed = Typed {
            text: words.clone(),
            caret,
            anchor: (other != caret).then_some(other),
            composing: None,
        };
        Some((id, kind, typed))
    }

    /// Takes what such a keyboard made of them.
    pub fn take(&mut self, context: &egui::Context, typed: &Typed) {
        let Some((id, _, words)) = self.focused(context) else {
            return;
        };
        typed.text.clone_into(words);
        let place = |at: usize| CCursor::new(char_index_from_byte_index(words, ByteIndex(at)));
        let caret = place(typed.caret);
        let other = typed.anchor.map_or(caret, place);
        let mut state = TextEditState::load(context, id).unwrap_or_default();
        let range = CCursorRange::two(other, caret);
        state.cursor.set_char_range(Some(range));
        state.store(context, id);
    }
}

impl Form {
    /// What is typed, if the box that has the keyboard is at this place.
    pub fn typed_at(&mut self, context: &egui::Context, at: [f32; 2]) -> Option<Typed> {
        let (id, _, typed) = self.typed(context)?;
        let box_of = context.read_response(id)?.rect;
        box_of.contains(at.into()).then_some(typed)
    }

    /// Whether what is typed in the box that has the keyboard is not shown.
    pub fn is_hidden(&mut self, context: &egui::Context) -> bool {
        let focused = self.focused(context);
        focused.is_some_and(|(_, kind, _)| kind.is_secret())
    }

    /// Makes an edit of the box that has the keyboard.
    pub fn edit(&mut self, context: &egui::Context, edit: Edit) {
        let Some((_, _, now)) = self.typed(context) else {
            return;
        };
        let from = now.anchor.unwrap_or(now.caret);
        let selected = from.min(now.caret)..from.max(now.caret);
        let put = |new: &str| {
            let caret = selected.start + new.len();
            let mut text = now.text.clone();
            text.replace_range(selected.clone(), new);
            Typed {
                text,
                caret,
                ..Typed::default()
            }
        };
        let edited = match edit {
            Edit::Select(from, to) => Typed {
                caret: to,
                anchor: Some(from),
                ..now
            },
            Edit::Cut => put(""),
            // A box of one line.
            Edit::Paste(new) | Edit::Commit(new) => put(new
                .trim_end_matches(['\r', '\n'])
                .replace(['\r', '\n'], " ")
                .as_str()),
            Edit::Whole(typed) => typed,
            Edit::Word(_) | Edit::Compose { .. } => return,
        };
        self.take(context, &edited);
    }
}

/// What the screen shows.
pub enum Shown<'a> {
    /// The ways to log in, with why the last try failed, if it did.
    Choosing(&'a str),
    /// Waiting for the identity role, with what for.
    Busy(&'a str),
    /// What is lost with the player's account, and how they have it deleted.
    Deleting {
        /// Why the last try failed, if it did.
        notice: &'a str,
        /// Whether they are a guest, whom this machine alone proves.
        guest: bool,
        /// Whether nobody goes on with it once the game is closed.
        alone: bool,
    },
    /// Waiting for the player to come back from this provider's page.
    Away(&'a str),
    /// Waiting for the player to pick a Google account from what the system shows.
    Picking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Logs in with the form, or makes the account it is of.
    Email,
    Steam,
    Google,
    Guest,
    /// Gives up a provider's page.
    Cancel,
    /// Has the guest deleted.
    Delete,
    /// Keeps the account, and goes back to the game.
    Keep,
}

/// A part of the screen, top to bottom.
enum Row {
    Text(std::sync::Arc<egui::Galley>),
    Gap(f32),
    Email,
    Name,
    Password,
    Submit,
    Or,
    Steam,
    Google,
    Guest,
    Cancel,
    Delete,
    Keep,
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Text(galley) => galley.size().y,
            Row::Gap(gap) => *gap,
            Row::Or => 18.0,
            Row::Steam => STEAM_SIZE.y,
            Row::Google => GOOGLE_SIZE.y,
            _ => HIGH,
        }
    }
}

/// Draws the screen over the whole of `ui`; `name` is the game's, and a keyboard covers all
/// from `covered` down. Returns what the player chose.
pub fn draw(
    ui: &mut egui::Ui,
    covered: Option<f32>,
    name: &str,
    logins: &Logins,
    shown: &Shown,
    form: &mut Form,
) -> Option<Choice> {
    if let Some(next) = form.next.take() {
        ui.memory_mut(|memory| memory.request_focus(Id::unique(next)));
    }
    let whole = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(whole, CornerRadius::ZERO, BACKGROUND);
    let text =
        |words: &str, size: f32, colour| screen::centred(&painter, whole, words, size, colour);
    let mut rows = vec![Row::Text(text(name, 28.0, TEXT)), Row::Gap(18.0)];
    match shown {
        Shown::Busy(words) => rows.push(Row::Text(text(words, 16.0, QUIET))),
        Shown::Away(provider) => {
            let words = format!("Finish signing in to {provider} in your browser.");
            rows.push(Row::Text(text(&words, 16.0, QUIET)));
            rows.extend([Row::Gap(18.0), Row::Cancel]);
        }
        Shown::Picking => {
            rows.push(Row::Text(text("Choose a Google account.", 16.0, QUIET)));
            rows.extend([Row::Gap(18.0), Row::Cancel]);
        }
        Shown::Choosing(notice) | Shown::Deleting { notice, .. } => {
            if let Shown::Deleting { guest, alone, .. } = shown {
                let monthly = match alone {
                    false => "A subscription is cancelled.",
                    true => {
                        "A subscription is cancelled as soon as this game is online: if you are \
                         not now, start it again once you are, before you remove it. Or cancel \
                         it where you pay for it."
                    }
                };
                let lost = format!(
                    "This deletes your account in {name} for good: your name, how you log in, \
                     and what the game saved of you, such as your progress and what you \
                     bought. {monthly} No money is given back, and it cannot be undone."
                );
                rows.push(Row::Text(text("Delete your account?", 20.0, TEXT)));
                rows.push(Row::Gap(12.0));
                rows.push(Row::Text(text(&lost, 16.0, QUIET)));
                rows.push(Row::Gap(12.0));
                if !guest {
                    let again = "To delete it, log in once more.";
                    rows.push(Row::Text(text(again, 16.0, TEXT)));
                    rows.push(Row::Gap(12.0));
                }
            }
            if !notice.is_empty() {
                rows.push(Row::Text(text(
                    notice,
                    15.0,
                    FAULT.lerp_to_gamma(Color32::WHITE, 0.35),
                )));
                rows.push(Row::Gap(14.0));
            }
            match shown {
                Shown::Deleting { guest: true, .. } => rows.push(Row::Delete),
                Shown::Deleting { .. } => to_delete(logins, &mut rows),
                _ => choices(logins, form.registering, &mut rows),
            }
            if matches!(shown, Shown::Deleting { .. }) {
                rows.extend([Row::Gap(18.0), Row::Keep]);
            }
        }
    }

    let height: f32 = rows.iter().map(Row::height).sum();
    // A window with no room for it all shows its top.
    let mut top = (whole.center().y - height / 2.0).max(whole.top() + 8.0);
    // The box that is typed in is shown above a keyboard that would cover it.
    if let (Some(from), Some(bottom)) = (covered, bottom_of_focused(ui, &rows)) {
        top -= (top + bottom + 8.0 - from).max(0.0);
    }
    let middle = whole.center().x;
    let mut choice = None;
    let mut entered = false;
    for row in rows {
        let high = row.height();
        let centre = Pos2::new(middle, top + high / 2.0);
        let line = Rect::from_center_size(centre, Vec2::new(WIDE, high));
        match row {
            Row::Gap(_) => {}
            Row::Text(galley) => painter.galley(Pos2::new(middle, top), galley, TEXT),
            Row::Email => {
                let edit = field(ui, line, EMAIL, "Email", &mut form.email, false);
                if std::mem::take(&mut form.fresh) {
                    edit.request_focus();
                }
                let next = if form.registering { NAME } else { PASSWORD };
                entered |= enters(ui, &edit) && !form.goes_on(next);
            }
            Row::Name => {
                let edit = field(ui, line, NAME, "User name", &mut form.name, false);
                entered |= enters(ui, &edit) && !form.goes_on(PASSWORD);
            }
            Row::Password => {
                let words = &mut form.password;
                let edit = field(ui, line, PASSWORD, "Password", words, true);
                entered |= enters(ui, &edit);
            }
            Row::Submit => {
                let half = Vec2::new((WIDE - GAP) / 2.0, HIGH);
                let left = Rect::from_min_size(line.min, half);
                let right = left.translate(Vec2::new(half.x + GAP, 0.0));
                let (does, other) = match form.registering {
                    true => ("Register", "Back"),
                    false => ("Login", "Register"),
                };
                if button(ui, left, "login-submit", does, ACCENT) || entered {
                    choice = Some(Choice::Email);
                }
                if button(ui, right, "login-other", other, TRACK) {
                    form.registering = !form.registering;
                    form.fresh = true;
                }
            }
            Row::Or => {
                painter.text(
                    centre,
                    Align2::CENTER_CENTER,
                    "or",
                    FontId::proportional(14.0),
                    DETAIL,
                );
                for side in [-1.0, 1.0] {
                    let from = centre + Vec2::new(side * 20.0, 0.0);
                    let to = centre + Vec2::new(side * WIDE / 2.0, 0.0);
                    painter.line_segment([from, to], Stroke::new(1.0, TRACK));
                }
            }
            Row::Steam => {
                let rect = Rect::from_center_size(centre, STEAM_SIZE);
                if picture(ui, rect, "login-steam", STEAM) {
                    choice = Some(Choice::Steam);
                }
            }
            Row::Google => {
                let rect = Rect::from_center_size(centre, GOOGLE_SIZE);
                if picture(ui, rect, "login-google", GOOGLE) {
                    choice = Some(Choice::Google);
                }
            }
            Row::Guest | Row::Cancel | Row::Delete | Row::Keep => {
                let by_form = matches!(shown, Shown::Deleting { guest: false, .. });
                let (id, words, chosen) = match row {
                    Row::Guest => ("login-guest", "Play as guest", Choice::Guest),
                    Row::Delete if by_form => ("login-delete", "Delete account", Choice::Email),
                    Row::Delete => ("login-delete", "Delete account", Choice::Delete),
                    Row::Keep => ("login-keep", "Keep my account", Choice::Keep),
                    _ => ("login-cancel", "Cancel", Choice::Cancel),
                };
                let deletes = matches!(row, Row::Delete);
                let fill = if deletes { FAULT } else { TRACK };
                let rect = Rect::from_center_size(centre, Vec2::new(180.0, HIGH));
                if button(ui, rect, id, words, fill) || deletes && by_form && entered {
                    choice = Some(chosen);
                }
            }
        }
        top += high;
    }
    choice
}

/// How far below the first row the one with the box that has the keyboard ends.
fn bottom_of_focused(ui: &egui::Ui, rows: &[Row]) -> Option<f32> {
    let has = ui.memory(|memory| memory.focused())?;
    let mut bottom = 0.0;
    for row in rows {
        bottom += row.height();
        let id = match row {
            Row::Email => EMAIL,
            Row::Name => NAME,
            Row::Password => PASSWORD,
            _ => continue,
        };
        if Id::unique(id) == has {
            return Some(bottom);
        }
    }
    None
}

/// The rows of the ways to show whose the account is. A guest has none.
fn to_delete(logins: &Logins, rows: &mut Vec<Row>) {
    if logins.email {
        rows.extend([Row::Email, Row::Gap(GAP), Row::Password, Row::Gap(GAP)]);
        rows.push(Row::Delete);
    }
    others(logins, false, rows);
}

/// The rows of the ways a game has.
fn choices(logins: &Logins, registering: bool, rows: &mut Vec<Row>) {
    if logins.email {
        rows.extend([Row::Email, Row::Gap(GAP)]);
        if registering {
            rows.extend([Row::Name, Row::Gap(GAP)]);
        }
        rows.extend([Row::Password, Row::Gap(GAP), Row::Submit]);
        // The other ways are behind **Back** while an account is made.
        if registering {
            return;
        }
    }
    others(logins, logins.guest, rows);
}

/// The ways that are one button, under the form if there is one.
fn others(logins: &Logins, guest: bool, rows: &mut Vec<Row>) {
    let others = [
        (logins.steam, Row::Steam),
        (logins.google, Row::Google),
        (guest, Row::Guest),
    ];
    let mut before = logins.email;
    for (index, row) in others
        .into_iter()
        .filter_map(|(has, row)| has.then_some(row))
        .enumerate()
    {
        if index == 0 && before {
            rows.extend([Row::Gap(14.0), Row::Or, Row::Gap(14.0)]);
        } else if before {
            rows.push(Row::Gap(GAP));
        }
        rows.push(row);
        before = true;
    }
}

/// A box to type in, with `hint` in it while it is empty.
fn field(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    hint: &str,
    words: &mut String,
    hidden: bool,
) -> egui::Response {
    let edit = TextEdit::singleline(words)
        .id(Id::unique(id))
        .hint_text(egui::RichText::new(hint).size(16.0).color(DETAIL))
        .password(hidden)
        .char_limit(254)
        .font(FontId::proportional(16.0))
        .text_color(TEXT)
        .background_color(TRACK)
        .margin(egui::Margin::symmetric(10, 8));
    ui.put(rect, edit)
}

/// Whether Enter was pressed in a box.
fn enters(ui: &egui::Ui, edit: &egui::Response) -> bool {
    edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
}

/// One of our own buttons. Whether it was pressed.
fn button(ui: &mut egui::Ui, rect: Rect, id: &str, words: &str, fill: Color32) -> bool {
    let response = ui.interact(rect, Id::unique(id), Sense::click());
    screen::draw_button(ui, rect, words, fill, &response);
    outline(ui, rect, &response);
    response.clicked()
}

/// A provider's button, as the provider drew it. Whether it was pressed.
fn picture(ui: &mut egui::Ui, rect: Rect, id: &str, png: &[u8]) -> bool {
    let response = ui.interact(rect, Id::unique(id), Sense::click());
    let decoded = |_| {
        let image = decode_png(png).ok()?;
        let size = [image.width as usize, image.height as usize];
        Some(egui::ColorImage::from_rgba_unmultiplied(size, &image.rgba))
    };
    if let Some(texture) = ui::picture(ui.ctx(), id, 0, decoded) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    }
    outline(ui, rect, &response);
    response.clicked()
}

/// A line round what has the keyboard.
fn outline(ui: &egui::Ui, rect: Rect, response: &egui::Response) {
    if response.has_focus() {
        let round = CornerRadius::same(6);
        let stroke = Stroke::new(2.0, ACCENT.lerp_to_gamma(Color32::WHITE, 0.4));
        ui.painter()
            .rect_stroke(rect.expand(3.0), round, stroke, StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, PointerButton, RawInput};

    use super::*;

    const SIZE: Vec2 = Vec2::new(1280.0, 720.0);

    /// The screen drawn once for each of `turns`, with what is heard in it.
    fn run(logins: &Logins, shown: &Shown, form: &mut Form, turns: Vec<Vec<Event>>) -> Vec<Choice> {
        let context = egui::Context::default();
        let mut chosen = Vec::new();
        for events in turns {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                events,
                focused: true,
                ..Default::default()
            };
            let mut full = context.run_ui(input, |ui| {
                chosen.extend(draw(ui, None, "Game", logins, shown, form));
            });
            full.textures_delta.clear();
        }
        chosen
    }

    fn click(at: Pos2) -> Vec<Vec<Event>> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![
            vec![Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ]
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    fn only(change: impl Fn(&mut Logins)) -> Logins {
        let mut logins = Logins {
            guest: false,
            ..Logins::default()
        };
        change(&mut logins);
        logins
    }

    /// What is chosen by clicking down the middle of the screen, top to bottom.
    fn down_the_middle(logins: &Logins, shown: &Shown) -> Vec<Choice> {
        let mut all = Vec::new();
        for y in (0..720).step_by(6) {
            let at = Pos2::new(640.0 - 40.0, y as f32);
            all.extend(run(logins, shown, &mut Form::default(), click(at)));
        }
        all.dedup();
        all
    }

    #[test]
    fn it_has_exactly_the_ways_the_game_has() {
        let shown = Shown::Choosing("");
        let every = Logins {
            steam: true,
            google: true,
            email: true,
            ..Logins::default()
        };
        assert_eq!(
            down_the_middle(&every, &shown),
            [Choice::Email, Choice::Steam, Choice::Google, Choice::Guest]
        );
        let steam = only(|logins| logins.steam = true);
        assert_eq!(down_the_middle(&steam, &shown), [Choice::Steam]);
        let two = only(|logins| (logins.google, logins.guest) = (true, true));
        assert_eq!(
            down_the_middle(
                &two,
                &Shown::Choosing("The email or the password is wrong.")
            ),
            [Choice::Google, Choice::Guest]
        );
        assert_eq!(down_the_middle(&every, &Shown::Busy("")), []);
        assert_eq!(
            down_the_middle(&every, &Shown::Away("Steam")),
            [Choice::Cancel]
        );
    }

    #[test]
    fn an_account_is_deleted_by_showing_whose_it_is_and_a_guest_by_one_button() {
        let every = Logins {
            steam: true,
            google: true,
            email: true,
            ..Logins::default()
        };
        let shown = |guest| Shown::Deleting {
            notice: "",
            guest,
            alone: false,
        };
        assert_eq!(
            down_the_middle(&every, &shown(false)),
            [Choice::Email, Choice::Steam, Choice::Google, Choice::Keep]
        );
        assert_eq!(
            down_the_middle(&every, &shown(true)),
            [Choice::Delete, Choice::Keep]
        );
    }

    #[test]
    fn an_email_and_a_password_are_typed_and_entered() {
        let email = only(|logins| logins.email = true);
        let mut form = Form::default();
        let typed = |text: &str| vec![Event::Text(text.to_owned())];
        let turns = vec![
            vec![],
            typed("ada@example.com"),
            vec![key(Key::Tab)],
            typed("correct horse"),
            vec![key(Key::Enter)],
        ];
        let chosen = run(&email, &Shown::Choosing(""), &mut form, turns);
        assert_eq!(chosen, [Choice::Email]);
        assert_eq!(form.email, "ada@example.com");
        assert_eq!(form.password, "correct horse");
        assert!(!form.registering);
    }

    #[test]
    fn enter_goes_on_to_a_password_not_yet_typed() {
        let logins = only(|logins| logins.email = true);
        let mut form = Form::default();
        let text = |words: &str| Event::Text(words.to_owned());
        let turns = vec![
            vec![],
            vec![text("a@b.c")],
            vec![key(Key::Enter)],
            vec![text("secret12")],
        ];
        let chosen = run(&logins, &Shown::Choosing(""), &mut form, turns);
        assert!(chosen.is_empty());
        assert_eq!((&*form.email, &*form.password), ("a@b.c", "secret12"));
    }

    #[test]
    fn a_keyboard_that_keeps_the_text_types_in_the_box_above_it() {
        let email = only(|logins| logins.email = true);
        let mut form = Form::default();
        let context = egui::Context::default();
        let turn = |form: &mut Form, events, covered| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                events,
                focused: true,
                ..Default::default()
            };
            let mut full = context.run_ui(input, |ui| {
                draw(ui, covered, "Game", &email, &Shown::Choosing(""), form);
            });
            full.textures_delta.clear();
        };
        turn(&mut form, vec![], None);
        turn(&mut form, vec![], None);
        let typed = Typed {
            text: "ada@é".to_owned(),
            caret: 4,
            ..Typed::default()
        };
        form.take(&context, &typed);
        turn(&mut form, vec![], None);
        assert_eq!(form.email, "ada@é");
        let (id, kind, now) = form.typed(&context).unwrap();
        assert_eq!((kind, now), (TextKind::Email, typed));
        // Under a keyboard that covers nearly all, the box is above it.
        let at = |context: &egui::Context| context.read_response(id).unwrap().rect;
        assert!(at(&context).bottom() > 200.0);
        turn(&mut form, vec![], Some(200.0));
        turn(&mut form, vec![], Some(200.0));
        assert!(at(&context).bottom() <= 193.0, "{:?}", at(&context));
    }

    #[test]
    fn the_systems_menu_edits_the_box_that_is_typed_in() {
        let email = only(|logins| logins.email = true);
        let (mut form, context) = (Form::default(), egui::Context::default());
        form.email = "ada lovelace".to_owned();
        let turn = |form: &mut Form| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                focused: true,
                ..Default::default()
            };
            let mut full = context.run_ui(input, |ui| {
                draw(ui, None, "Game", &email, &Shown::Choosing(""), form);
            });
            full.textures_delta.clear();
        };
        turn(&mut form);
        turn(&mut form);
        let (id, ..) = form.typed(&context).unwrap();
        let middle = context.read_response(id).unwrap().rect.center();
        assert!(form.typed_at(&context, middle.into()).is_some());
        assert_eq!(form.typed_at(&context, [1.0, 1.0]), None);
        assert!(!form.is_hidden(&context));
        form.edit(&context, Edit::Select(0, 4));
        let typed = form.typed(&context).unwrap().2;
        assert_eq!((typed.anchor, typed.caret), (Some(0), 4));
        form.edit(&context, Edit::Cut);
        assert_eq!(form.email, "lovelace");
        form.edit(&context, Edit::Paste("a\r\nb ".to_owned()));
        // One line of it, as the box has one.
        assert_eq!(form.email, "a  b lovelace");
        assert_eq!(form.typed(&context).unwrap().2.caret, 5);
    }

    #[test]
    fn register_asks_for_a_name_and_back_returns() {
        let logins = Logins {
            email: true,
            ..Logins::default()
        };
        let mut form = Form::default();
        let shown = Shown::Choosing("");
        // On the right half, beside the middle, is only the second button of the form.
        let other = |form: &mut Form| {
            let before = form.registering;
            for y in (0..720).step_by(6) {
                run(&logins, &shown, form, click(Pos2::new(780.0, y as f32)));
                if form.registering != before {
                    break;
                }
            }
        };
        other(&mut form);
        assert!(form.registering);
        let turns = vec![
            vec![],
            vec![Event::Text("a@b.c".to_owned()), key(Key::Tab)],
            vec![Event::Text("Ada".to_owned())],
        ];
        run(&logins, &shown, &mut form, turns);
        assert_eq!((form.email.as_str(), form.name.as_str()), ("a@b.c", "Ada"));
        other(&mut form);
        assert!(!form.registering);
    }

    #[test]
    fn the_providers_buttons_keep_their_shape() {
        for (png, size) in [(STEAM, STEAM_SIZE), (GOOGLE, GOOGLE_SIZE)] {
            let image = decode_png(png).unwrap();
            let shape = image.width as f32 / image.height as f32;
            assert!((shape - size.x / size.y).abs() < 0.01);
        }
    }
}
