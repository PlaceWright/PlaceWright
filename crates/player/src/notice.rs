//! Words for a player who started the game from its icon and may see no console:
//! on Windows a message box, elsewhere standard error alone.
//!
//! `MessageBoxW` is a foreign function, and calling one is `unsafe`, which the
//! workspace denies; it is allowed in this module alone.
#![allow(unsafe_code)]

/// Shows `text` in a box and waits for the player to close it.
#[cfg(windows)]
pub fn show(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, caption) = (wide(text), wide("The game cannot start"));
    // SAFETY: both strings end with a zero and outlive the call; no owner window.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Standard error has the words already.
#[cfg(not(windows))]
pub fn show(_: &str) {}
