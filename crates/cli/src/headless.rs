//! A place on a runtime with no window: what `run` and `test` step.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use placewright_core::{DataModel, InstanceId};
use placewright_native::loose;
use placewright_project::Alone;
use placewright_roles::BUILD_ID;
use placewright_script::{OutputSink, Runtime, User};
use placewright_simulation::{
    self as simulation, animations::AnimationFeed, details::DetailFeed, models::ModelFeed,
    MeshFeed, World,
};

use crate::CliError;

/// A runtime that plays the whole place, the server's side and the player's, with what
/// its assets folder has for it.
pub(crate) struct Headless {
    pub runtime: Runtime,
    world: World,
    started: Instant,
    meshes: MeshFeed,
    animations: AnimationFeed,
    models: ModelFeed,
    details: DetailFeed,
}

impl Headless {
    /// Takes the tree of `alone`. No script has started yet.
    pub(crate) fn new(
        mut model: DataModel,
        alone: &Alone,
        sink: impl OutputSink + 'static,
    ) -> Result<Headless, CliError> {
        let unions = loose::mesh_unions(&mut model, &alone.assets);
        for (name, why) in &unions.boxes {
            eprintln!("placewright: warning: {name} collides as its box: {why}");
        }
        let runtime = Runtime::new(Rc::new(RefCell::new(model)), sink)
            .map_err(|error| CliError::failed(error.to_string()))?;
        let started = Instant::now();
        runtime.set_clock(move || started.elapsed().as_secs_f64());
        // No other side moves any of the characters.
        let world = simulation::attach(&runtime, |_, _| true);
        // The meshes parts collide as, from the place's assets folder.
        // The game's own animations come from there too.
        let around = loose::Around {
            name: alone.name.clone(),
            assets: alone.assets.clone(),
            game: alone.game.clone(),
        };
        let beside = loose::beside(&around, &unions, BUILD_ID).map_err(CliError::failed)?;
        let meshes = MeshFeed::new(beside.loader());
        let animations = AnimationFeed::new(beside.loader());
        runtime.feed_animations();
        // And its models, and what is said of its assets.
        let models = ModelFeed::new(beside.loader());
        let mut details = DetailFeed::new(beside.loader());
        runtime.feed_models();
        runtime.feed_details();
        // It is in memory, so it comes at once: the index, and then the list.
        for _ in 0..4 {
            details.run(&runtime, 0.0);
        }
        Ok(Headless {
            runtime,
            world,
            started,
            meshes,
            animations,
            models,
            details,
        })
    }

    /// Starts the place's own scripts. Its one player joins once they have.
    pub(crate) fn start(&self) -> Result<InstanceId, CliError> {
        self.runtime.start_scripts();
        self.runtime
            .add_local_player(&User::default())
            .map_err(|error| CliError::failed(format!("the player cannot join: {error}")))
    }

    /// One step of 1/60 of a second.
    pub(crate) fn step(&mut self) {
        let runtime = &self.runtime;
        let now = self.started.elapsed().as_secs_f64();
        if let Some(warning) = self.meshes.run(&runtime.model().borrow(), &self.world, now) {
            eprintln!("warning: {warning}");
        }
        self.animations.run(runtime, now, &|| true);
        self.details.run(runtime, now);
        self.models.run(runtime, now);
        simulation::step(runtime, &|_| true);
    }
}
