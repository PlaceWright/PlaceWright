//! The launcher: the game servers of one machine.

use std::fmt;

use crate::{GameId, PlaceId, ServerAddress, ServerId, ServerReply, TicketKey};

/// The server a coordinator asks a launcher for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerSpec {
    pub game: GameId,
    pub place: PlaceId,
    /// The id the coordinator has given the new server.
    pub server: ServerId,
    /// The server's name among all that ever run, which scripts read as `game.JobId`.
    pub job: String,
    /// Its `PrivateServerId`, if it is reserved.
    pub private_server: Option<String>,
    /// What the server checks the coordinator's tickets with.
    pub ticket_key: TicketKey,
    /// The most players it takes.
    pub max_players: usize,
}

/// How a server a launcher runs is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerState {
    Running,
    /// Asked to stop, and not yet seen to have exited.
    Stopping,
}

/// One server a launcher runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerStatus {
    pub game: GameId,
    pub place: PlaceId,
    pub server: ServerId,
    pub address: ServerAddress,
    pub state: ServerState,
}

/// Why a server is no longer running.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Exit {
    /// The launcher was asked to stop it.
    Stopped,
    /// It ended by itself, cleanly.
    Finished,
    /// It ended by itself with an error.
    Failed(String),
}

/// What a launcher tells the coordinator of a server that has exited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerReport {
    pub game: GameId,
    pub server: ServerId,
    pub exit: Exit,
}

/// A launcher could not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LaunchError {
    /// The launcher runs no such server.
    UnknownServer,
    /// It already runs a server with this id.
    AlreadyRunning,
    /// Every server this launcher may run at once is running: it has no room for
    /// another, such as no free port, until one exits.
    Full,
    /// The launcher's machine did not answer: it may be gone.
    Unreachable,
    /// The server could not be started.
    Failed(String),
}

impl From<String> for LaunchError {
    fn from(why: String) -> Self {
        LaunchError::Failed(why)
    }
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LaunchError::UnknownServer => f.write_str("the launcher runs no such server"),
            LaunchError::AlreadyRunning => f.write_str("the launcher already runs that server"),
            LaunchError::Full => f.write_str("the game is full for now: try again in a moment"),
            LaunchError::Unreachable => {
                f.write_str("the machine that was to host the server does not answer")
            }
            LaunchError::Failed(why) => write!(f, "the server could not be started: {why}"),
        }
    }
}

impl std::error::Error for LaunchError {}

/// A launcher did not answer: its machine or its process is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreachable;

impl fmt::Display for Unreachable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the launcher does not answer")
    }
}

impl std::error::Error for Unreachable {}

/// Where a launcher sends word of an exit the moment it sees one: the
/// coordinator's [`report`](crate::Coordinator::report), however it is reached.
pub type ReportSink = Box<dyn FnMut(&ServerReport)>;

/// Manages the game servers on its own machine.
pub trait Launcher {
    /// Starts a server and keeps track of it. Returns where clients reach it.
    fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError>;

    /// Asks a server to stop. It stays listed, as [`ServerState::Stopping`], until
    /// [`poll`](Launcher::poll) sees that it has exited.
    fn stop(&mut self, game: GameId, server: ServerId) -> Result<(), LaunchError>;

    /// Carries the coordinator's answer to what a server asked, numbered as the server
    /// numbered it. A server that is gone hears nothing.
    fn tell(&mut self, game: GameId, server: ServerId, number: u64, reply: &ServerReply);

    /// Every server this launcher runs, in the order they were started, each with
    /// where clients reach it now.
    fn servers(&self) -> Vec<ServerStatus>;

    /// Says where word of an exit goes. Without one, exits are only told to
    /// [`poll`](Launcher::poll).
    fn report_to(&mut self, sink: ReportSink);

    /// The launcher's own look at its servers, made as often as it likes: the ones
    /// that have exited are forgotten and each is told to the sink at once.
    fn watch(&mut self);

    /// The coordinator's question, asked in case a launcher has died and can say
    /// nothing: looks as [`watch`](Launcher::watch) does and returns every report
    /// not yet returned here. An exit may so be told twice, once to the sink and
    /// once here, and the coordinator takes the second as it took the first.
    fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable>;
}

/// A game server as the in-process launcher holds it. Whoever wires the roles
/// together says what a server is: a game in the same thread, a thread, a child
/// process.
pub trait RunningServer {
    /// Where clients reach it now. It may change while the server runs.
    fn address(&self) -> ServerAddress;

    /// Asks it to stop. It need not have stopped when this returns.
    fn stop(&mut self);

    /// Hands it the coordinator's answer to what it asked under that number.
    fn tell(&mut self, number: u64, reply: &ServerReply);

    /// `None` while it runs; once it has exited, whether it ended cleanly or with
    /// what error.
    fn exited(&mut self) -> Option<Result<(), String>>;
}

struct Tracked {
    status: ServerStatus,
    server: Box<dyn RunningServer>,
}

type Start = dyn FnMut(&ServerSpec) -> Result<Box<dyn RunningServer>, LaunchError>;

/// A launcher that lives in the caller's process and starts servers by calling the
/// function it was made with. An error that is words alone is
/// [`LaunchError::Failed`].
pub struct InProcessLauncher {
    start: Box<Start>,
    servers: Vec<Tracked>,
    sink: Option<ReportSink>,
    /// The exits seen and not yet returned from `poll`.
    unpolled: Vec<ServerReport>,
}

impl InProcessLauncher {
    pub fn new(
        start: impl FnMut(&ServerSpec) -> Result<Box<dyn RunningServer>, LaunchError> + 'static,
    ) -> Self {
        InProcessLauncher {
            start: Box::new(start),
            servers: Vec::new(),
            sink: None,
            unpolled: Vec::new(),
        }
    }

    fn find(&mut self, game: GameId, server: ServerId) -> Option<&mut Tracked> {
        self.servers
            .iter_mut()
            .find(|tracked| tracked.status.game == game && tracked.status.server == server)
    }
}

impl Launcher for InProcessLauncher {
    fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError> {
        if self.find(spec.game, spec.server).is_some() {
            return Err(LaunchError::AlreadyRunning);
        }
        let server = (self.start)(spec)?;
        let address = server.address();
        self.servers.push(Tracked {
            status: ServerStatus {
                game: spec.game,
                place: spec.place,
                server: spec.server,
                address: address.clone(),
                state: ServerState::Running,
            },
            server,
        });
        Ok(address)
    }

    fn stop(&mut self, game: GameId, server: ServerId) -> Result<(), LaunchError> {
        let tracked = self.find(game, server).ok_or(LaunchError::UnknownServer)?;
        if tracked.status.state != ServerState::Stopping {
            tracked.status.state = ServerState::Stopping;
            tracked.server.stop();
        }
        Ok(())
    }

    fn tell(&mut self, game: GameId, server: ServerId, number: u64, reply: &ServerReply) {
        if let Some(tracked) = self.find(game, server) {
            tracked.server.tell(number, reply);
        }
    }

    fn servers(&self) -> Vec<ServerStatus> {
        self.servers
            .iter()
            .map(|tracked| ServerStatus {
                // Where it is now: a server can move, as a QUIC server does with each
                // new certificate.
                address: tracked.server.address(),
                ..tracked.status.clone()
            })
            .collect()
    }

    fn report_to(&mut self, sink: ReportSink) {
        self.sink = Some(sink);
    }

    fn watch(&mut self) {
        let mut reports = Vec::new();
        self.servers.retain_mut(|tracked| {
            let Some(end) = tracked.server.exited() else {
                return true;
            };
            let exit = match end {
                Err(error) => Exit::Failed(error),
                Ok(()) if tracked.status.state == ServerState::Stopping => Exit::Stopped,
                Ok(()) => Exit::Finished,
            };
            reports.push(ServerReport {
                game: tracked.status.game,
                server: tracked.status.server,
                exit,
            });
            false
        });
        if let Some(sink) = &mut self.sink {
            reports.iter().for_each(sink);
        }
        self.unpolled.append(&mut reports);
    }

    fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable> {
        self.watch();
        Ok(std::mem::take(&mut self.unpolled))
    }
}

/// A server for tests that runs nothing: it exits when it is stopped or when the
/// test ends it through the handle.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// The test's hold on every server a launcher from [`launcher`] has started.
    #[derive(Clone, Default)]
    pub struct Started(Rc<RefCell<Vec<(ServerSpec, End)>>>, Told);

    /// What each server was told, with the number it asked under.
    type Told = Rc<RefCell<Vec<(ServerId, u64, ServerReply)>>>;

    /// How a server has ended, once it has, and where it is now.
    type End = Rc<RefCell<Option<Result<(), String>>>>;

    /// Where each server is, when a test has moved it.
    type Moved = Rc<RefCell<Vec<(ServerId, ServerAddress)>>>;

    thread_local! {
        static MOVED: Moved = Moved::default();
    }

    impl Started {
        pub fn specs(&self) -> Vec<ServerSpec> {
            self.0
                .borrow()
                .iter()
                .map(|(spec, _)| spec.clone())
                .collect()
        }

        /// What the servers were told since the last time.
        pub fn told(&self) -> Vec<(ServerId, u64, ServerReply)> {
            std::mem::take(&mut *self.1.borrow_mut())
        }

        /// Makes a server exit by itself.
        pub fn end(&self, server: ServerId, how: Result<(), String>) {
            let started = self.0.borrow();
            let (_, end) = started
                .iter()
                .find(|(spec, _)| spec.server == server)
                .expect("the server was started");
            *end.borrow_mut() = Some(how);
        }

        /// Makes a server say it is now at another address.
        pub fn move_to(&self, server: ServerId, address: &str) {
            MOVED.with(|moved| {
                moved
                    .borrow_mut()
                    .push((server, ServerAddress(address.to_owned())))
            });
        }
    }

    struct Fake {
        server: ServerId,
        address: ServerAddress,
        end: End,
        told: Told,
    }

    impl RunningServer for Fake {
        fn address(&self) -> ServerAddress {
            MOVED.with(|moved| {
                let moved = moved.borrow();
                let last = moved
                    .iter()
                    .rev()
                    .find(|(server, _)| *server == self.server);
                last.map_or_else(|| self.address.clone(), |(_, address)| address.clone())
            })
        }
        fn stop(&mut self) {
            self.end.borrow_mut().get_or_insert(Ok(()));
        }
        fn tell(&mut self, number: u64, reply: &ServerReply) {
            let told = (self.server, number, reply.clone());
            self.told.borrow_mut().push(told);
        }
        fn exited(&mut self) -> Option<Result<(), String>> {
            self.end.borrow().clone()
        }
    }

    pub fn launcher() -> (InProcessLauncher, Started) {
        let started = Started::default();
        let seen = started.clone();
        let launcher = InProcessLauncher::new(move |spec| {
            let end = End::default();
            seen.0.borrow_mut().push((spec.clone(), Rc::clone(&end)));
            Ok(Box::new(Fake {
                server: spec.server,
                address: ServerAddress(format!("fake:{}", spec.server)),
                end,
                told: Rc::clone(&seen.1),
            }))
        });
        (launcher, started)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: GameId = GameId(7);

    fn spec(server: u64) -> ServerSpec {
        ServerSpec {
            game: GAME,
            place: PlaceId(1),
            server: ServerId(server),
            job: format!("job{server}"),
            private_server: None,
            ticket_key: TicketKey([0; 32]),
            max_players: 50,
        }
    }

    #[test]
    fn a_started_server_is_tracked() {
        let (mut launcher, started) = fake::launcher();
        assert!(launcher.servers().is_empty());
        let address = launcher.start(&spec(1)).unwrap();
        launcher.start(&spec(2)).unwrap();
        assert_eq!(started.specs(), [spec(1), spec(2)]);
        let servers = launcher.servers();
        assert_eq!(servers.len(), 2);
        assert_eq!(
            servers[0],
            ServerStatus {
                game: GAME,
                place: PlaceId(1),
                server: ServerId(1),
                address,
                state: ServerState::Running,
            }
        );
        assert!(launcher.poll().unwrap().is_empty());
        assert_eq!(launcher.start(&spec(1)), Err(LaunchError::AlreadyRunning));
    }

    #[test]
    fn a_server_that_exits_by_itself_is_reported_once() {
        let (mut launcher, started) = fake::launcher();
        launcher.start(&spec(1)).unwrap();
        launcher.start(&spec(2)).unwrap();
        launcher.start(&spec(3)).unwrap();
        started.end(ServerId(1), Ok(()));
        started.end(ServerId(3), Err("it fell over".to_owned()));
        let report = |server, exit| ServerReport {
            game: GAME,
            server: ServerId(server),
            exit,
        };
        assert_eq!(
            launcher.poll().unwrap(),
            [
                report(1, Exit::Finished),
                report(3, Exit::Failed("it fell over".to_owned()))
            ]
        );
        assert!(launcher.poll().unwrap().is_empty());
        let left: Vec<_> = launcher.servers().iter().map(|s| s.server).collect();
        assert_eq!(left, [ServerId(2)]);
    }

    #[test]
    fn a_stopped_server_is_listed_as_stopping_until_it_has_exited() {
        let (mut launcher, _started) = fake::launcher();
        launcher.start(&spec(1)).unwrap();
        launcher.stop(GAME, ServerId(1)).unwrap();
        assert_eq!(launcher.servers()[0].state, ServerState::Stopping);
        assert_eq!(
            launcher.poll().unwrap(),
            [ServerReport {
                game: GAME,
                server: ServerId(1),
                exit: Exit::Stopped
            }]
        );
        assert!(launcher.servers().is_empty());
        assert_eq!(
            launcher.stop(GAME, ServerId(1)),
            Err(LaunchError::UnknownServer)
        );
    }

    #[test]
    fn a_server_is_found_only_under_its_own_game() {
        let (mut launcher, _started) = fake::launcher();
        launcher.start(&spec(1)).unwrap();
        assert_eq!(
            launcher.stop(GameId(8), ServerId(1)),
            Err(LaunchError::UnknownServer)
        );
        assert_eq!(launcher.servers()[0].state, ServerState::Running);
    }

    #[test]
    fn an_exit_is_told_to_the_sink_at_once_and_to_the_next_poll() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let (mut launcher, started) = fake::launcher();
        let told = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&told);
        launcher.report_to(Box::new(move |report| {
            hears.borrow_mut().push(report.clone())
        }));
        launcher.start(&spec(1)).unwrap();
        started.end(ServerId(1), Err("it fell over".to_owned()));

        launcher.watch();
        let report = ServerReport {
            game: GAME,
            server: ServerId(1),
            exit: Exit::Failed("it fell over".to_owned()),
        };
        assert_eq!(*told.borrow(), std::slice::from_ref(&report));
        assert!(launcher.servers().is_empty());

        // The coordinator's own question is answered with it once more, and then
        // never again.
        assert_eq!(launcher.poll().unwrap(), [report]);
        assert!(launcher.poll().unwrap().is_empty());
        assert_eq!(told.borrow().len(), 1);
    }

    #[test]
    fn a_server_that_cannot_start_is_not_tracked() {
        let mut launcher = InProcessLauncher::new(|_| Err("no place".to_owned().into()));
        assert_eq!(
            launcher.start(&spec(1)),
            Err(LaunchError::Failed("no place".to_owned()))
        );
        assert!(launcher.servers().is_empty());
        let mut full = InProcessLauncher::new(|_| Err(LaunchError::Full));
        assert_eq!(full.start(&spec(1)), Err(LaunchError::Full));
        // Words a player can be shown.
        assert!(LaunchError::Full.to_string().contains("full for now"));
        assert!(full.servers().is_empty());
    }
}
