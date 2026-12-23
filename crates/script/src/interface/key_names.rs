//! What is printed on keys and buttons.

use placewright_core::input::PadKind;

/// Keys whose print is not their item's name: the item, the print and the short print. A
/// sign typed with Shift is on the key that types it.
const KEYS: &[(&str, &str, &str)] = &[
    ("LeftShift", "LeftShift", "LShift"),
    ("RightShift", "RightShift", "RShift"),
    ("LeftControl", "LeftControl", "LCtrl"),
    ("RightControl", "RightControl", "RCtrl"),
    ("LeftAlt", "LeftAlt", "LAlt"),
    ("RightAlt", "RightAlt", "RAlt"),
    ("LeftSuper", "LeftSuper", "LSuper"),
    ("RightSuper", "RightSuper", "RSuper"),
    ("LeftMeta", "LeftMeta", "LMeta"),
    ("RightMeta", "RightMeta", "RMeta"),
    ("Backspace", "Backspace", "Bksp"),
    ("Escape", "Escape", "Esc"),
    ("Return", "Return", "Enter"),
    ("Delete", "Delete", "Del"),
    ("Insert", "Insert", "Ins"),
    ("PageUp", "PageUp", "PgUp"),
    ("PageDown", "PageDown", "PgDn"),
    ("CapsLock", "CapsLock", "Caps"),
    ("NumLock", "NumLock", "NumLk"),
    ("ScrollLock", "ScrollLock", "ScrLk"),
    ("Print", "Print", "PrtSc"),
    ("Zero", "0", "0"),
    ("One", "1", "1"),
    ("Two", "2", "2"),
    ("Three", "3", "3"),
    ("Four", "4", "4"),
    ("Five", "5", "5"),
    ("Six", "6", "6"),
    ("Seven", "7", "7"),
    ("Eight", "8", "8"),
    ("Nine", "9", "9"),
    ("QuotedDouble", "'", "'"),
    ("Hash", "3", "3"),
    ("Dollar", "4", "4"),
    ("Percent", "5", "5"),
    ("Ampersand", "7", "7"),
    ("Quote", "'", "'"),
    ("LeftParenthesis", "9", "9"),
    ("RightParenthesis", "0", "0"),
    ("Asterisk", "8", "8"),
    ("Plus", "=", "="),
    ("Comma", ",", ","),
    ("Minus", "-", "-"),
    ("Period", ".", "."),
    ("Slash", "/", "/"),
    ("Colon", ";", ";"),
    ("Semicolon", ";", ";"),
    ("LessThan", ",", ","),
    ("Equals", "=", "="),
    ("GreaterThan", ".", "."),
    ("Question", "/", "/"),
    ("At", "2", "2"),
    ("LeftBracket", "[", "["),
    ("BackSlash", "\\", "\\"),
    ("RightBracket", "]", "]"),
    ("Caret", "6", "6"),
    ("Underscore", "-", "-"),
    ("Backquote", "`", "`"),
    ("LeftCurly", "[", "["),
    ("Pipe", "\\", "\\"),
    ("RightCurly", "]", "]"),
    ("Tilde", "`", "`"),
];

/// Buttons one kind of gamepad calls otherwise.
const XBOX: &[(&str, &str)] = &[
    ("ButtonL1", "ButtonLB"),
    ("ButtonR1", "ButtonRB"),
    ("ButtonL2", "ButtonLT"),
    ("ButtonR2", "ButtonRT"),
    ("ButtonL3", "ButtonLS"),
    ("ButtonR3", "ButtonRS"),
    ("ButtonSelect", "ButtonView"),
];
const PLAYSTATION: &[(&str, &str)] = &[
    ("ButtonA", "ButtonCross"),
    ("ButtonB", "ButtonCircle"),
    ("ButtonX", "ButtonSquare"),
    ("ButtonY", "ButtonTriangle"),
    ("ButtonStart", "ButtonOptions"),
    ("ButtonSelect", "ButtonShare"),
];

/// What `GetStringForKeyCode` says of a `KeyCode` item. The keyboard is taken to be laid
/// out as in the United States.
pub(super) fn string(item: &str, pad: PadKind, short: bool) -> String {
    let names = match pad {
        PadKind::Plain => &[][..],
        PadKind::Xbox => XBOX,
        PadKind::PlayStation => PLAYSTATION,
    };
    if let Some((_, name)) = names.iter().find(|(own, _)| *own == item) {
        return (*name).to_owned();
    }
    if let Some((_, long, brief)) = KEYS.iter().find(|(own, ..)| *own == item) {
        return (*if short { brief } else { long }).to_owned();
    }
    match item {
        "None" | "Unknown" => String::new(),
        _ => item.to_owned(),
    }
}

/// The name of our own picture of a gamepad's button, a mouse's or a key that has one;
/// empty for the rest.
pub(super) fn image(item: &str, pad: PadKind) -> String {
    let drawn = item.starts_with("Button")
        || item.starts_with("DPad")
        || item.starts_with("Thumbstick")
        || matches!(
            item,
            "MouseLeftButton" | "MouseRightButton" | "MouseMiddleButton"
        );
    if !drawn {
        return String::new();
    }
    format!(
        "placewright://keys/{}",
        string(item, pad, false).to_lowercase()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_is_called_what_its_gamepad_calls_it() {
        assert_eq!(
            string("ButtonA", PadKind::PlayStation, false),
            "ButtonCross"
        );
        assert_eq!(string("ButtonL1", PadKind::Xbox, false), "ButtonLB");
        assert_eq!(string("ButtonL1", PadKind::Plain, false), "ButtonL1");
        assert_eq!(string("LeftControl", PadKind::Plain, true), "LCtrl");
        assert_eq!(string("LeftBracket", PadKind::Plain, false), "[");
        assert_eq!(string("E", PadKind::Plain, false), "E");
        assert_eq!(
            image("ButtonA", PadKind::Xbox),
            "placewright://keys/buttona"
        );
        assert_eq!(image("E", PadKind::Xbox), "");
    }
}
