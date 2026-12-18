//! What a host tells the runtime about the keyboard, the mouse and its window, and
//! what it reads back. See `.claude/docs/core-design.md`, "Input and the camera".
//!
//! These are plain values with no window types in them: a native window and a browser
//! canvas both translate their own events into [`InputEvent`]s.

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

/// A button of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MouseButton {
    /// The main button: `Enum.UserInputType.MouseButton1`.
    Left,
    /// The secondary button: `Enum.UserInputType.MouseButton2`.
    Right,
    /// The wheel's button: `Enum.UserInputType.MouseButton3`.
    Middle,
}

impl MouseButton {
    /// Every button.
    pub const ALL: &'static [MouseButton] =
        &[MouseButton::Left, MouseButton::Right, MouseButton::Middle];

    /// The name of the `UserInputType` item for this button.
    pub fn name(self) -> &'static str {
        match self {
            MouseButton::Left => "MouseButton1",
            MouseButton::Right => "MouseButton2",
            MouseButton::Middle => "MouseButton3",
        }
    }
}

/// One thing that happened to the keyboard, the mouse or the window. Positions are in
/// pixels from the top left corner of the viewport, with Y growing downwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    /// A key went down. A repeat of a key that is already down is ignored.
    KeyDown(Key),
    /// A key came up.
    KeyUp(Key),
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
    /// The window lost the keyboard: every key and button held is released.
    FocusLost,
    /// The window has the keyboard again.
    FocusGained,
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
