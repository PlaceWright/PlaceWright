//! What a player can have to play with besides the keyboard and the mouse.

use crate::value::CFrame;

/// The gamepad's and the mouse's buttons there are pictures of, by what they are called:
/// `placewright://keys/` and the name in small letters is the picture's.
pub const GLYPHS: [&str; 42] = [
    "ButtonA",
    "ButtonB",
    "ButtonX",
    "ButtonY",
    "ButtonL1",
    "ButtonR1",
    "ButtonL2",
    "ButtonR2",
    "ButtonL3",
    "ButtonR3",
    "ButtonStart",
    "ButtonSelect",
    "ButtonLB",
    "ButtonRB",
    "ButtonLT",
    "ButtonRT",
    "ButtonLS",
    "ButtonRS",
    "ButtonView",
    "ButtonCross",
    "ButtonCircle",
    "ButtonSquare",
    "ButtonTriangle",
    "ButtonOptions",
    "ButtonShare",
    "DPadUp",
    "DPadDown",
    "DPadLeft",
    "DPadRight",
    "Thumbstick1",
    "Thumbstick1Up",
    "Thumbstick1Down",
    "Thumbstick1Left",
    "Thumbstick1Right",
    "Thumbstick2",
    "Thumbstick2Up",
    "Thumbstick2Down",
    "Thumbstick2Left",
    "Thumbstick2Right",
    "MouseLeftButton",
    "MouseRightButton",
    "MouseMiddleButton",
];

/// How many gamepads there can be at once.
pub const PADS: usize = 8;

/// The devices the player has. Gamepads come and go by events of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Devices {
    pub keyboard: bool,
    pub mouse: bool,
    /// Whether the game is played by touch: `TouchEnabled`.
    pub touch: bool,
    /// Whether the screen feels fingers at all: `TouchScreenEnabled`.
    pub touch_screen: bool,
    pub accelerometer: bool,
    pub gyroscope: bool,
}

impl Default for Devices {
    /// A desktop computer.
    fn default() -> Self {
        Devices {
            keyboard: true,
            mouse: true,
            touch: false,
            touch_screen: false,
            accelerometer: false,
            gyroscope: false,
        }
    }
}

/// What a finger did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Began,
    Moved,
    Ended,
    /// The system took it away.
    Cancelled,
}

/// What a gamepad is, for the names printed on its buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadKind {
    #[default]
    Plain,
    Xbox,
    PlayStation,
}

/// A button of a gamepad, named after its `KeyCode` item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PadButton {
    X,
    Y,
    A,
    B,
    R1,
    L1,
    R2,
    L2,
    R3,
    L3,
    Start,
    Select,
    Left,
    Right,
    Up,
    Down,
}

/// Each button with the name of its `KeyCode` item, in the order of their numbers.
pub const PAD_BUTTONS: [(PadButton, &str); 16] = [
    (PadButton::X, "ButtonX"),
    (PadButton::Y, "ButtonY"),
    (PadButton::A, "ButtonA"),
    (PadButton::B, "ButtonB"),
    (PadButton::R1, "ButtonR1"),
    (PadButton::L1, "ButtonL1"),
    (PadButton::R2, "ButtonR2"),
    (PadButton::L2, "ButtonL2"),
    (PadButton::R3, "ButtonR3"),
    (PadButton::L3, "ButtonL3"),
    (PadButton::Start, "ButtonStart"),
    (PadButton::Select, "ButtonSelect"),
    (PadButton::Left, "DPadLeft"),
    (PadButton::Right, "DPadRight"),
    (PadButton::Up, "DPadUp"),
    (PadButton::Down, "DPadDown"),
];

impl PadButton {
    /// The name of the `KeyCode` item.
    pub fn name(self) -> &'static str {
        PAD_BUTTONS[self as usize].1
    }

    /// The button with that item name.
    pub fn from_name(name: &str) -> Option<PadButton> {
        let found = PAD_BUTTONS.iter().find(|(_, own)| *own == name);
        found.map(|(button, _)| *button)
    }

    /// The button a page's standard gamepad has at an index.
    pub fn from_standard(index: usize) -> Option<PadButton> {
        use PadButton::*;
        const ORDER: [PadButton; 16] = [
            A, B, X, Y, L1, R1, L2, R2, Select, Start, L3, R3, Up, Down, Left, Right,
        ];
        ORDER.get(index).copied()
    }
}

/// A stick of a gamepad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stick {
    Left,
    Right,
}

impl Stick {
    /// The name of the `KeyCode` item.
    pub fn name(self) -> &'static str {
        match self {
            Stick::Left => "Thumbstick1",
            Stick::Right => "Thumbstick2",
        }
    }
}

/// What the sensors of a phone or a tablet say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// How the device speeds up, without gravity.
    Acceleration([f32; 3]),
    /// Which way gravity pulls, seen from the device.
    Gravity([f32; 3]),
    /// How far it turned since it was last told, and how it is turned.
    Rotation { turned: [f32; 3], at: CFrame },
}

/// The motors of a gamepad, by their `VibrationMotor` item, in the order of
/// [`Rumble::motors`].
pub const MOTORS: [&str; 4] = ["Large", "Small", "LeftTrigger", "RightTrigger"];

/// How hard the motors of a gamepad are to run, each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rumble {
    pub pad: u8,
    pub motors: [f32; 4],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_are_listed_in_their_own_order() {
        for (index, (button, name)) in PAD_BUTTONS.iter().enumerate() {
            assert_eq!(*button as usize, index);
            assert_eq!(PadButton::from_name(name), Some(*button));
        }
        assert_eq!(PadButton::from_standard(9), Some(PadButton::Start));
        assert_eq!(PadButton::from_standard(16), None);
    }
}
