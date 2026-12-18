//! The roles of a game played alone, all in this process. This is the one place the
//! player decides how the roles are wired; everything after it calls the interfaces.
//!
//! The launcher's game server is the place loaded into a runtime, in this thread.
//! There is no transport yet, so a client that has joined is handed the server's own
//! runtime in place of a connection to it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use placewright_character::Characters;
use placewright_physics::Physics;
use placewright_roles::{
    Coordinator, DataStore, GameId, Identity, InProcessCoordinator, InProcessLauncher,
    LocalIdentity, PlaceId, RunningServer, ServerAddress, ServerSpec,
};
use placewright_script::{OutputLevel, RaycastHit, Runtime, DEFAULT_SCRIPT_TIMEOUT};
use placewright_store::SqliteDataStore;

/// The game a place opened from a file belongs to. A place that was never published
/// has the game id and the place id 0.
pub const GAME: GameId = GameId(0);
pub const PLACE: PlaceId = PlaceId(0);

/// A game server the launcher has started.
pub struct Game {
    pub runtime: Runtime,
    /// When its clock started.
    pub started: Instant,
}

/// The games that have started and that no client has connected to yet.
type Started = Rc<RefCell<HashMap<ServerAddress, Game>>>;

pub struct Roles {
    pub coordinator: Box<dyn Coordinator>,
    pub identity: Box<dyn Identity>,
    started: Started,
}

impl Roles {
    /// The roles for one player and one place file, which a server reads when the
    /// launcher starts it; the data store is the SQLite file in the `save` folder.
    /// `failed` is set when a script writes an error.
    pub fn single_player(
        place: &str,
        save: &Path,
        failed: &Rc<Cell<bool>>,
    ) -> Result<Roles, String> {
        let store = SqliteDataStore::open_in(save).map_err(|error| error.to_string())?;
        let data: Rc<RefCell<dyn DataStore>> = Rc::new(RefCell::new(store));
        let started = Started::default();
        let launcher = {
            let (place, failed, started) = (place.to_owned(), Rc::clone(failed), started.clone());
            InProcessLauncher::new(move |spec| {
                let address = ServerAddress(format!("local:{}", spec.server));
                let game = start_server(spec, &place, &failed)?;
                started.borrow_mut().insert(address.clone(), game);
                Ok(Box::new(LocalServer {
                    address,
                    stopped: false,
                    data: Rc::clone(&data),
                }))
            })
        };
        let mut coordinator = InProcessCoordinator::new();
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GAME, PLACE, 1);
        Ok(Roles {
            coordinator: Box::new(coordinator),
            identity: Box::new(LocalIdentity::default()),
            started,
        })
    }

    /// Connects to the server at an address a join was answered with. Each server
    /// can be connected to once.
    pub fn connect(&self, address: &ServerAddress) -> Result<Game, String> {
        self.started
            .borrow_mut()
            .remove(address)
            .ok_or_else(|| format!("there is no server at `{address}`"))
    }
}

/// What the launcher holds of a game that runs in this thread.
struct LocalServer {
    address: ServerAddress,
    stopped: bool,
    /// Where the server's lasting state goes.
    #[expect(dead_code, reason = "nothing a script can call stores data yet")]
    data: Rc<RefCell<dyn DataStore>>,
}

impl RunningServer for LocalServer {
    fn address(&self) -> ServerAddress {
        self.address.clone()
    }

    fn stop(&mut self) {
        self.stopped = true;
    }

    fn exited(&mut self) -> Option<Result<(), String>> {
        self.stopped.then_some(Ok(()))
    }
}

/// Starts a game server: loads the place, gives it its clock and its physics, and
/// starts its scripts.
fn start_server(spec: &ServerSpec, place: &str, failed: &Rc<Cell<bool>>) -> Result<Game, String> {
    if (spec.game, spec.place) != (GAME, PLACE) {
        return Err(format!(
            "place {} of game {} is not the one opened",
            spec.place, spec.game
        ));
    }
    let runtime = load(place, failed)?;
    let started = Instant::now();
    runtime.set_clock(move || started.elapsed().as_secs_f64());
    runtime.set_script_timeout(DEFAULT_SCRIPT_TIMEOUT);
    // Physics runs inside each step, where the runtime says the simulation goes.
    let physics = Rc::new(RefCell::new(Physics::new()));
    let mut characters = Characters::new();
    let world = Rc::clone(&physics);
    runtime.set_simulation(move |model, dt| {
        characters.step(&mut model.borrow_mut(), &mut world.borrow_mut(), dt);
    });
    // A script's ray is cast through the same world.
    runtime.set_raycast(move |query| {
        let physics = physics.borrow();
        let hit = physics.cast_ray(query.origin, query.direction, query.skip)?;
        Some(RaycastHit {
            instance: hit.part,
            position: hit.point,
            normal: hit.normal,
            distance: hit.distance,
        })
    });
    runtime.start_scripts();
    Ok(Game { runtime, started })
}

fn load(path: &str, failed: &Rc<Cell<bool>>) -> Result<Runtime, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&bytes, &classes)
        .map_err(|error| format!("cannot load `{path}`: {error}"))?;
    let failed = Rc::clone(failed);
    let sink = move |level: OutputLevel, text: &str| match level {
        OutputLevel::Print => println!("{text}"),
        OutputLevel::Warn => eprintln!("warning: {text}"),
        OutputLevel::Error => {
            failed.set(true);
            eprintln!("error: {text}");
        }
    };
    Runtime::new(Rc::new(RefCell::new(model)), sink).map_err(|error| error.to_string())
}
