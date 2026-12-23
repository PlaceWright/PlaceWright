//! The window's keys and buttons as the engine's own.
//!
//! The window names its keys after the UI Events `code` table, as a page does, so
//! both go through the one table in [`Key::from_code`].

use placewright_script::{Key, MouseButton};
use winit::event::MouseButton as WindowButton;
use winit::keyboard::KeyCode;

/// The engine's key for a physical key, if it has one.
pub fn key(code: KeyCode) -> Option<Key> {
    // A key code's debug form is its name in the `code` table.
    Key::from_code(&format!("{code:?}"))
}

/// The engine's button for a mouse button, if it has one.
pub fn button(button: WindowButton) -> Option<MouseButton> {
    Some(match button {
        WindowButton::Left => MouseButton::Left,
        WindowButton::Right => MouseButton::Right,
        WindowButton::Middle => MouseButton::Middle,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_names_its_keys_as_a_page_does() {
        let named = [
            (KeyCode::KeyW, Key::W),
            (KeyCode::Digit0, Key::Zero),
            (KeyCode::Space, Key::Space),
            (KeyCode::Enter, Key::Return),
            (KeyCode::ArrowUp, Key::Up),
            (KeyCode::ShiftLeft, Key::LeftShift),
            (KeyCode::SuperLeft, Key::LeftSuper),
            (KeyCode::ContextMenu, Key::Menu),
            (KeyCode::Backquote, Key::Backquote),
            (KeyCode::Numpad7, Key::KeypadSeven),
            (KeyCode::NumpadEqual, Key::KeypadEquals),
            (KeyCode::F12, Key::F12),
        ];
        for (code, key) in named {
            assert_eq!(super::key(code), Some(key), "{code:?}");
        }
        assert_eq!(super::key(KeyCode::Lang1), None);
    }
}
