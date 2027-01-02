//! The login screen in the window: shown once the game's files have come, until the player
//! has a login to join with; logging off, which comes back to it; and deleting the account,
//! which is done on it.

use placewright_gui::{ReturnKey, TextKind};
use placewright_roles::{EnterAs, LoginAsk, LoginReply};
use placewright_script::{InputEvent, MouseButton};
use placewright_simulation::pace::Pace;
use placewright_view::empty_frame;
use placewright_view::join::{AnswerWait, Step};
use winit::event::KeyEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::CursorIcon;

use super::app::{App, Phase};
use super::view::capture;
use crate::dev::replay::{Action, Loss};
use crate::machine::hand::{self, Like};
use crate::machine::program::IN_HAND;
use crate::screens::login::{self, Choice};
use crate::screens::ui::Ui;
use crate::session::game::Game;
use crate::session::join::{reach_words, Join};
use crate::session::login::{Ended, Leaver, LogIn};

/// How long a run that ends waits to hear that a session has ended.
const SIGN_OFF_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

impl App {
    /// Asks the coordinator how its players log in and whether the game has a chat, which its host may have changed since
    /// this game was built.
    pub fn begin(&mut self) -> Phase {
        self.coordinator.ask_login(LoginAsk::Ways);
        Phase::Asking(AnswerWait::from(self.clock.seconds()))
    }

    /// Waits for the ways to log in, then goes on to log in or to join.
    pub fn asking(&mut self, wait: AnswerWait) -> Phase {
        match self.coordinator.poll_login() {
            Some(Ok(LoginReply::Ways(logins, host))) => {
                if let Err(words) = self.login.offer(logins) {
                    return self.failed(words, None);
                }
                if let Some(chat) = host.chat {
                    self.setup.options.chat = chat;
                }
                return self.log_in_or_join();
            }
            Some(Err(words)) => return self.failed(reach_words(&words), None),
            // The answer to something asked before a retry.
            Some(Ok(_)) | None => {}
        }
        if let Err(words) = wait.look(self.clock.seconds(), None) {
            return self.failed(words, None);
        }
        self.draw_loading(Step::Joining, None, &empty_frame());
        self.hidden_turn();
        Phase::Asking(wait)
    }

    /// Starts to join, or, in a game with a login screen whose player has no login, waits
    /// for the game's files and shows it.
    fn log_in_or_join(&mut self) -> Phase {
        let entry = match self.login.logins.has_screen() {
            true => self.login.entry(),
            false => Some(EnterAs::Guest),
        };
        let Some(entry) = entry else {
            return Phase::Readying;
        };
        self.coordinator.enter_as(entry);
        let now = self.clock.seconds();
        let target = self.setup.target;
        let join = Join::start(&mut *self.coordinator, target.game, target.place, now);
        Phase::Joining(Box::new(join))
    }

    /// Waits for the game's files before the login screen, which comes after the loading
    /// screen.
    pub fn readying(&mut self) -> Phase {
        match self.content() {
            Err(words) => self.failed(words, None),
            Ok(true) => self.show_login(""),
            Ok(false) => {
                self.draw_loading(Step::LoadingFiles, None, &empty_frame());
                self.hidden_turn();
                Phase::Readying
            }
        }
    }

    /// The login screen, with why it is shown if it was not for want of a login.
    fn show_login(&mut self, notice: &str) -> Phase {
        self.take_loading_screenshot(&empty_frame());
        self.timings.mark("showed the login screen");
        Phase::LogIn(Box::new(LogIn::new(notice)))
    }

    /// The fault of a join that failed; or, where it did because the player's session has
    /// ended, the login screen again.
    pub fn join_failed(&mut self, words: String) -> Phase {
        if self.login.logins.has_screen() && self.coordinator.session_ended() {
            self.login.forget();
            self.show_login(&words)
        } else {
            self.failed(words, None)
        }
    }

    /// One frame of the login screen.
    pub fn logging_in(&mut self, mut log_in: Box<LogIn>, event_loop: &ActiveEventLoop) -> Phase {
        let now = self.opened.elapsed().as_secs_f64();
        let time = match self.login_replay.is_some() && self.setup.hidden {
            // Recorded input counts the frames that wait for the player, however long each
            // takes.
            true if log_in.waits_for_player() => self.login_time + Pace::step_length(),
            true => self.login_time,
            false => now,
        };
        self.login_time = time;
        let (mut shots, mut close) = self.replay_login();
        if self.signing_off {
            self.hear_sign_off();
        }
        let game = self.setup.target.game;
        let mut entry = None;
        if !self.signing_off {
            entry = log_in.turn(&mut self.login, &mut *self.coordinator, game, now);
        }
        let choice = self.draw_login(&mut log_in, time);
        if let (None, Some(choice)) = (&entry, choice) {
            entry = log_in.chosen(choice, &mut self.login, &mut *self.coordinator, game);
        }
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            close |= *left == 0;
        }
        if close {
            shots.extend(self.setup.screenshot.clone());
        }
        if let Some(view) = self.view.as_mut() {
            for path in &shots {
                if let Err(error) = capture(view.renderer.as_mut(), &empty_frame(), path) {
                    self.failure = Some((error, false));
                    close = true;
                }
            }
        }
        if close {
            event_loop.exit();
            return Phase::LogIn(log_in);
        }
        match log_in.ended() {
            Some(Ended::Deleted) => {
                self.login.forget();
                self.timings.mark("deleted the account");
                return self.show_login("Your account was deleted.");
            }
            // Back into the game with the login they had.
            Some(Ended::Kept) => {
                self.screen_goes();
                return self.log_in_or_join();
            }
            None => {}
        }
        let Some(entry) = entry else {
            self.hidden_turn();
            return Phase::LogIn(log_in);
        };
        self.login.keep(entry);
        self.timings.mark("logged in");
        self.screen_goes();
        self.log_in_or_join()
    }

    /// Gives the window back to the game after the login screen.
    fn screen_goes(&mut self) {
        if let Some(view) = &mut self.view {
            view.ui.forget();
            // The player may still be looking at the browser.
            if !self.setup.hidden {
                self.keyboard.ask_keyboard(&view.window, false);
                view.window.focus_window();
            }
        }
    }

    fn draw_login(&mut self, log_in: &mut LogIn, time: f64) -> Option<Choice> {
        let logins = &self.login.logins;
        let view = self.view.as_mut()?;
        let size = view.size();
        let name = &self.setup.name;
        let (shown, form) = log_in.shown();
        if let Some(typed) = self.keyboard.take_typed() {
            form.take(view.ui.context(), &typed);
        }
        let was = form.typed(view.ui.context()).map(|(id, ..)| id);
        let covered = Some(hand::covered()).filter(|covered| *covered > 0.0);
        let covered = covered
            .map(|covered| (size[1] as f32 - covered * view.share).max(0.0) / view.ui.scale());
        let typed = view.ui.is_typed_in();
        let tapped = view.ui.take_tapped();
        let choice = view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
            login::draw(ui, covered, name, logins, &shown, form)
        });
        if let (Some(text), Some(clipboard)) = (view.ui.take_copied(), &mut self.clipboard) {
            clipboard.put(&text, false);
        }
        let now = form.typed(view.ui.context());
        let fresh = now.as_ref().map(|(id, ..)| *id) != was;
        let now = now.map(|(_, kind, typed)| (like(kind), typed));
        if self.keyboard.serve_screen(now.filter(|_| IN_HAND), fresh) {
            // The player put the keyboard away.
            view.ui.key(egui::Key::Escape);
        }
        // A finger has no keyboard of its own.
        let types = view.ui.is_typed_in();
        // A tap in the box that is typed in already brings it back.
        let asks = types != typed || types && (fresh || tapped);
        if asks && (!types || view.ui.is_touched()) {
            self.keyboard.ask_keyboard(&view.window, types);
        }
        view.renderer.render(&empty_frame());
        choice
    }

    /// Takes in a key while the login screen is shown.
    pub fn login_key(&mut self, event: &KeyEvent) {
        let clipboard = &mut self.clipboard;
        if let Some(view) = &mut self.view {
            view.ui.key_event(event, || clipboard.as_mut()?.text());
        }
    }

    /// Delivers the recorded input that is due on the login screen. Returns the pictures to
    /// take, and whether the run is to end.
    fn replay_login(&mut self) -> (Vec<String>, bool) {
        let (mut shots, mut close) = (Vec::new(), false);
        let (Some(replay), Some(view)) = (&mut self.login_replay, &mut self.view) else {
            return (shots, close);
        };
        for action in replay.due(self.login_time) {
            match action {
                Action::Input(event) => hear(&mut view.ui, &event),
                Action::Pointer { to, .. } => view.ui.pointer_moved(to),
                Action::Text(text) => view.ui.text(&text),
                Action::Screenshot(path) => shots.push(path),
                Action::Print(words) => self.timings.say(&words),
                Action::Timings(label) => self.timings.sum_up(label),
                // No world is drawn here.
                Action::Quality(..) => {}
                Action::Lose(how) => {
                    self.loses_again |= how == Loss::Again;
                    view.renderer.lose(how == Loss::Panic);
                }
                // It is a game that is left.
                Action::Leave(_) => {}
                Action::Crash => panic!("the recorded input asked for a crash"),
                Action::Close => close = true,
            }
        }
        (shots, close)
    }

    /// Logs the player off: the session is ended, the login forgotten and the game left,
    /// for the login screen.
    pub fn log_off(&mut self, game: Game) -> Phase {
        if let Some(EnterAs::Session(token)) = self.login.forget() {
            self.coordinator.ask_login(LoginAsk::SignOff(token));
            self.signing_off = true;
        }
        self.leave_for_screen(game);
        self.show_login("")
    }

    /// Leaves the game for the screen where the player deletes their account. What the game
    /// saves of them as they leave is then saved before it is erased.
    pub fn ask_to_delete(&mut self, game: Game) -> Phase {
        let session =
            self.login.logins.has_screen() && matches!(self.login.entry, Some(EnterAs::Session(_)));
        let leaver = Leaver {
            user: game.user,
            guest: !session,
            alone: self.stands_alone,
        };
        self.leave_for_screen(game);
        Phase::LogIn(Box::new(LogIn::deleting(leaver)))
    }

    fn leave_for_screen(&mut self, game: Game) {
        self.close_menu();
        self.draw_loading(Step::Joining, None, &empty_frame());
        self.leave(game);
        if let Some(view) = &mut self.view {
            // The pointer and the keyboard are the screen's, whatever the game made of them.
            view.hold_pointer(false);
            view.window.set_cursor_visible(true);
            view.window.set_cursor(CursorIcon::Default);
            view.window.set_ime_allowed(false);
            view.ui.forget();
        }
    }

    /// Takes the answer to a session's end, if it has come.
    fn hear_sign_off(&mut self) {
        if let Some(answer) = self.coordinator.poll_login() {
            self.signing_off = false;
            if let Err(error) = answer {
                eprintln!("placewright-player: the login was not ended on the server: {error}");
            }
        }
    }

    /// Waits a little, as the run ends, for the answer to a session's end.
    pub fn finish_sign_off(&mut self) {
        let began = std::time::Instant::now();
        while self.signing_off && began.elapsed() < SIGN_OFF_WAIT {
            self.hear_sign_off();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

/// What a box of the screen asks of a keyboard.
fn like(kind: TextKind) -> Like {
    Like {
        kind,
        return_key: ReturnKey::Done,
        multi_line: false,
    }
}

/// An event of recorded input, for the screen.
fn hear(ui: &mut Ui, event: &InputEvent) {
    match event {
        InputEvent::MouseMove { delta, .. } => ui.pointer_moved_by(*delta),
        InputEvent::MouseButtonDown(MouseButton::Left) => ui.pointer_button(true),
        InputEvent::MouseButtonUp(MouseButton::Left) => ui.pointer_button(false),
        InputEvent::KeyDown(key) => {
            let name = match key.name() {
                "Return" => "Enter",
                name => name,
            };
            if let Some(key) = egui::Key::from_name(name) {
                ui.key(key);
            }
        }
        _ => {}
    }
}
