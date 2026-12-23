//! `placewright-cli run`: load a place, start its scripts and step the scheduler.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use placewright_script::{Outcome, OutputLevel, Runtime, DEFAULT_SCRIPT_TIMEOUT};
use placewright_simulation as simulation;
use placewright_simulation::pace::Pace;

use crate::{flags, load_place, note_skipped, read_file, CliError};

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
                let pair = rest.next().and_then(|pair| pair.split_once('='));
                animations.push(pair.ok_or_else(|| {
                    CliError::usage(
                        "`--animation` needs <id>=<file>, such as rbxassetid://1=walk.rbxm",
                    )
                })?);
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
    let place = place.ok_or_else(|| CliError::usage("`run` needs a place file"))?;

    // Read every file before anything runs, so a bad path fails cleanly.
    let mut sources = Vec::new();
    for path in scripts {
        let source = std::fs::read_to_string(path)
            .map_err(|error| CliError::failed(format!("cannot read `{path}`: {error}")))?;
        sources.push((path, source));
    }

    let mut clips = Vec::new();
    for (id, path) in animations {
        let bytes = read_file(path)?;
        let clip = placewright_place::read_animation(&bytes)
            .map_err(|error| CliError::failed(format!("`{path}`: {error}")))?;
        clips.push((id, clip));
    }

    let (model, report) = load_place(place)?;
    note_skipped(&report);

    let failed = Rc::new(Cell::new(false));
    let sink = {
        let failed = Rc::clone(&failed);
        move |level: OutputLevel, text: &str| match level {
            OutputLevel::Print => println!("{text}"),
            OutputLevel::Warn => eprintln!("warning: {text}"),
            OutputLevel::Error => {
                failed.set(true);
                eprintln!("error: {text}");
            }
        }
    };
    let runtime = Runtime::new(Rc::new(RefCell::new(model)), sink)
        .map_err(|error| CliError::failed(error.to_string()))?;
    let started = Instant::now();
    runtime.set_clock(move || started.elapsed().as_secs_f64());
    runtime.set_script_timeout(timeout);
    for (id, clip) in clips {
        runtime.add_animation(id, clip);
    }
    // No other side moves any of the characters.
    simulation::attach(&runtime, |_, _| true);

    runtime.start_scripts();
    // The one player of the place joins once its own scripts have started.
    runtime
        .add_local_player(&placewright_script::User::default())
        .map_err(|error| CliError::failed(format!("the player cannot join: {error}")))?;
    for (path, source) in &sources {
        if runtime.run_source(path, source) == Outcome::Failed {
            failed.set(true);
        }
    }

    for _ in 0..steps {
        runtime.step(Pace::step_length());
    }

    if failed.get() {
        Err(CliError::failed("a script raised an error"))
    } else {
        Ok(())
    }
}
