//! What a host tells the runtime about the keyboard, the mouse and its window, and
//! what it reads back. See `.claude/docs/design/input-and-camera.md`.
//!
//! These are plain values with no window types in them: a native window and a browser
//! canvas both translate their own events into [`InputEvent`]s.

mod devices;

pub use devices::{
    Devices, Motion, PadButton, PadKind, Rumble, Stick, TouchPhase, GLYPHS, MOTORS, PADS,
    PAD_BUTTONS,
};

macro_rules! keys {
    ($($name:ident),* $(,)?) => {
        /// A key of the keyboard, by where it is and not by what it types. Each is
        /// named after the `KeyCode` item scripts see for it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Key {
            $(
                #[doc = concat!("`Enum.KeyCode.", stringify!($name), "`.")]
                $name,
            )*
        }

        impl Key {
            /// Every key.
            pub const ALL: &'static [Key] = &[$(Key::$name),*];

            /// The name of the `KeyCode` item for this key.
            pub fn name(self) -> &'static str {
                match self {
                    $(Key::$name => stringify!($name),)*
                }
            }
        }
    };
}

keys!(
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Zero,
    One,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
    Nine,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    Space,
    Return,
    Escape,
    Tab,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    LeftShift,
    RightShift,
    LeftControl,
    RightControl,
    LeftAlt,
    RightAlt,
    LeftSuper,
    RightSuper,
    CapsLock,
    NumLock,
    ScrollLock,
    Print,
    Pause,
    Menu,
    Clear,
    Help,
    Undo,
    Power,
    Minus,
    Equals,
    LeftBracket,
    RightBracket,
    BackSlash,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    Backquote,
    KeypadZero,
    KeypadOne,
    KeypadTwo,
    KeypadThree,
    KeypadFour,
    KeypadFive,
    KeypadSix,
    KeypadSeven,
    KeypadEight,
    KeypadNine,
    KeypadPeriod,
    KeypadDivide,
    KeypadMultiply,
    KeypadMinus,
    KeypadPlus,
    KeypadEnter,
    KeypadEquals,
);

/// Each key by the name of its physical key in the UI Events `code` table, the name a
/// page's `KeyboardEvent.code` gives and the native window's key codes are named after.
/// The Windows and Command keys are `Meta` in a page and `Super` in the window.
const CODES: &[(&str, Key)] = &[
    ("KeyA", Key::A),
    ("KeyB", Key::B),
    ("KeyC", Key::C),
    ("KeyD", Key::D),
    ("KeyE", Key::E),
    ("KeyF", Key::F),
    ("KeyG", Key::G),
    ("KeyH", Key::H),
    ("KeyI", Key::I),
    ("KeyJ", Key::J),
    ("KeyK", Key::K),
    ("KeyL", Key::L),
    ("KeyM", Key::M),
    ("KeyN", Key::N),
    ("KeyO", Key::O),
    ("KeyP", Key::P),
    ("KeyQ", Key::Q),
    ("KeyR", Key::R),
    ("KeyS", Key::S),
    ("KeyT", Key::T),
    ("KeyU", Key::U),
    ("KeyV", Key::V),
    ("KeyW", Key::W),
    ("KeyX", Key::X),
    ("KeyY", Key::Y),
    ("KeyZ", Key::Z),
    ("Digit0", Key::Zero),
    ("Digit1", Key::One),
    ("Digit2", Key::Two),
    ("Digit3", Key::Three),
    ("Digit4", Key::Four),
    ("Digit5", Key::Five),
    ("Digit6", Key::Six),
    ("Digit7", Key::Seven),
    ("Digit8", Key::Eight),
    ("Digit9", Key::Nine),
    ("F1", Key::F1),
    ("F2", Key::F2),
    ("F3", Key::F3),
    ("F4", Key::F4),
    ("F5", Key::F5),
    ("F6", Key::F6),
    ("F7", Key::F7),
    ("F8", Key::F8),
    ("F9", Key::F9),
    ("F10", Key::F10),
    ("F11", Key::F11),
    ("F12", Key::F12),
    ("F13", Key::F13),
    ("F14", Key::F14),
    ("F15", Key::F15),
    ("Space", Key::Space),
    ("Enter", Key::Return),
    ("Escape", Key::Escape),
    ("Tab", Key::Tab),
    ("Backspace", Key::Backspace),
    ("Delete", Key::Delete),
    ("Insert", Key::Insert),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("ArrowUp", Key::Up),
    ("ArrowDown", Key::Down),
    ("ArrowLeft", Key::Left),
    ("ArrowRight", Key::Right),
    ("ShiftLeft", Key::LeftShift),
    ("ShiftRight", Key::RightShift),
    ("ControlLeft", Key::LeftControl),
    ("ControlRight", Key::RightControl),
    ("AltLeft", Key::LeftAlt),
    ("AltRight", Key::RightAlt),
    ("MetaLeft", Key::LeftSuper),
    ("MetaRight", Key::RightSuper),
    ("SuperLeft", Key::LeftSuper),
    ("SuperRight", Key::RightSuper),
    ("CapsLock", Key::CapsLock),
    ("NumLock", Key::NumLock),
    ("ScrollLock", Key::ScrollLock),
    ("PrintScreen", Key::Print),
    ("Pause", Key::Pause),
    ("ContextMenu", Key::Menu),
    ("NumpadClear", Key::Clear),
    ("Help", Key::Help),
    ("Undo", Key::Undo),
    ("Power", Key::Power),
    ("Minus", Key::Minus),
    ("Equal", Key::Equals),
    ("BracketLeft", Key::LeftBracket),
    ("BracketRight", Key::RightBracket),
    ("Backslash", Key::BackSlash),
    ("Semicolon", Key::Semicolon),
    ("Quote", Key::Quote),
    ("Comma", Key::Comma),
    ("Period", Key::Period),
    ("Slash", Key::Slash),
    ("Backquote", Key::Backquote),
    ("Numpad0", Key::KeypadZero),
    ("Numpad1", Key::KeypadOne),
    ("Numpad2", Key::KeypadTwo),
    ("Numpad3", Key::KeypadThree),
    ("Numpad4", Key::KeypadFour),
    ("Numpad5", Key::KeypadFive),
    ("Numpad6", Key::KeypadSix),
    ("Numpad7", Key::KeypadSeven),
    ("Numpad8", Key::KeypadEight),
    ("Numpad9", Key::KeypadNine),
    ("NumpadDecimal", Key::KeypadPeriod),
    ("NumpadDivide", Key::KeypadDivide),
    ("NumpadMultiply", Key::KeypadMultiply),
    ("NumpadSubtract", Key::KeypadMinus),
    ("NumpadAdd", Key::KeypadPlus),
    ("NumpadEnter", Key::KeypadEnter),
    ("NumpadEqual", Key::KeypadEquals),
];

impl Key {
    /// The key for a physical key named as in the UI Events `code` table (`"KeyW"`,
    /// `"ShiftLeft"`), if the engine has one. A page and the native window both name
    /// their keys this way.
    pub fn from_code(code: &str) -> Option<Key> {
        CODES
            .iter()
            .find(|(name, _)| *name == code)
            .map(|(_, key)| *key)
    }
}

/// A button of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MouseButton {
    /// The main button: `Enum.UserInputType.MouseButton1`.
    Left,
    /// The secondary button: `Enum.UserInputType.MouseButton2`.
    Right,
    /// The wheel's button: `Enum.UserInputType.MouseButton3`.
    Middle,
    /// The button that goes back: `Enum.KeyCode.MouseBackButton`, which only input
    /// bindings know.
    Back,
}

impl MouseButton {
    /// Every button.
    pub const ALL: &'static [MouseButton] = &[
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
    ];

    /// The name of the `UserInputType` item for this button; the one that goes back has
    /// none of its own.
    pub fn name(self) -> &'static str {
        match self {
            MouseButton::Left => "MouseButton1",
            MouseButton::Right => "MouseButton2",
            MouseButton::Middle => "MouseButton3",
            MouseButton::Back => "None",
        }
    }

    /// The name of the `KeyCode` item an input binding names this button by.
    pub fn key_name(self) -> &'static str {
        match self {
            MouseButton::Left => "MouseLeftButton",
            MouseButton::Right => "MouseRightButton",
            MouseButton::Middle => "MouseMiddleButton",
            MouseButton::Back => "MouseBackButton",
        }
    }

    /// The button numbered as a page's `MouseEvent.button` numbers it: 0 the main
    /// button, 1 the wheel's, 2 the secondary, 3 back. Others, such as forward, have none.
    pub fn from_index(index: i16) -> Option<MouseButton> {
        match index {
            0 => Some(MouseButton::Left),
            1 => Some(MouseButton::Middle),
            2 => Some(MouseButton::Right),
            3 => Some(MouseButton::Back),
            _ => None,
        }
    }
}

/// One thing that happened to a device of input or the window. Positions are in
/// pixels from the top left corner of the viewport, with Y growing downwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    /// A key went down. A repeat of a key that is already down is for a text box alone.
    KeyDown(Key),
    /// A key came up.
    KeyUp(Key),
    /// A character was typed, after the key that typed it went down. A key held down
    /// types again and again.
    Text(char),
    /// A mouse button went down.
    MouseButtonDown(MouseButton),
    /// A mouse button came up.
    MouseButtonUp(MouseButton),
    /// The mouse moved. While the mouse is locked the host reports the movement the
    /// user tried to make as `delta` and leaves `position` where the mouse is held.
    MouseMove {
        /// Where the pointer is now.
        position: [f32; 2],
        /// How far it moved since the last report.
        delta: [f32; 2],
    },
    /// The wheel turned: positive away from the user, one per notch.
    MouseWheel(f32),
    /// A finger came onto the screen, moved on it or left it.
    Touch {
        /// Tells this finger from the others for as long as it stays.
        id: u64,
        phase: TouchPhase,
        position: [f32; 2],
    },
    /// Two fingers moved on a trackpad: how far, and by how much they spread.
    Trackpad { pan: [f32; 2], pinch: f32 },
    /// A gamepad came, numbered from 0 to 7.
    PadConnected {
        pad: u8,
        kind: PadKind,
        /// Whether its motors can be run.
        rumble: bool,
    },
    /// A gamepad went.
    PadDisconnected(u8),
    /// A gamepad's button is pressed this far, from 0 to 1.
    PadButton {
        pad: u8,
        button: PadButton,
        value: f32,
    },
    /// A gamepad's stick is here: right and up are positive, up to 1.
    PadStick {
        pad: u8,
        stick: Stick,
        position: [f32; 2],
    },
    /// The device itself was moved or turned.
    Motion(Motion),
    /// The on-screen keyboard came over this part of the viewport, a corner and a size,
    /// or went.
    ScreenKeyboard(Option<[f32; 4]>),
    /// What the player has to play with is this from now on.
    Devices(Devices),
    /// The window lost the keyboard: every key and button held is released.
    FocusLost,
    /// The window has the keyboard again.
    FocusGained,
    /// The host's own menu came over the game, or went. As it comes, all that is held is
    /// released.
    Menu(bool),
    /// The window fills the screen from now on, or no longer does.
    Fullscreen(bool),
}

impl InputEvent {
    /// The next edit the host handed to the interface is due: what an input method made,
    /// or a paste. An event holds no words, so the edit waits in the interface, and this
    /// says when its turn is among the keys. It is a character that Unicode keeps from
    /// ever being text.
    pub const EDIT: InputEvent = InputEvent::Text('\u{10ffff}');

    /// Whether this is the player working the game, which a host's own menu over the game
    /// keeps from it. What lets go of a key or a button is not: the game always hears it.
    pub fn is_play(&self) -> bool {
        matches!(
            self,
            InputEvent::KeyDown(_)
                | InputEvent::Text(_)
                | InputEvent::MouseButtonDown(_)
                | InputEvent::MouseMove { .. }
                | InputEvent::MouseWheel(_)
                | InputEvent::Touch { .. }
                | InputEvent::Trackpad { .. }
                | InputEvent::PadButton { .. }
                | InputEvent::PadStick { .. }
        )
    }
}

/// What a script asked the mouse to do, for the host to carry out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MouseBehavior {
    /// The mouse moves freely.
    #[default]
    Default,
    /// The mouse is held at the centre of the viewport.
    LockCenter,
    /// The mouse is held where it was when it was locked.
    LockCurrentPosition,
}

impl MouseBehavior {
    /// The name of the `MouseBehavior` item.
    pub fn name(self) -> &'static str {
        match self {
            MouseBehavior::Default => "Default",
            MouseBehavior::LockCenter => "LockCenter",
            MouseBehavior::LockCurrentPosition => "LockCurrentPosition",
        }
    }

    /// The behaviour with that item name.
    pub fn from_name(name: &str) -> Option<MouseBehavior> {
        [
            MouseBehavior::Default,
            MouseBehavior::LockCenter,
            MouseBehavior::LockCurrentPosition,
        ]
        .into_iter()
        .find(|behavior| behavior.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_code_and_codes_name_one_key() {
        for key in Key::ALL {
            assert!(
                CODES.iter().any(|(_, coded)| coded == key),
                "{key:?} has no code"
            );
        }
        for (i, (name, key)) in CODES.iter().enumerate() {
            assert!(
                CODES[..i].iter().all(|(other, _)| other != name),
                "{name} twice"
            );
            assert_eq!(Key::from_code(name), Some(*key));
        }
        assert_eq!(Key::from_code("MetaLeft"), Some(Key::LeftSuper));
        assert_eq!(Key::from_code("Lang1"), None);
    }
}
