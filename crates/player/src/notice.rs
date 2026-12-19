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

/// A release build for Windows is a window program, which Windows starts with no
/// console: started from one, with its output not sent elsewhere, it writes to that
/// console. Does nothing when its output already goes somewhere, as from `cargo
/// run`, a pipe or a file.
#[cfg(windows)]
pub fn attach_console() {
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
    };
    // SAFETY: both calls take plain values and only read the process's handles.
    unsafe {
        if GetStdHandle(STD_ERROR_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Elsewhere a program always has the output it was started with.
#[cfg(not(windows))]
pub fn attach_console() {}
