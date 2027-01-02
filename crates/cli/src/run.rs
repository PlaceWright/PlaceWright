//! `placewright-cli run`: load a place, start its scripts and step the scheduler.

use std::cell::Cell;
use std::rc::Rc;

use placewright_assets::disk;
use placewright_script::{terminal_output, Outcome, DEFAULT_SCRIPT_TIMEOUT};

use crate::headless::Headless;
use crate::{flags, load_place, read_file, CliError};

/// Steps run when `--steps` is not given: one simulated second.
const DEFAULT_STEPS: u64 = 60;

/// Parses the arguments, runs the place and prints what its scripts print.
///
/// `print` goes to standard output; warnings and errors go to standard error. The
/// command fails if any script or listener raised an error.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let mut place = None;
    let mut scripts = Vec::new();
    let mut animations = Vec::new();
    let mut steps = DEFAULT_STEPS;
    let mut timeout = DEFAULT_SCRIPT_TIMEOUT;

    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--script" => {
                scripts.push(flags::value(&mut rest, "`--script` needs a file")?);
            }
            "--animation" => {
                let pair = placewright_place::animation_flag(rest.next());
                animations.push(pair.map_err(CliError::usage)?);
            }
            "--steps" => {
                let text = flags::value(&mut rest, "`--steps` needs a number")?;
                steps = text.parse().map_err(|_| {
                    CliError::usage(format!("`--steps` needs a whole number, not `{text}`"))
                })?;
            }
            "--timeout" => {
                let text = flags::value(&mut rest, "`--timeout` needs a number of seconds")?;
                timeout = text
                    .parse()
                    .ok()
                    .filter(|seconds: &f64| *seconds >= 0.0)
                    .ok_or_else(|| {
                        CliError::usage(format!(
                            "`--timeout` needs a number of seconds, not `{text}`"
                        ))
                    })?;
            }
            other => flags::path("", &mut place, other)?,
        }
    }
    let place = place.ok_or_else(|| CliError::usage("`run` needs a place"))?;

    // Read every file before anything runs, so a bad path fails cleanly.
    let mut sources = Vec::new();
    for path in scripts {
        sources.push((path, disk::read_text(path).map_err(CliError::failed)?));
    }

    let mut clips = Vec::new();
    for (id, path) in animations {
        let bytes = read_file(path)?;
        let clip = placewright_place::read_animation(&bytes)
            .map_err(|error| CliError::failed(format!("`{path}`: {error}")))?;
        clips.push((id, clip));
    }

    let alone = placewright_project::alone(place.as_ref());
    let model = load_place(&alone)?;
    let failed = Rc::new(Cell::new(false));
    let sink = {
        let failed = Rc::clone(&failed);
        terminal_output(move || failed.set(true))
    };
    let mut game = Headless::new(model, &alone, sink)?;
    game.runtime.set_script_timeout(timeout);
    for (id, clip) in clips {
        game.runtime.add_animation(id, clip);
    }

    game.start()?;
    for (path, source) in &sources {
        if game.runtime.run_file(path, source, "Script") == Outcome::Failed {
            failed.set(true);
        }
    }
    for _ in 0..steps {
        game.step();
    }

    if failed.get() {
        Err(CliError::failed("a script raised an error"))
    } else {
        Ok(())
    }
}
