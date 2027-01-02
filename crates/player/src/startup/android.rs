//! Where the app starts on Android: its activity loads the player as a library and calls
//! `android_main` on a thread made for it. When that returns the activity finishes, and the
//! process with it, so each start of the game is in a process of its own.
//!
//! The system finds the function by its name, which giving it is `unsafe` for, as two could
//! have one name; the workspace denies that, and it is allowed in this module alone.
#![allow(unsafe_code)]

use winit::platform::android::activity::{AndroidApp, WindowManagerFlags};

use super::options::{parse, USAGE};
use crate::machine::program::Program;
use crate::machine::{hand, log};

/// More options of the command line, one word to a line, in the app's own folder. Nobody can
/// write there but the app, and whoever develops it where it is installed to be debugged.
const ARGUMENTS: &str = "arguments.txt";

// SAFETY: nothing else the app links has this name.
#[no_mangle]
fn android_main(app: AndroidApp) {
    log::start();
    hand::hold(app.clone());
    // A game is watched for longer than it is touched.
    app.set_window_flags(
        WindowManagerFlags::KEEP_SCREEN_ON,
        WindowManagerFlags::empty(),
    );
    match parse(&arguments(&app)) {
        Ok(options) => {
            crate::play(&options, &Program(app), Default::default(), false);
        }
        Err(error) => log::say(&format!("{error}\n\n{USAGE}")),
    }
}

/// What a command line would say: the folder the app may save in, which is the game's own,
/// the system's language, and then what the file of options has, which comes after and so
/// goes before.
fn arguments(app: &AndroidApp) -> Vec<String> {
    let mut words = Vec::new();
    let mut say = |flag: &str, value: String| words.extend([flag.to_owned(), value]);
    let config = app.config();
    if let Some(language) = config.language() {
        let country = config.country().map(|country| format!("-{country}"));
        say("--locale", language + &country.unwrap_or_default());
    }
    if let Some(folder) = app.internal_data_path() {
        say("--save", folder.display().to_string());
        let more = std::fs::read_to_string(folder.join(ARGUMENTS)).unwrap_or_default();
        words.extend(more.lines().map(str::to_owned));
    }
    words
}
