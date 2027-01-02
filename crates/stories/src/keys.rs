//! The keyboard as `egui` tells of it, as the engine's.

use placewright_script::{Key, MouseButton};

/// The engine's key for the one at a place on the keyboard.
pub(crate) fn key(key: egui::Key) -> Option<Key> {
    use egui::Key as K;
    let code = match key {
        K::OpenBracket => "BracketLeft",
        K::CloseBracket => "BracketRight",
        K::Backtick => "Backquote",
        K::Equals => "Equal",
        other => {
            let name = format!("{other:?}");
            let code = match name.strip_prefix("Num") {
                Some(digit) if digit.len() == 1 => format!("Digit{digit}"),
                _ if name.len() == 1 => format!("Key{name}"),
                _ => name,
            };
            return Key::from_code(&code);
        }
    };
    Key::from_code(code)
}

pub(crate) fn button(button: egui::PointerButton) -> Option<MouseButton> {
    Some(match button {
        egui::PointerButton::Primary => MouseButton::Left,
        egui::PointerButton::Secondary => MouseButton::Right,
        egui::PointerButton::Middle => MouseButton::Middle,
        egui::PointerButton::Extra1 => MouseButton::Back,
        egui::PointerButton::Extra2 => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `egui` names a key by what is on it, and the engine as browsers do.
    #[test]
    fn a_key_is_the_one_at_its_place() {
        for (from, to) in [
            (egui::Key::A, "KeyA"),
            (egui::Key::Num7, "Digit7"),
            (egui::Key::F5, "F5"),
            (egui::Key::ArrowLeft, "ArrowLeft"),
            (egui::Key::OpenBracket, "BracketLeft"),
            (egui::Key::Backtick, "Backquote"),
            (egui::Key::Equals, "Equal"),
            (egui::Key::Enter, "Enter"),
            (egui::Key::ShiftLeft, "ShiftLeft"),
        ] {
            assert!(key(from).is_some(), "{to}");
            assert_eq!(key(from), Key::from_code(to));
        }
    }
}
