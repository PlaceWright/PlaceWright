//! Recorded input for checks: a file of timed events that the window delivers as if
//! a person had made them, so a run with no person at the keyboard can walk, turn
//! the camera, take pictures and close.
//!
//! One event a line: the simulated second it is due at, counted from when the world is
//! shown, then what happens.
//!
//! ```text
//! # A comment.
//! 0.5 key down W
//! 1.5 key up W
//! 1.5 button down Right
//! 1.6 move 200 -40
//! 1.7 button up Right
//! 2.0 wheel 3
//! 2.2 text Hello there
//! 2.3 touch began 1 200 550
//! 2.4 touch moved 1 200 420
//! 2.5 touch ended 1 200 420
//! 2.5 pad connected Xbox
//! 2.6 pad stick Thumbstick1 0 1
//! 2.7 pad button ButtonR2 0.5
//! 2.5 screenshot target/walk.png
//! 3.0 close
//! ```
//!
//! A key is named as its `KeyCode` item and a button is `Left`, `Right` or `Middle`.
//! `move` is in pixels, to the right and down. `wheel` is in notches, away from the
//! user. `text` types the rest of its line. `touch` is a finger by its number, `began`,
//! `moved`, `ended` or `cancelled` at a pixel; `touchscreen` says the game is played by
//! touch, with no keyboard or mouse. `pad` is the first gamepad, `connected` as `Plain`,
//! `Xbox` or `PlayStation`, or `disconnected`; a stick and a button are named as their
//! `KeyCode` items, a stick with how far it is to the right and up, and a button with how
//! far it is down, from 0 to 1. `screenshot` writes the frame drawn at that moment to a PNG file, and
//! `close` ends the run.

use placewright_core::input::{Devices, PadButton, PadKind, Stick, TouchPhase};
use placewright_script::{InputEvent, Key, MouseButton};
use placewright_simulation::pace::Pace;

/// What a line of the file asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// An event for the runtime. A `MouseMove` holds only the movement: the window
    /// adds where the pointer is.
    Input(InputEvent),
    /// These characters are typed.
    Text(String),
    /// Write the frame to this file.
    Screenshot(String),
    /// End the run.
    Close,
}

/// The events of a file, in the order they are due.
#[derive(Debug, Default)]
pub struct Replay {
    /// Each with the simulated second it is due at; sorted, soonest last.
    waiting: Vec<(f64, Action)>,
}

impl Replay {
    /// Reads a file's text. An error names the line.
    pub fn parse(text: &str) -> Result<Replay, String> {
        let mut waiting = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let event = parse_line(line).map_err(|error| format!("line {}: {error}", index + 1))?;
            waiting.push(event);
        }
        // Stable, so events due at the same moment keep the file's order.
        waiting.sort_by(|a, b| a.0.total_cmp(&b.0));
        waiting.reverse();
        Ok(Replay { waiting })
    }

    /// Whether the file ends the run itself.
    pub fn closes(&self) -> bool {
        self.waiting
            .iter()
            .any(|(_, action)| *action == Action::Close)
    }

    /// Takes the events due at or before `time`, in order.
    pub fn due(&mut self, time: f64) -> Vec<Action> {
        let mut due = Vec::new();
        while self.waiting.last().is_some_and(|(at, _)| *at <= time) {
            if let Some((_, action)) = self.waiting.pop() {
                due.push(action);
            }
        }
        due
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

fn parse_line(line: &str) -> Result<(f64, Action), String> {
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
            let x = number(words.next(), "the place across")?;
            let y = number(words.next(), "the place down")?;
            Action::Input(InputEvent::Touch {
                id,
                phase,
                position: [x, y],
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
            return Ok((at, Action::Screenshot(path.to_owned())));
        }
        "text" => {
            let text = line.split_once("text ").map_or("", |(_, text)| text);
            return Ok((at, Action::Text(text.to_owned())));
        }
        "close" => Action::Close,
        other => return Err(format!("`{other}` is not an event")),
    };
    if let Some(extra) = words.next() {
        return Err(format!("unexpected `{extra}`"));
    }
    Ok((at, action))
}

#[cfg(test)]
mod tests {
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
            ("1 close now", "line 1: unexpected `now`"),
            ("1 screenshot", "line 1: a file is missing"),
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
