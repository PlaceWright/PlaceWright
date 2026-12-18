//! The roles of a game played alone, all in this process. This is the one place the
//! player decides how the roles are wired; everything after it calls the interfaces.
//!
//! The launcher's game server is a [`GameServer`] that listens on an in-memory
//! network, and a client reaches it through that network's connector. The server
//! runs in this thread for now, so whoever drives the frames also gives the hosted
//! servers their turn, through [`Hosted`].

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use placewright_roles::{
    Coordinator, DataStore, GameId, Identity, InProcessCoordinator, InProcessLauncher,
    LocalIdentity, PlaceId, RunningServer, ServerAddress, ServerSpec,
};
use placewright_script::{Outcome, OutputLevel};
use placewright_store::SqliteDataStore;
use placewright_transport::{Connector, LoopbackNetwork};

use crate::server::GameServer;

/// The game a place opened from a file belongs to. A place that was never published
/// has the game id and the place id 0.
pub const GAME: GameId = GameId(0);
pub const PLACE: PlaceId = PlaceId(0);

/// What a game server is started with, besides its place.
#[derive(Clone)]
pub struct ServerSetup {
    /// The place file.
    pub place: String,
    /// Scripts to run on the server once the place's own have started: each a name
    /// and its source.
    pub scripts: Vec<(String, String)>,
    /// Set when a script of the server writes an error.
    pub failed: Arc<AtomicBool>,
}

/// One game server that runs in this thread, and whether it was asked to stop.
struct HostedServer {
    server: GameServer,
    stopped: Rc<Cell<bool>>,
}

/// The game servers that run in this thread. They get no time of their own, so
/// whoever drives the frames pumps them. With no server hosted here, a pump does
/// nothing.
#[derive(Clone, Default)]
pub struct Hosted(Rc<RefCell<Vec<HostedServer>>>);

impl Hosted {
    /// Gives every hosted server a turn at the clock's reading `now`, in seconds,
    /// and lets go of the ones that were asked to stop.
    pub fn pump(&self, now: f64) {
        let mut servers = self.0.borrow_mut();
        servers.retain(|hosted| !hosted.stopped.get());
        for hosted in servers.iter_mut() {
            hosted.server.pump(now);
        }
    }
}

pub struct Roles {
    pub coordinator: Box<dyn Coordinator>,
    pub identity: Box<dyn Identity>,
    /// Reaches the address a join is answered with.
    pub connector: Box<dyn Connector>,
    pub hosted: Hosted,
}

impl Roles {
    /// The roles for one player and one place file, which a server reads when the
    /// launcher starts it; the data store is the SQLite file in the `save` folder.
    pub fn single_player(setup: ServerSetup, save: &Path) -> Result<Roles, String> {
        let store = SqliteDataStore::open_in(save).map_err(|error| error.to_string())?;
        let data: Rc<RefCell<dyn DataStore>> = Rc::new(RefCell::new(store));
        let network = LoopbackNetwork::new();
        let hosted = Hosted::default();
        let launcher = {
            let (network, hosted) = (network.clone(), hosted.clone());
            InProcessLauncher::new(move |spec| {
                let address = ServerAddress(format!("local:{}", spec.server));
                let server = start_server(spec, &setup, &network, &address)?;
                let stopped = Rc::new(Cell::new(false));
                hosted.0.borrow_mut().push(HostedServer {
                    server,
                    stopped: Rc::clone(&stopped),
                });
                Ok(Box::new(LocalServer {
                    address,
                    stopped,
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
            connector: Box::new(network.connector()),
            hosted,
        })
    }
}

/// What the launcher holds of a game server that runs in this thread.
struct LocalServer {
    address: ServerAddress,
    stopped: Rc<Cell<bool>>,
    /// Where the server's lasting state goes.
    #[expect(dead_code, reason = "nothing a script can call stores data yet")]
    data: Rc<RefCell<dyn DataStore>>,
}

impl RunningServer for LocalServer {
    fn address(&self) -> ServerAddress {
        self.address.clone()
    }

    fn stop(&mut self) {
        self.stopped.set(true);
    }

    fn exited(&mut self) -> Option<Result<(), String>> {
        self.stopped.get().then_some(Ok(()))
    }
}

/// Where a side's script output goes: `print` to standard output, warnings and
/// errors to standard error. `failed` is called for each error.
pub fn output(failed: impl Fn() + 'static) -> impl Fn(OutputLevel, &str) + 'static {
    move |level: OutputLevel, text: &str| match level {
        OutputLevel::Print => println!("{text}"),
        OutputLevel::Warn => eprintln!("warning: {text}"),
        OutputLevel::Error => {
            failed();
            eprintln!("error: {text}");
        }
    }
}

/// Starts a game server: loads the place into a tree of its own, listens at the
/// address, and runs the scripts it was set up with.
fn start_server(
    spec: &ServerSpec,
    setup: &ServerSetup,
    network: &LoopbackNetwork,
    address: &ServerAddress,
) -> Result<GameServer, String> {
    if (spec.game, spec.place) != (GAME, PLACE) {
        return Err(format!(
            "place {} of game {} is not the one opened",
            spec.place, spec.game
        ));
    }
    let path = &setup.place;
    let bytes = std::fs::read(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&bytes, &classes)
        .map_err(|error| format!("cannot load `{path}`: {error}"))?;
    let listener = network
        .listen(&address.0)
        .map_err(|error| format!("cannot listen at `{address}`: {error}"))?;
    let failed = Arc::clone(&setup.failed);
    let sink = output(move || failed.store(true, Ordering::Relaxed));
    let started = Instant::now();
    let clock = move || started.elapsed().as_secs_f64();
    let server = GameServer::start(model, Box::new(listener), sink, clock)?;
    for (name, source) in &setup.scripts {
        if server.run_source(name, source) == Outcome::Failed {
            setup.failed.store(true, Ordering::Relaxed);
        }
    }
    Ok(server)
}
