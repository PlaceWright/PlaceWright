//! `placewright-cli run`: load a place, start its scripts and step the scheduler.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use placewright_character::Characters;
use placewright_physics::Physics;
use placewright_script::{Outcome, OutputLevel, RaycastHit, Runtime, DEFAULT_SCRIPT_TIMEOUT};

use crate::{load_place, note_skipped, CliError};

/// Steps per simulated second.
const STEP_RATE: f64 = 60.0;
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
                let path = rest
                    .next()
                    .ok_or_else(|| CliError::usage("`--script` needs a file"))?;
                scripts.push(path.clone());
            }
            "--animation" => {
                let pair = rest
                    .next()
                    .filter(|pair| pair.contains('='))
                    .ok_or_else(|| {
                        CliError::usage(
                            "`--animation` needs <id>=<file>, such as rbxassetid://1=walk.rbxm",
                        )
                    })?;
                let (id, path) = pair.split_once('=').unwrap_or_default();
                animations.push((id.to_owned(), path.to_owned()));
            }
            "--steps" => {
                let text = rest
                    .next()
                    .ok_or_else(|| CliError::usage("`--steps` needs a number"))?;
                steps = text.parse().map_err(|_| {
                    CliError::usage(format!("`--steps` needs a whole number, not `{text}`"))
                })?;
            }
            "--timeout" => {
                let text = rest
                    .next()
                    .ok_or_else(|| CliError::usage("`--timeout` needs a number of seconds"))?;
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
            flag if flag.starts_with('-') => {
                return Err(CliError::usage(format!("unknown option `{flag}`")));
            }
            path if place.is_none() => place = Some(path.to_owned()),
            extra => return Err(CliError::usage(format!("unexpected argument `{extra}`"))),
        }
    }
    let place = place.ok_or_else(|| CliError::usage("`run` needs a place file"))?;

    // Read every file before anything runs, so a bad path fails cleanly.
    let mut sources = Vec::new();
    for path in &scripts {
        let source = std::fs::read_to_string(path)
            .map_err(|error| CliError::failed(format!("cannot read `{path}`: {error}")))?;
        sources.push((path.clone(), source));
    }

    let mut clips = Vec::new();
    for (id, path) in &animations {
        let bytes = std::fs::read(path)
            .map_err(|error| CliError::failed(format!("cannot read `{path}`: {error}")))?;
        let clip = placewright_place::read_animation(&bytes)
            .map_err(|error| CliError::failed(format!("`{path}`: {error}")))?;
        clips.push((id.clone(), clip));
    }

    let (model, report) = load_place(&place)?;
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
        runtime.add_animation(&id, clip);
    }
    // The simulation runs inside each step, where the runtime says it goes: the
    // characters are driven, the world moves, and the characters settle.
    let physics = Rc::new(RefCell::new(Physics::new()));
    let mut characters = Characters::new();
    let world = Rc::clone(&physics);
    runtime.set_simulation(move |model, dt| {
        characters.step(&mut model.borrow_mut(), &mut world.borrow_mut(), dt);
    });
    // A script's ray is cast through the same world.
    runtime.set_raycast(move |query| {
        let physics = physics.borrow();
        let hit = physics.cast_ray_with(
            query.origin,
            query.direction,
            query.skip,
            query.ignore_water,
        )?;
        Some(RaycastHit {
            instance: hit.part,
            position: hit.point,
            normal: hit.normal,
            distance: hit.distance,
            material: hit.material,
        })
    });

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

    let dt = 1.0 / STEP_RATE;
    for _ in 0..steps {
        runtime.step(dt);
    }

    if failed.get() {
        Err(CliError::failed("a script raised an error"))
    } else {
        Ok(())
    }
}
