//! The editor's window.
//!
//! `placewright-editor [<place>] [--hidden] [--picture <file.png>]` opens the window, with
//! the place given open in it. With `--hidden` the window is never shown, and with
//! `--picture` its picture is written once all of it has come, and the editor closes: both
//! are for checks that run by themselves.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

use placewright_editor::shell::{self, Options};
use placewright_editor::{settings, Editor};

fn options(given: impl Iterator<Item = std::ffi::OsString>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut given = given;
    while let Some(word) = given.next() {
        match word.to_str() {
            Some("--hidden") => options.hidden = true,
            Some("--picture") => {
                let file = given.next().ok_or("`--picture` needs a file to write")?;
                options.picture = Some(file.into());
            }
            Some("--gpu") => match given.next().as_deref().and_then(|gpu| gpu.to_str()) {
                Some("software") => options.software = true,
                _ => return Err("`--gpu` is to be `software`".to_owned()),
            },
            Some(flag) if flag.starts_with("--") => {
                return Err(format!("there is no option `{flag}`"))
            }
            _ if options.place.is_some() => return Err("one place at a time is opened".to_owned()),
            _ => options.place = Some(word.into()),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let ran = options(std::env::args_os().skip(1)).and_then(|options| {
        // A check by itself leaves the person's own preferences alone.
        let folder = settings::of_user().filter(|_| !options.hidden);
        let mut editor = Editor::new(folder);
        // One nobody sees has no way to the person's keys, and sends nothing.
        if !options.hidden && options.picture.is_none() {
            let means = placewright_editor::assets::uploading::Means::of_user();
            editor.state.assets.uploading.set_means(means);
        }
        shell::run(editor, options)
    });
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("placewright-editor: {why}");
            ExitCode::FAILURE
        }
    }
}
