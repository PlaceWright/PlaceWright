//! The window's keys and buttons as the engine's own.
//!
//! The window names its keys after the UI Events `code` table, as a page does, so
//! both go through the one table in [`Key::from_code`].

use placewright_core::input::{Devices, TouchPhase};
use placewright_script::{Key, MouseButton};
use winit::event::{MouseButton as WindowButton, TouchPhase as WindowPhase};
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
        WindowButton::Back => MouseButton::Back,
        _ => return None,
    })
}

/// What a finger on the window did.
pub fn phase(phase: WindowPhase) -> TouchPhase {
    match phase {
        WindowPhase::Started => TouchPhase::Began,
        WindowPhase::Moved => TouchPhase::Moved,
        WindowPhase::Ended => TouchPhase::Ended,
        WindowPhase::Cancelled => TouchPhase::Cancelled,
    }
}

/// What the computer has to play with. One whose screen feels fingers is still played
/// with a keyboard and a mouse.
pub fn devices() -> Devices {
    Devices {
        touch_screen: has_touch_screen(),
        ..Devices::default()
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn has_touch_screen() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_MAXIMUMTOUCHES};
    // SAFETY: it takes a number and gives one, and touches nothing of ours.
    unsafe { GetSystemMetrics(SM_MAXIMUMTOUCHES) > 0 }
}

/// Elsewhere it is known only once a finger touches the window.
#[cfg(not(windows))]
fn has_touch_screen() -> bool {
    false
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
