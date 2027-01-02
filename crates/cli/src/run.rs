//! `placewright-cli run`: load a place, start its scripts and step the scheduler.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use placewright_assets::disk;
use placewright_native::loose;
use placewright_roles::BUILD_ID;
use placewright_script::{terminal_output, Outcome, Runtime, DEFAULT_SCRIPT_TIMEOUT};
use placewright_simulation::{
    self as simulation, animations::AnimationFeed, details::DetailFeed, models::ModelFeed, MeshFeed,
};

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
    let mut model = load_place(&alone)?;
    let unions = loose::mesh_unions(&mut model, &alone.assets);
    for (name, why) in &unions.boxes {
        eprintln!("placewright: warning: {name} collides as its box: {why}");
    }

    let failed = Rc::new(Cell::new(false));
    let sink = {
        let failed = Rc::clone(&failed);
        terminal_output(move || failed.set(true))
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
    let world = simulation::attach(&runtime, |_, _| true);
    // The meshes parts collide as, from the place's assets folder.
    // The game's own animations come from there too.
    let around = loose::Around {
        name: alone.name,
        assets: alone.assets,
        game: alone.game,
    };
    let beside = loose::beside(&around, &unions, BUILD_ID).map_err(CliError::failed)?;
    let mut meshes = MeshFeed::new(beside.loader());
    let mut animations = AnimationFeed::new(beside.loader());
    runtime.feed_animations();
    // And its models, and what is said of its assets.
    let mut models = ModelFeed::new(beside.loader());
    let mut details = DetailFeed::new(beside.loader());
    runtime.feed_models();
    runtime.feed_details();
    // It is in memory, so it comes at once: the index, and then the list.
    for _ in 0..4 {
        details.run(&runtime, 0.0);
    }

    runtime.start_scripts();
    // The one player of the place joins once its own scripts have started.
    runtime
        .add_local_player(&placewright_script::User::default())
        .map_err(|error| CliError::failed(format!("the player cannot join: {error}")))?;
    for (path, source) in &sources {
        if runtime.run_file(path, source, "Script") == Outcome::Failed {
            failed.set(true);
        }
    }

    for _ in 0..steps {
        let now = started.elapsed().as_secs_f64();
        if let Some(warning) = meshes.run(&runtime.model().borrow(), &world, now) {
            eprintln!("warning: {warning}");
        }
        animations.run(&runtime, now, &|| true);
        details.run(&runtime, now);
        models.run(&runtime, now);
        simulation::step(&runtime, &|_| true);
    }

    if failed.get() {
        Err(CliError::failed("a script raised an error"))
    } else {
        Ok(())
    }
}
