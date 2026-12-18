//! The roles of a game played alone, all in this process. This is the one place the
//! player decides how the roles are wired; everything after it calls the interfaces.
//!
//! The coordinator signs tickets with a key made at startup. The launcher starts
//! each game server on a thread of its own, listening on an in-memory network, with
//! its own handle on the SQLite file in the save folder; a client reaches it through
//! that network's connector. A server's word that a user has left comes back to the
//! coordinator on a channel, which the coordinator hears whenever it is called.

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use placewright_roles::{
    Coordinator, GameId, Identity, InProcessCoordinator, InProcessLauncher, JoinAnswer, JoinError,
    JoinRequest, LocalIdentity, PlaceId, RunningServer, ServerAddress, ServerId, ServerNotice,
    ServerRecord, ServerReport, ServerSpec, UserId,
};
use placewright_script::{Outcome, OutputLevel};
use placewright_store::SqliteDataStore;
use placewright_ticket::{Clock, TicketGate, TicketSigner};
use placewright_transport::{Connector, LoopbackListener, LoopbackNetwork};

use crate::host::{Served, ServerThread};
use crate::server::{Door, GameServer};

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
    /// Set when a script of the server writes an error, or the server fails.
    pub failed: Arc<AtomicBool>,
}

pub struct Roles {
    pub coordinator: Box<dyn Coordinator>,
    pub identity: Box<dyn Identity>,
    /// Reaches the address a join is answered with.
    pub connector: Box<dyn Connector>,
}

/// The machine's clock, as tickets read it: milliseconds since the Unix epoch.
fn wall_clock() -> Clock {
    Box::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64)
    })
}

impl Roles {
    /// The roles for one player and one place file, which a server reads when the
    /// launcher starts it; the data store is the SQLite file in the `save` folder.
    pub fn single_player(setup: ServerSetup, save: &Path) -> Result<Roles, String> {
        let network = LoopbackNetwork::new();
        let (tell, notices) = mpsc::channel();
        let launcher = {
            let network = network.clone();
            let save = save.to_owned();
            InProcessLauncher::new(move |spec| {
                let address = ServerAddress(format!("local:{}", spec.server));
                // The address is taken here, so a client can connect the moment the
                // join is answered.
                let listener = network
                    .listen(&address.0)
                    .map_err(|error| format!("cannot listen at `{address}`: {error}"))?;
                let start = {
                    let (spec, setup, save, tell) =
                        (spec.clone(), setup.clone(), save.clone(), tell.clone());
                    move || start_server(&spec, &setup, listener, &save, tell)
                };
                Ok(Box::new(LocalServer {
                    thread: ServerThread::spawn(address, start)?,
                    failed: Arc::clone(&setup.failed),
                }))
            })
        };
        let signer = TicketSigner::generate(wall_clock())?;
        let mut coordinator = InProcessCoordinator::new(Box::new(signer));
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GAME, PLACE, 1);
        Ok(Roles {
            coordinator: Box::new(Hearing {
                coordinator,
                notices,
            }),
            identity: Box::new(LocalIdentity::default()),
            connector: Box::new(network.connector()),
        })
    }
}

/// The coordinator, and the channel its servers' word arrives on. It hears that word
/// at the start of every call that can change anything.
struct Hearing {
    coordinator: InProcessCoordinator,
    notices: mpsc::Receiver<ServerNotice>,
}

impl Hearing {
    fn hear(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                ServerNotice::Left { game, server, user } => {
                    self.coordinator.leave(game, server, user);
                }
                other => eprintln!("warning: the coordinator does not know {other:?}"),
            }
        }
    }
}

impl Coordinator for Hearing {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError> {
        self.hear();
        self.coordinator.join(request)
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        self.hear();
        self.coordinator.leave(game, server, user);
    }

    fn servers(&self, game: GameId) -> Vec<ServerRecord> {
        self.coordinator.servers(game)
    }

    fn report(&mut self, report: &ServerReport) {
        self.hear();
        self.coordinator.report(report);
    }

    fn poll(&mut self) {
        self.hear();
        self.coordinator.poll();
    }
}

/// What the launcher holds of a game server: its thread. A server that fails marks
/// the run failed, as a script error does.
struct LocalServer {
    thread: ServerThread,
    failed: Arc<AtomicBool>,
}

impl RunningServer for LocalServer {
    fn address(&self) -> ServerAddress {
        self.thread.address()
    }

    fn stop(&mut self) {
        self.thread.stop();
    }

    fn exited(&mut self) -> Option<Result<(), String>> {
        let exit = self.thread.exited();
        if let Some(Err(_)) = &exit {
            self.failed.store(true, Ordering::Relaxed);
        }
        exit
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

/// Starts a game server, on its own thread: loads the place into a tree of its own,
/// opens its own handle on the game's data, lets in the holders of the coordinator's
/// tickets, and runs the scripts it was set up with.
fn start_server(
    spec: &ServerSpec,
    setup: &ServerSetup,
    listener: LoopbackListener,
    save: &Path,
    tell: mpsc::Sender<ServerNotice>,
) -> Result<Served, String> {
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
    let data = SqliteDataStore::open_in(save).map_err(|error| error.to_string())?;
    let gate = TicketGate::new(
        &spec.ticket_key,
        spec.game,
        spec.place,
        spec.server,
        wall_clock(),
    )?;
    let door = Door {
        gate,
        notices: Box::new(move |notice| {
            // A coordinator that is gone has nobody left to tell.
            let _ = tell.send(notice.clone());
        }),
    };
    let failed = Arc::clone(&setup.failed);
    let sink = output(move || failed.store(true, Ordering::Relaxed));
    let started = Instant::now();
    let clock = move || started.elapsed().as_secs_f64();
    let server = GameServer::start(model, Box::new(listener), door, sink, clock)?;
    for (name, source) in &setup.scripts {
        if server.run_source(name, source) == Outcome::Failed {
            setup.failed.store(true, Ordering::Relaxed);
        }
    }
    Ok(Served {
        server,
        data: Box::new(data),
        started,
    })
}
