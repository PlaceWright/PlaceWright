//! The gamepads that are plugged in, through `gilrs`: what they say as the engine's own
//! input, and their motors.

use std::time::Duration;

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};
use placewright_core::input::{PadButton, PadKind, Rumble, Stick, PADS};
use placewright_script::InputEvent;

/// How long one turn of the motors lasts. They take turns until they are told to stop.
const TURN: Duration = Duration::from_secs(4);

/// The gamepads, each in the place it keeps while it is plugged in.
pub struct Gamepads {
    gilrs: Gilrs,
    places: [Option<GamepadId>; PADS],
    /// The motors that run, each to be let go of to stop them.
    effects: [Option<Effect>; PADS],
}

impl Gamepads {
    /// Opens what the system has for gamepads. `None` where it has nothing.
    pub fn open() -> Option<Gamepads> {
        let gilrs = Gilrs::new()
            .map_err(|error| eprintln!("placewright-player: no gamepads: {error}"))
            .ok()?;
        Some(Gamepads {
            gilrs,
            places: [None; PADS],
            effects: Default::default(),
        })
    }

    /// Tells of the gamepads that are there already.
    pub fn tell_all(&mut self, tell: &mut dyn FnMut(InputEvent)) {
        self.places = [None; PADS];
        let all: Vec<GamepadId> = self.gilrs.gamepads().map(|(id, _)| id).collect();
        for id in all {
            self.connect(id, tell);
        }
    }

    fn place(&self, id: GamepadId) -> Option<usize> {
        self.places.iter().position(|place| *place == Some(id))
    }

    fn connect(&mut self, id: GamepadId, tell: &mut dyn FnMut(InputEvent)) {
        if self.place(id).is_some() {
            return;
        }
        let Some(free) = self.places.iter().position(Option::is_none) else {
            return;
        };
        self.places[free] = Some(id);
        let pad = self.gilrs.gamepad(id);
        tell(InputEvent::PadConnected {
            pad: free as u8,
            kind: kind(pad.vendor_id(), pad.name()),
            rumble: pad.is_ff_supported(),
        });
    }

    /// Tells what the gamepads said since this was last asked.
    pub fn poll(&mut self, tell: &mut dyn FnMut(InputEvent)) {
        while let Some(event) = self.gilrs.next_event() {
            let id = event.id;
            match event.event {
                EventType::Connected => self.connect(id, tell),
                EventType::Disconnected => {
                    if let Some(place) = self.place(id) {
                        self.places[place] = None;
                        self.effects[place] = None;
                        tell(InputEvent::PadDisconnected(place as u8));
                    }
                }
                EventType::ButtonPressed(which, _)
                | EventType::ButtonReleased(which, _)
                | EventType::ButtonChanged(which, _, _) => {
                    let (Some(place), Some(button)) = (self.place(id), button(which)) else {
                        continue;
                    };
                    let pad = self.gilrs.gamepad(id);
                    // A trigger says how far it is pulled, and the rest whether they are
                    // down.
                    let value = match button {
                        PadButton::L2 | PadButton::R2 => {
                            pad.button_data(which).map_or(0.0, |data| data.value())
                        }
                        _ => f32::from(u8::from(pad.is_pressed(which))),
                    };
                    tell(InputEvent::PadButton {
                        pad: place as u8,
                        button,
                        value,
                    });
                }
                EventType::AxisChanged(axis, _, _) => {
                    let (Some(place), Some((stick, axes))) = (self.place(id), stick(axis)) else {
                        continue;
                    };
                    let pad = self.gilrs.gamepad(id);
                    tell(InputEvent::PadStick {
                        pad: place as u8,
                        stick,
                        position: axes.map(|axis| pad.value(axis)),
                    });
                }
                _ => {}
            }
        }
    }

    /// Runs a gamepad's two motors as asked. Its triggers have none that can be reached.
    pub fn rumble(&mut self, asked: Rumble) {
        let place = usize::from(asked.pad);
        let Some(id) = self.places.get(place).copied().flatten() else {
            return;
        };
        // One that is let go of stops.
        self.effects[place] = None;
        let [large, small, ..] = asked.motors;
        if large <= 0.0 && small <= 0.0 {
            return;
        }
        let strength = |share: f32| (share.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
        let length = Ticks::from_ms(TURN.as_millis() as u32);
        let scheduling = Replay {
            play_for: length,
            ..Default::default()
        };
        let mut effect = EffectBuilder::new();
        effect
            .add_effect(BaseEffect {
                kind: BaseEffectType::Strong {
                    magnitude: strength(large),
                },
                scheduling,
                envelope: Default::default(),
            })
            .add_effect(BaseEffect {
                kind: BaseEffectType::Weak {
                    magnitude: strength(small),
                },
                scheduling,
                envelope: Default::default(),
            })
            .repeat(gilrs::ff::Repeat::Infinitely)
            .gamepads(&[id]);
        // A gamepad without motors says so here, and stays still.
        if let Ok(effect) = effect.finish(&mut self.gilrs) {
            if effect.play().is_ok() {
                self.effects[place] = Some(effect);
            }
        }
    }
}

/// What prints a gamepad has on its buttons, by who made it or by its name.
fn kind(vendor: Option<u16>, name: &str) -> PadKind {
    const MICROSOFT: u16 = 0x045e;
    const SONY: u16 = 0x054c;
    let name = name.to_lowercase();
    let named = |words: &[&str]| words.iter().any(|word| name.contains(word));
    match vendor {
        Some(MICROSOFT) => PadKind::Xbox,
        Some(SONY) => PadKind::PlayStation,
        _ if named(&["xbox", "xinput"]) => PadKind::Xbox,
        _ if named(&["playstation", "dualshock", "dualsense"]) => PadKind::PlayStation,
        _ => PadKind::Plain,
    }
}

fn button(button: Button) -> Option<PadButton> {
    Some(match button {
        Button::South => PadButton::A,
        Button::East => PadButton::B,
        Button::West => PadButton::X,
        Button::North => PadButton::Y,
        Button::LeftTrigger => PadButton::L1,
        Button::RightTrigger => PadButton::R1,
        Button::LeftTrigger2 => PadButton::L2,
        Button::RightTrigger2 => PadButton::R2,
        Button::LeftThumb => PadButton::L3,
        Button::RightThumb => PadButton::R3,
        Button::Start => PadButton::Start,
        Button::Select => PadButton::Select,
        Button::DPadUp => PadButton::Up,
        Button::DPadDown => PadButton::Down,
        Button::DPadLeft => PadButton::Left,
        Button::DPadRight => PadButton::Right,
        _ => return None,
    })
}

/// The stick an axis is of, and both axes of that.
fn stick(axis: Axis) -> Option<(Stick, [Axis; 2])> {
    match axis {
        Axis::LeftStickX | Axis::LeftStickY => {
            Some((Stick::Left, [Axis::LeftStickX, Axis::LeftStickY]))
        }
        Axis::RightStickX | Axis::RightStickY => {
            Some((Stick::Right, [Axis::RightStickX, Axis::RightStickY]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gamepad_is_known_by_its_maker_or_its_name() {
        assert_eq!(
            kind(Some(0x054c), "Wireless Controller"),
            PadKind::PlayStation
        );
        assert_eq!(kind(None, "Xbox 360 Controller"), PadKind::Xbox);
        assert_eq!(kind(Some(0x2dc8), "Pro 2"), PadKind::Plain);
        assert_eq!(button(Button::South), Some(PadButton::A));
        assert_eq!(button(Button::Mode), None);
    }
}
