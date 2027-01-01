//! Recorded input for checks: a file of timed events that the window delivers as if
//! a person had made them, so a run with no person at the keyboard can walk, turn
//! the camera, take pictures and close.
//!
//! One event a line: the simulated second it is due at, counted from when the world is
//! shown, then what happens. The count stands still while a teleport's loading screen is
//! up and goes on in the next place, and while a lost graphics device is made again.
//!
//! ```text
//! # A comment.
//! 0.5 key down W
//! 1.5 key up W
//! 1.5 button down Right
//! 1.6 move 200 -40
//! 1.7 button up Right
//! 1.8 pointer 640 290
//! 1.9 click 640 290
//! 2.0 drag 200 300 500 300 0.5
//! 2.6 wheel 3
//! 2.2 text Hello there
//! 2.3 touch began 1 200 550
//! 2.4 touch moved 1 200 420
//! 2.5 touch ended 1 200 420
//! 2.5 pad connected Xbox
//! 2.6 pad stick Thumbstick1 0 1
//! 2.7 pad button ButtonR2 0.5
//! 2.5 screenshot target/walk.png
//! 2.5 print walked
//! 2.5 timings the walk
//! 3.0 close
//! ```
//!
//! A line that begins with `login` is for the login screen, of a game that has one: its
//! second is counted over the frames in which that screen waits for the player, each time
//! it is shown. It hears `move`, `pointer`, `click`,
//! `drag`, `button`, `text`, `key`, `screenshot`, `print` and `close`.
//!
//! ```text
//! login 0.5 text ada@example.com
//! login 0.6 key down Tab
//! ```
//!
//! A key is named as its `KeyCode` item and a button is `Left`, `Right` or `Middle`.
//! `move` is in pixels, to the right and down. `pointer` puts the mouse pointer at a pixel
//! of the window. `click` puts it there, presses the left button a frame later and lets go
//! a frame after that. `drag` presses at the first pixel and lets go at the second, on the
//! way for so many seconds. A line that uses the mouse waits for a click or drag before it
//! to be over. `wheel` is in notches, away from the
//! user. `text` types the rest of its line. `touch` is a finger by its number, `began`,
//! `moved`, `ended` or `cancelled` at a pixel; `touchscreen` says the game is played by
//! touch, with no keyboard or mouse. `pad` is the first gamepad, `connected` as `Plain`,
//! `Xbox` or `PlayStation`, or `disconnected`; a stick and a button are named as their
//! `KeyCode` items, a stick with how far it is to the right and up, and a button with how
//! far it is down, from 0 to 1. `screenshot` writes the frame drawn at that moment to a PNG file,
//! `print` writes the rest of its line and the frame's number to standard error, `timings`
//! sums up the frames of play since the last such line under the label the rest of its line
//! gives, in a run with `--timings`, `quality` has the world drawn from then on as `--quality`
//! does, and at the share after it as `--resolution` does, `lose` loses the graphics device
//! as a driver that resets does, `lose panic` has the drawing panic as well as it may then,
//! `lose again` loses each one made after it too, as soon as it is there, `leave` has the
//! player leave the app for so many seconds, as on a phone, `crash` has the
//! program panic, to see what its log says of that, and `close` ends the run.

use std::time::Duration;

use placewright_core::input::{Devices, PadButton, PadKind, Stick, TouchPhase};
use placewright_render::Quality;
use placewright_script::{InputEvent, Key, MouseButton};
use placewright_simulation::pace::Pace;
use placewright_view::{Display, Mouse};

use crate::startup::options::share_drawn;

/// How the graphics device is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    /// The device tells of it.
    Once,
    /// The drawing panics.
    Panic,
    /// The device tells of it, and so does each made after it, as soon as it is there.
    Again,
}

/// What the window is to do in a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// An event for the runtime. A `MouseMove` holds only the movement: the window
    /// adds where the pointer is.
    Input(InputEvent),
    /// The mouse pointer goes to `to`, from where the recording last put it: pixels of
    /// the window. See [`point`].
    Pointer {
        to: [f32; 2],
        from: Option<[f32; 2]>,
    },
    /// These characters are typed.
    Text(String),
    /// Write the frame to this file.
    Screenshot(String),
    /// Write these words and the frame's number to standard error.
    Print(String),
    /// Sum up under this label what the frames of play cost since the last were.
    Timings(String),
    /// Draw the world at this quality, and at this share of the window's size or at what
    /// the quality says.
    Quality(Quality, Option<f32>),
    /// Lose the graphics device, as a driver that resets does: told by the device, or by a
    /// panic of the drawing's.
    Lose(Loss),
    /// Leave the app, as a phone's player does, and come back after this long.
    Leave(Duration),
    /// Panic, as a fault of the program's would have it, to see what is said of one.
    Crash,
    /// End the run.
    Close,
}

/// What a line of the file asks for.
#[derive(Debug)]
enum Line {
    /// Something done in one frame.
    Now(Action),
    /// The pointer goes to this pixel.
    Pointer([f32; 2]),
    /// A click or a drag, which takes several.
    Drag(Drag),
}

impl Line {
    /// Whether it uses the mouse, which does one thing at a time.
    fn uses_mouse(&self) -> bool {
        match self {
            Line::Now(Action::Input(event)) => matches!(
                event,
                InputEvent::MouseMove { .. }
                    | InputEvent::MouseButtonDown(_)
                    | InputEvent::MouseButtonUp(_)
                    | InputEvent::MouseWheel(_)
            ),
            Line::Now(_) => false,
            Line::Pointer(_) | Line::Drag(_) => true,
        }
    }
}

/// The left button pressed at one pixel and let go at another, `seconds` later. A click
/// is one that goes nowhere in no time.
#[derive(Clone, Copy, Debug)]
struct Drag {
    from: [f32; 2],
    to: [f32; 2],
    seconds: f64,
    /// When the button went down, once it has.
    pressed_at: Option<f64>,
}

/// The events of a file, in the order they are due.
#[derive(Debug, Default)]
pub struct Replay {
    /// Each with the simulated second it is due at; sorted, soonest last.
    waiting: Vec<(f64, Line)>,
    /// The same, for the login screen.
    login: Vec<(f64, Line)>,
    /// The click or drag going on.
    drag: Option<Drag>,
    /// Where the recording last put the pointer.
    pointer: Option<[f32; 2]>,
    /// How long the worlds before this one were shown.
    before: f64,
}

impl Replay {
    /// Reads a file's text. An error names the line.
    pub fn parse(text: &str) -> Result<Replay, String> {
        let (mut waiting, mut login) = (Vec::new(), Vec::new());
        for (index, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let (events, line) = match line.strip_prefix("login ") {
                Some(line) => (&mut login, line),
                None => (&mut waiting, line),
            };
            let event = parse_line(line).map_err(|error| format!("line {}: {error}", index + 1))?;
            events.push(event);
        }
        for events in [&mut waiting, &mut login] {
            // Stable, so events due at the same moment keep the file's order.
            events.sort_by(|a, b| a.0.total_cmp(&b.0));
            events.reverse();
        }
        Ok(Replay {
            waiting,
            login,
            ..Replay::default()
        })
    }

    /// Takes the login screen's part of it, if it has one.
    pub fn take_login(&mut self) -> Option<Replay> {
        let waiting = std::mem::take(&mut self.login);
        (!waiting.is_empty()).then(|| Replay {
            waiting,
            ..Replay::default()
        })
    }

    /// Whether the file ends the run itself.
    pub fn closes(&self) -> bool {
        self.waiting
            .iter()
            .chain(&self.login)
            .any(|(_, line)| matches!(line, Line::Now(Action::Close)))
    }

    /// Takes what is to be done in a frame `time` seconds after the world was shown, in
    /// order. It is asked once a frame.
    pub fn due(&mut self, time: f64) -> Vec<Action> {
        let time = self.before + time;
        let mut due = Vec::new();
        self.go_on(time, &mut due);
        let mut index = self.waiting.len();
        while index > 0 && self.waiting[index - 1].0 <= time {
            index -= 1;
            if self.drag.is_some() && self.waiting[index].1.uses_mouse() {
                continue;
            }
            match self.waiting.remove(index).1 {
                Line::Now(action) => due.push(action),
                Line::Pointer(to) => due.push(self.point_to(to)),
                Line::Drag(drag) => {
                    // The button waits a frame, so that what lies under the pointer has
                    // been told of it, as when a person gets there first.
                    due.push(self.point_to(drag.from));
                    self.drag = Some(drag);
                }
            }
        }
        due
    }

    /// Takes the click or drag that is going on a frame further.
    fn go_on(&mut self, time: f64, due: &mut Vec<Action>) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let Some(pressed_at) = drag.pressed_at else {
            due.push(Action::Input(InputEvent::MouseButtonDown(
                MouseButton::Left,
            )));
            drag.pressed_at = Some(time);
            self.drag = Some(drag);
            return;
        };
        let passed = time - pressed_at;
        let over = passed >= drag.seconds;
        if drag.from != drag.to {
            let share = if over { 1.0 } else { passed / drag.seconds } as f32;
            let way = [0, 1].map(|n| drag.from[n] + (drag.to[n] - drag.from[n]) * share);
            due.push(self.point_to(if over { drag.to } else { way }));
        }
        if over {
            due.push(Action::Input(InputEvent::MouseButtonUp(MouseButton::Left)));
        } else {
            self.drag = Some(drag);
        }
    }

    fn point_to(&mut self, to: [f32; 2]) -> Action {
        let from = self.pointer.replace(to);
        Action::Pointer { to, from }
    }

    /// The world was left `time` seconds after it was shown, in a frame that was never
    /// drawn: the recording goes on when the next is shown, with the `undone` of that
    /// frame first.
    pub fn leave(&mut self, time: f64, undone: Vec<Action>) {
        self.before += time;
        let undone = undone.into_iter().rev();
        self.waiting
            .extend(undone.map(|action| (0.0, Line::Now(action))));
    }
}

/// Moves `mouse` to the pixel `to` of the window, and gives what the game is told of it,
/// in its own pixels. A held pointer stays where it is and reports how far the mouse went,
/// which is from where the recording last had it.
pub fn point(
    mouse: &mut Mouse,
    display: Display,
    to: [f32; 2],
    from: Option<[f32; 2]>,
) -> InputEvent {
    let to = display.to_game(to);
    let was = match (mouse.held_at(), from) {
        (Some(_), Some(from)) => display.to_game(from),
        _ => mouse.at(),
    };
    mouse.moved(to);
    InputEvent::MouseMove {
        position: mouse.at(),
        delta: [to[0] - was[0], to[1] - was[1]],
    }
}

/// The clock the frames of a game are run by, in seconds.
///
/// It is the machine's, but in a hidden run of recorded input, once the world is shown:
/// there each frame is one simulation step after the one before, however long it took. A
/// slow machine then plays the recording slowly, and does not deliver in one frame events
/// meant to be apart.
#[derive(Debug, Default)]
pub struct FrameClock {
    /// Whether every frame shown lasts one step.
    even: bool,
    now: f64,
}

impl FrameClock {
    pub fn new(even: bool) -> FrameClock {
        FrameClock { even, now: 0.0 }
    }

    /// The time of the next frame, for which the machine's clock reads `real`; `shown`
    /// once the world is.
    pub fn next(&mut self, real: f64, shown: bool) -> f64 {
        self.now = if self.even && shown {
            self.now + Pace::step_length()
        } else {
            real
        };
        self.now
    }

    /// The time of the last frame.
    pub fn last(&self) -> f64 {
        self.now
    }

    /// The time for what is drawn over the game, which tells a click from a hold by how
    /// long the button was down: `was` a step on where every frame lasts one, so that a
    /// slow machine's click is as short as it was recorded, and the machine's `real`
    /// elsewhere.
    pub fn over(&self, was: f64, real: f64) -> f64 {
        if self.even {
            was + Pace::step_length()
        } else {
            real
        }
    }
}

fn number(word: Option<&str>, what: &str) -> Result<f32, String> {
    let word = word.ok_or_else(|| format!("{what} is missing"))?;
    word.parse::<f32>()
        .ok()
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("{what} must be a number, not `{word}`"))
}

fn pressed(word: Option<&str>) -> Result<bool, String> {
    match word {
        Some("down") => Ok(true),
        Some("up") => Ok(false),
        other => Err(format!(
            "`down` or `up` is needed, not `{}`",
            other.unwrap_or_default()
        )),
    }
}

/// What the first gamepad does.
fn pad<'a>(words: &mut impl Iterator<Item = &'a str>) -> Result<InputEvent, String> {
    Ok(match words.next() {
        Some("connected") => InputEvent::PadConnected {
            pad: 0,
            kind: match words.next() {
                Some("Plain") => PadKind::Plain,
                Some("Xbox") => PadKind::Xbox,
                Some("PlayStation") => PadKind::PlayStation,
                other => {
                    let word = other.unwrap_or_default();
                    return Err(format!("`{word}` is not a kind of gamepad"));
                }
            },
            rumble: false,
        },
        Some("disconnected") => InputEvent::PadDisconnected(0),
        Some("stick") => {
            let name = words.next().unwrap_or_default();
            let stick = [Stick::Left, Stick::Right]
                .into_iter()
                .find(|stick| stick.name() == name)
                .ok_or_else(|| format!("`{name}` is not a stick"))?;
            let x = number(words.next(), "how far to the right")?;
            let y = number(words.next(), "how far up")?;
            InputEvent::PadStick {
                pad: 0,
                stick,
                position: [x, y],
            }
        }
        Some("button") => {
            let name = words.next().unwrap_or_default();
            InputEvent::PadButton {
                pad: 0,
                button: PadButton::from_name(name)
                    .ok_or_else(|| format!("`{name}` is not a gamepad's button"))?,
                value: number(words.next(), "how far down")?,
            }
        }
        other => {
            let word = other.unwrap_or_default();
            return Err(format!("`{word}` is nothing a gamepad does"));
        }
    })
}

/// A pixel of the window.
fn pixel<'a>(words: &mut impl Iterator<Item = &'a str>) -> Result<[f32; 2], String> {
    Ok([
        number(words.next(), "the place across")?,
        number(words.next(), "the place down")?,
    ])
}

fn parse_line(line: &str) -> Result<(f64, Line), String> {
    let mut words = line.split_whitespace();
    let at = f64::from(number(words.next(), "the time")?);
    if at < 0.0 {
        return Err("the time must not be negative".to_owned());
    }
    let kind = words.next().ok_or("an event is missing")?;
    let action = match kind {
        "key" => {
            let down = pressed(words.next())?;
            let name = words.next().ok_or("a key is missing")?;
            let key = Key::ALL
                .iter()
                .copied()
                .find(|key| key.name() == name)
                .ok_or_else(|| format!("`{name}` is not a key"))?;
            Action::Input(if down {
                InputEvent::KeyDown(key)
            } else {
                InputEvent::KeyUp(key)
            })
        }
        "button" => {
            let down = pressed(words.next())?;
            let button = match words.next() {
                Some("Left") => MouseButton::Left,
                Some("Right") => MouseButton::Right,
                Some("Middle") => MouseButton::Middle,
                other => {
                    return Err(format!(
                        "`{}` is not a mouse button",
                        other.unwrap_or_default()
                    ))
                }
            };
            Action::Input(if down {
                InputEvent::MouseButtonDown(button)
            } else {
                InputEvent::MouseButtonUp(button)
            })
        }
        "move" => {
            let x = number(words.next(), "the movement across")?;
            let y = number(words.next(), "the movement down")?;
            Action::Input(InputEvent::MouseMove {
                position: [0.0, 0.0],
                delta: [x, y],
            })
        }
        "pointer" => {
            let to = pixel(&mut words)?;
            return ended(words, at, Line::Pointer(to));
        }
        "click" | "drag" => {
            let from = pixel(&mut words)?;
            let (to, seconds) = if kind == "click" {
                (from, 0.0)
            } else {
                let to = pixel(&mut words)?;
                (to, f64::from(number(words.next(), "how long it takes")?))
            };
            if seconds < 0.0 {
                return Err("how long it takes must not be negative".to_owned());
            }
            let drag = Drag {
                from,
                to,
                seconds,
                pressed_at: None,
            };
            return ended(words, at, Line::Drag(drag));
        }
        "touch" => {
            let phase = match words.next() {
                Some("began") => TouchPhase::Began,
                Some("moved") => TouchPhase::Moved,
                Some("ended") => TouchPhase::Ended,
                Some("cancelled") => TouchPhase::Cancelled,
                other => {
                    let word = other.unwrap_or_default();
                    return Err(format!("`{word}` is nothing a finger does"));
                }
            };
            let id = number(words.next(), "the finger")? as u64;
            Action::Input(InputEvent::Touch {
                id,
                phase,
                position: pixel(&mut words)?,
            })
        }
        "touchscreen" => Action::Input(InputEvent::Devices(Devices {
            keyboard: false,
            mouse: false,
            touch: true,
            touch_screen: true,
            ..Devices::default()
        })),
        "pad" => Action::Input(pad(&mut words)?),
        "wheel" => Action::Input(InputEvent::MouseWheel(number(words.next(), "the turn")?)),
        "screenshot" => {
            // The rest of the line, so a path may hold spaces.
            let path = line
                .split_once("screenshot")
                .map(|(_, path)| path.trim())
                .unwrap_or_default();
            if path.is_empty() {
                return Err("a file is missing".to_owned());
            }
            return Ok((at, Line::Now(Action::Screenshot(path.to_owned()))));
        }
        "text" => {
            let text = line.split_once("text ").map_or("", |(_, text)| text);
            return Ok((at, Line::Now(Action::Text(text.to_owned()))));
        }
        "print" => {
            let text = line.split_once("print").map_or("", |(_, text)| text.trim());
            return Ok((at, Line::Now(Action::Print(text.to_owned()))));
        }
        "timings" => {
            let label = line
                .split_once("timings")
                .map_or("", |(_, text)| text.trim());
            if label.is_empty() {
                return Err("a label is missing".to_owned());
            }
            return Ok((at, Line::Now(Action::Timings(label.to_owned()))));
        }
        "quality" => {
            let quality = words.next().ok_or("a quality is missing")?.parse()?;
            let share = match words.next() {
                None => None,
                Some(given) => Some(share_drawn(given).ok_or("the share is not from 0.5 to 1")?),
            };
            Action::Quality(quality, share)
        }
        "lose" => match words.next() {
            None => Action::Lose(Loss::Once),
            Some("panic") => Action::Lose(Loss::Panic),
            Some("again") => Action::Lose(Loss::Again),
            Some(other) => return Err(format!("`{other}` is no way to lose the graphics")),
        },
        "leave" => {
            let seconds = number(words.next(), "how long")?;
            let seconds =
                Duration::try_from_secs_f32(seconds).map_err(|error| error.to_string())?;
            Action::Leave(seconds)
        }
        "crash" => Action::Crash,
        "close" => Action::Close,
        other => return Err(format!("`{other}` is not an event")),
    };
    ended(words, at, Line::Now(action))
}

/// `line`, due `at` its second, if nothing is left of its words.
fn ended<'a>(
    mut words: impl Iterator<Item = &'a str>,
    at: f64,
    line: Line,
) -> Result<(f64, Line), String> {
    match words.next() {
        Some(extra) => Err(format!("unexpected `{extra}`")),
        None => Ok((at, line)),
    }
}

#[cfg(test)]
mod tests {
    use placewright_render::Level;

    use super::*;

    #[test]
    fn events_come_out_in_time_order_and_keep_file_order_within_a_moment() {
        let text = "# walk\n1 key up W\n0.5 key down W # go\n1 button down Right\n\n1 move 20 -4\n\
                    2 wheel -1.5\n2.2 text to be\n2.5 screenshot target/a b.png\n3 close\n";
        let mut replay = Replay::parse(text).unwrap();
        assert!(replay.closes());
        assert_eq!(replay.due(0.4), []);
        assert_eq!(
            replay.due(0.5),
            [Action::Input(InputEvent::KeyDown(Key::W))]
        );
        assert_eq!(
            replay.due(1.0),
            [
                Action::Input(InputEvent::KeyUp(Key::W)),
                Action::Input(InputEvent::MouseButtonDown(MouseButton::Right)),
                Action::Input(InputEvent::MouseMove {
                    position: [0.0, 0.0],
                    delta: [20.0, -4.0]
                }),
            ]
        );
        assert_eq!(
            replay.due(10.0),
            [
                Action::Input(InputEvent::MouseWheel(-1.5)),
                Action::Text("to be".to_owned()),
                Action::Screenshot("target/a b.png".to_owned()),
                Action::Close,
            ]
        );
        assert_eq!(replay.due(100.0), []);
    }

    #[test]
    fn a_recording_changes_the_quality() {
        let mut replay = Replay::parse("1 quality 6 0.7\n2 quality auto\n").unwrap();
        let six = Quality::Fixed(Level::new(6).unwrap());
        assert_eq!(replay.due(1.0), [Action::Quality(six, Some(0.7))]);
        assert_eq!(replay.due(2.0), [Action::Quality(Quality::Automatic, None)]);
    }

    #[test]
    fn a_recording_loses_the_graphics_in_three_ways() {
        let mut replay = Replay::parse("1 lose\n2 lose panic\n3 lose again\n").unwrap();
        assert_eq!(replay.due(1.0), [Action::Lose(Loss::Once)]);
        assert_eq!(replay.due(2.0), [Action::Lose(Loss::Panic)]);
        assert_eq!(replay.due(3.0), [Action::Lose(Loss::Again)]);
    }

    #[test]
    fn a_recording_leaves_the_app_for_a_while() {
        let mut replay = Replay::parse("1 leave 2.5\n").unwrap();
        let long = Duration::from_millis(2500);
        assert_eq!(replay.due(1.0), [Action::Leave(long)]);
        assert!(Replay::parse("1 leave\n").is_err() && Replay::parse("1 leave -1\n").is_err());
    }

    /// The pointer put at a pixel, from the one before.
    fn put(to: [f32; 2], from: Option<[f32; 2]>) -> Action {
        Action::Pointer { to, from }
    }

    const DOWN: Action = Action::Input(InputEvent::MouseButtonDown(MouseButton::Left));
    const UP: Action = Action::Input(InputEvent::MouseButtonUp(MouseButton::Left));

    #[test]
    fn a_click_takes_a_frame_for_each_thing_it_does_and_the_mouse_waits_for_it() {
        let text = "1 click 40 30\n1 click 50 30\n1 key down W\n1 pointer 1 2\n";
        let mut replay = Replay::parse(text).unwrap();
        let (a, b) = ([40.0, 30.0], [50.0, 30.0]);
        let key = Action::Input(InputEvent::KeyDown(Key::W));
        assert_eq!(replay.due(1.0), [put(a, None), key]);
        assert_eq!(replay.due(1.0), [DOWN]);
        assert_eq!(replay.due(1.0), [UP, put(b, Some(a))]);
        assert_eq!(replay.due(1.1), [DOWN]);
        assert_eq!(replay.due(1.2), [UP, put([1.0, 2.0], Some(b))]);
        assert_eq!(replay.due(9.0), []);
    }

    #[test]
    fn a_drag_goes_evenly_from_one_pixel_to_the_other() {
        let text = "1 drag 100 50 200 0 0.5\n1.25 print half way there\n";
        let mut replay = Replay::parse(text).unwrap();
        let (from, half, to) = ([100.0, 50.0], [150.0, 25.0], [200.0, 0.0]);
        assert_eq!(replay.due(1.0), [put(from, None)]);
        assert_eq!(replay.due(1.0), [DOWN]);
        let said = Action::Print("half way there".to_owned());
        assert_eq!(replay.due(1.25), [put(half, Some(from)), said]);
        assert_eq!(replay.due(1.5), [put(to, Some(half)), UP]);
        assert_eq!(replay.due(2.0), []);
    }

    #[test]
    fn a_recording_goes_on_in_the_next_world_where_it_stopped() {
        let text = "1 screenshot a.png\n2 key down W\n3 close\n";
        let mut replay = Replay::parse(text).unwrap();
        let shot = Action::Screenshot("a.png".to_owned());
        assert_eq!(replay.due(1.5).len(), 1);
        // The frame it was due in was never drawn.
        replay.leave(1.5, vec![shot.clone(), Action::Print("b".to_owned())]);
        assert!(replay.closes());
        assert_eq!(replay.due(0.0), [shot, Action::Print("b".to_owned())]);
        assert_eq!(replay.due(0.4), []);
        let key = Action::Input(InputEvent::KeyDown(Key::W));
        assert_eq!(replay.due(0.5), [key]);
        replay.leave(0.5, Vec::new());
        assert_eq!(replay.due(0.9), []);
        assert_eq!(replay.due(1.0), [Action::Close]);
    }

    #[test]
    fn a_free_pointer_goes_to_its_pixel_and_a_held_one_tells_how_far() {
        use placewright_script::MouseBehavior;
        let mut mouse = Mouse::default();
        mouse.moved([10.0, 10.0]);
        let told = |position, delta| InputEvent::MouseMove { position, delta };
        // Pixels of the window are the game's at a scale of 1, and half as many at 2.
        let to = point(&mut mouse, Display::default(), [30.0, 5.0], None);
        assert_eq!(to, told([30.0, 5.0], [20.0, -5.0]));
        let large = Display::new(2.0);
        let to = point(&mut mouse, large, [80.0, 10.0], Some([30.0, 5.0]));
        assert_eq!(to, told([40.0, 5.0], [10.0, 0.0]));
        mouse.follow(MouseBehavior::LockCenter, [320.0, 180.0]);
        let to = point(&mut mouse, large, [100.0, 10.0], Some([80.0, 10.0]));
        assert_eq!(to, told([320.0, 180.0], [10.0, 0.0]));
    }

    #[test]
    fn the_login_screen_has_lines_of_its_own() {
        let text = "1 key down W\nlogin 0.5 text a b\nlogin 2 close\n";
        let mut replay = Replay::parse(text).unwrap();
        assert!(replay.closes());
        let mut login = replay.take_login().unwrap();
        assert!(replay.take_login().is_none() && !replay.closes());
        assert_eq!(replay.due(9.0).len(), 1);
        let due = login.due(9.0);
        assert_eq!(due, [Action::Text("a b".to_owned()), Action::Close]);
    }

    #[test]
    fn every_frame_of_a_hidden_recording_runs_one_step() {
        let steps = |even: bool| {
            let (mut clock, mut pace) = (FrameClock::new(even), Pace::default());
            pace.steps_due(clock.next(3.0, false));
            // A frame as it should be, a stall and a quick one.
            [3.02, 4.0, 4.001].map(|real| pace.steps_due(clock.next(real, true)))
        };
        assert_eq!(steps(true), [1, 1, 1]);
        assert_eq!(steps(false), [1, 15, 0]);
    }

    #[test]
    fn fingers_and_a_gamepad_are_recorded_too() {
        let text = "1 touchscreen\n1 touch began 2 30 40\n1 pad connected Xbox\n\
                    1 pad stick Thumbstick2 -1 0.5\n1 pad button ButtonR2 0.5\n1 pad disconnected\n";
        let events: Vec<_> = Replay::parse(text).unwrap().due(1.0);
        assert_eq!(
            events[1..],
            [
                InputEvent::Touch {
                    id: 2,
                    phase: TouchPhase::Began,
                    position: [30.0, 40.0]
                },
                InputEvent::PadConnected {
                    pad: 0,
                    kind: PadKind::Xbox,
                    rumble: false
                },
                InputEvent::PadStick {
                    pad: 0,
                    stick: Stick::Right,
                    position: [-1.0, 0.5]
                },
                InputEvent::PadButton {
                    pad: 0,
                    button: PadButton::R2,
                    value: 0.5
                },
                InputEvent::PadDisconnected(0),
            ]
            .map(Action::Input)
        );
    }

    #[test]
    fn a_bad_line_is_named() {
        for (text, wanted) in [
            ("1 key down Wrong", "line 1: `Wrong` is not a key"),
            (
                "\n1 key sideways W",
                "line 2: `down` or `up` is needed, not `sideways`",
            ),
            ("x close", "line 1: the time must be a number, not `x`"),
            ("1 jump", "line 1: `jump` is not an event"),
            ("1 quality", "line 1: a quality is missing"),
            ("1 quality 6 2", "line 1: the share is not from 0.5 to 1"),
            ("1 close now", "line 1: unexpected `now`"),
            ("1 lose all", "line 1: `all` is no way to lose the graphics"),
            ("1 screenshot", "line 1: a file is missing"),
            ("1 timings", "line 1: a label is missing"),
            ("1 click 5", "line 1: the place down is missing"),
            ("1 pointer 5 6 7", "line 1: unexpected `7`"),
            ("1 drag 1 2 3 4", "line 1: how long it takes is missing"),
            (
                "1 drag 1 2 3 4 -1",
                "line 1: how long it takes must not be negative",
            ),
            (
                "1 touch flew 1 0 0",
                "line 1: `flew` is nothing a finger does",
            ),
            (
                "1 pad button Fire 1",
                "line 1: `Fire` is not a gamepad's button",
            ),
            (
                "1 button down Fourth",
                "line 1: `Fourth` is not a mouse button",
            ),
        ] {
            assert_eq!(Replay::parse(text).unwrap_err(), wanted);
        }
        assert!(!Replay::parse("1 key down W").unwrap().closes());
    }
}
