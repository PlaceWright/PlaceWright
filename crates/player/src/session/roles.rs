//! The roles of the player. This is the one place the player decides how the roles
//! are wired; everything after it calls the interfaces.
//!
//! A game played alone has every role in this process. The coordinator, with the
//! launcher, runs on a thread of its own, so that starting a game server, which
//! loads its place first, never holds up the window; the client's link to it asks
//! and answers over channels. The coordinator signs tickets with a key made at
//! startup. The launcher starts each game server on a thread of its own, listening on an in-memory network, with its own handle on the SQLite file
//! in the save folder and on the process's memory store and messaging hubs, which
//! every server of the process shares; a client reaches it through that network's
//! connector. A
//! server's word that a user has left comes back to the coordinator on a channel,
//! which the coordinator hears whenever it is called.
//!
//! A game with a login screen has the identity role a coordinator elsewhere has, here in
//! this process, with its records in the save folder; any other has the fixed local user.
//!
//! A player joining a coordinator elsewhere has only a client's roles: the
//! coordinator's API over HTTPS, trusted by the game key or a join code's
//! fingerprint, and QUIC to the game server it answers with.
//!
//! A player taking in friends on the local network runs what the server
//! executable's `run` command does, in its own process: a coordinator, its API over
//! HTTPS and its players' logins on a thread of their own, and each game server on a thread
//! listening for QUIC on the network. It then joins that coordinator as any friend
//! does.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::client::AnimationFeed;
use placewright_http::{
    trust, CoordinatorUrl, GameKey, GamePublicKey, HttpsClient, HttpsCoordinator, JoinCode, KeyPin,
};
use placewright_identity::{AccountIdentity, Https};
use placewright_login::{Desk, DeskLink};
use placewright_native::clock::GameClock;
use placewright_native::loose;
use placewright_pack::{Index, Logins, Side};
use placewright_payments::{Alone, Internet, Practice, Provider, Relay};
use placewright_quic::{QuicConfig, QuicConnector, QuicListener, ServerIdentity};
use placewright_roles::{
    Coordinator, CoordinatorLink, DataError, EnterAs, GameId, InProcessCoordinator,
    InProcessLauncher, InProcessLink, InProcessMemoryHub, InProcessMessageHub, Joined, LaunchError,
    LocalIdentity, Login, LoginAsk, LoginReply, PlaceId, PlayerKeys, RunningServer, ServerAddress,
    ServerId, ServerNotice, ServerReply, ServerSpec, UserId, BUILD_ID,
};
use placewright_script::{terminal_output, Outside, Runtime, Stores};
use placewright_simulation::{
    details::DetailFeed, models::ModelFeed, sounds::SoundLengths, MeshFeed,
};
use placewright_store::{SqliteDataStore, SqliteUserRecords};
use placewright_ticket::{unix_ms, wall_clock, TicketGate, TicketSigner};
use placewright_transport::routes::{Route, RouteChoice, RouteMemory, RoutedConnector};
use placewright_transport::{Connector, Lagging, Listener, LoopbackNetwork};
use placewright_web::Settings;
use placewright_websocket::WebSocketConnector;

use crate::erasing::{self, Erasing};
use crate::face::{Asked, Face};
use crate::hearing::Hearing;
use crate::host::{Served, ServerThread};
use crate::renewing::{self, Renewing};
use crate::server::Door;
use crate::session::source::Source;
use crate::teleports::Replies;
use crate::tool::{ServerTool, Started};

pub use placewright_view::join::Target;
#[cfg(test)]
pub use placewright_view::join::{GAME, PLACE};

/// The most players one game server takes when friends join: a party on one
/// network.
pub const FRIENDS_TO_A_SERVER: usize = 8;

/// How often the coordinator taking in friends looks at its servers when nobody
/// asks anything.
const POLL_EVERY: Duration = Duration::from_millis(20);

/// Where a game server's place comes from.
#[derive(Clone)]
pub enum PlaceFrom {
    /// The places of a game played from its source, each read when a server of it starts, and
    /// what looks at the servers, which those of no other game have.
    Source(Source, Option<ServerTool>),
    /// A baked place, and a name for it in messages: a test's.
    #[cfg(test)]
    Baked { name: String, bytes: Arc<Vec<u8>> },
    /// The place of the game's pack that the server is of, read from it when the server
    /// starts, and a name for the game in messages.
    Pack {
        name: String,
        found: crate::session::pack::Found,
    },
}

/// The game a coordinator of this process has, and its places.
#[derive(Clone, Debug)]
pub struct Places {
    /// The game, and the place players who join it start in.
    pub target: Target,
    /// Each place, and the most players a server of it takes, if its project says.
    pub all: Vec<(PlaceId, Option<usize>)>,
    /// Whether the game has the engine's list of players.
    pub player_list: bool,
    /// The ways its players may log in.
    pub logins: Logins,
    /// Which keys of its data stores are about one player.
    pub player_keys: Vec<PlayerKeys>,
}

impl Places {
    /// The places the game's pack names; for no pack, the place that is played by itself.
    pub fn of(index: Option<&Index>) -> Places {
        let target = Target::of(index);
        let named = index.map_or(&[][..], |index| &index.places);
        let mut all: Vec<_> = named
            .iter()
            .map(|place| (PlaceId(place.id), Some(place.max_players as usize)))
            .collect();
        if all.is_empty() {
            all.push((target.place, None));
        }
        Places {
            target,
            all,
            player_list: index.is_none_or(|index| index.options.player_list),
            logins: index.map_or_else(Logins::default, |index| index.logins.clone()),
            player_keys: index.map_or_else(Vec::new, |index| index.player_keys.clone()),
        }
    }

    /// The places of a game played from its source.
    pub fn of_source(source: &Source) -> Places {
        let all = source.places().iter();
        Places {
            target: source.target(),
            all: all.map(|place| (place.id, place.most)).collect(),
            ..Places::of(None)
        }
    }

    /// The place as a pack names it; `None` where the pack names none and holds one alone.
    fn named(&self, place: PlaceId) -> Option<PlaceId> {
        let known = |(id, most): &(PlaceId, Option<usize>)| *id == place && most.is_some();
        self.all.iter().any(known).then_some(place)
    }

    /// Tells a coordinator of them, each taking `most` players to a server at most.
    fn tell(&self, coordinator: &mut InProcessCoordinator, most: usize) {
        for (place, takes) in &self.all {
            let takes = takes.map_or(most, |takes| takes.min(most));
            coordinator.add_place(self.target.game, *place, takes);
        }
    }
}

/// What sells in a game played alone, as its pack says: what of it can be used. `known` is the
/// providers there are.
pub fn sells_of(index: &Index, known: &[&'static dyn Provider]) -> Alone {
    let warn = |why: &str| eprintln!("placewright-player: warning: nothing can be bought: {why}");
    let relay = index.relay.as_ref().and_then(|at| {
        let relay = Relay::new(&at.address, &at.key);
        relay.inspect_err(|why| warn(why)).ok()
    });
    let stores = index.stores.iter().filter_map(|(name, settings)| {
        let Some(provider) = known.iter().find(|one| one.name() == name) else {
            warn(&format!("there is no payment provider `{name}`"));
            return None;
        };
        Some((*provider, settings.clone()))
    });
    Alone {
        stores: stores.collect(),
        relay,
    }
}

/// What a game server is started with.
#[derive(Clone)]
pub struct ServerSetup {
    pub places: Places,
    pub place: PlaceFrom,
    /// Scripts to run on the server once the place's own have started: each a name
    /// and its source.
    pub scripts: Vec<(String, String)>,
    /// What takes the payments for what the game sells, for one player alone.
    pub sells: Alone,
    /// What the server's scripts may reach outside the game.
    pub outside: Settings,
    /// Set when a script of the server writes an error, or the server fails.
    pub failed: Arc<AtomicBool>,
    /// How much longer a message takes to a player and back.
    pub lag: Duration,
}

pub struct Roles {
    /// The client's way to the coordinator, logged in as the player.
    pub coordinator: Box<dyn CoordinatorLink>,
    /// Reaches the address a join is answered with.
    pub connector: Box<dyn Connector>,
    /// The clock all of the game runs by, where it is wholly in this process with one player,
    /// so that it can be made to stand still. None where others play on.
    pub clock: Option<GameClock>,
}

/// What the game servers of this process share: the memory store, messaging, and the files
/// beside a place played with no pack.
#[derive(Clone)]
struct Hubs {
    messaging: InProcessMessageHub,
    memory: InProcessMemoryHub,
    beside: BesidePlace,
}

impl Hubs {
    fn new() -> Hubs {
        let started = Instant::now();
        Hubs {
            messaging: InProcessMessageHub::new(),
            memory: InProcessMemoryHub::new(Box::new(move || started.elapsed().as_millis() as u64)),
            beside: BesidePlace::default(),
        }
    }
}

/// How a client that joins a coordinator elsewhere may be served.
#[derive(Clone, Debug, Default)]
pub struct JoinWays {
    /// Whether the coordinator is trusted by the game key alone.
    pub locked_down: bool,
    pub route: RouteChoice,
    /// The file that keeps which route reached a game server last. `None` remembers it
    /// only while the client runs.
    pub remembered: Option<PathBuf>,
}

/// The route that reached a game server last, kept in a file.
struct KeptRoute {
    file: Option<PathBuf>,
    last: Option<Route>,
}

impl KeptRoute {
    fn open(file: Option<PathBuf>) -> KeptRoute {
        let kept = (file.as_ref()).and_then(|file| std::fs::read_to_string(file).ok());
        KeptRoute {
            last: kept.and_then(|name| Route::named(name.trim())),
            file,
        }
    }
}

impl RouteMemory for KeptRoute {
    fn last(&self) -> Option<Route> {
        self.last
    }

    fn won(&mut self, route: Route) {
        eprintln!(
            "placewright-player: connected to the game server over {}",
            match route {
                Route::Quic => "QUIC",
                Route::WebSocket => "WebSocket, through the coordinator",
            }
        );
        if self.last.replace(route) != Some(route) {
            // One that cannot be kept costs a later join a second.
            let _ = (self.file.as_ref()).map(|file| std::fs::write(file, route.name()));
        }
    }
}

impl Roles {
    /// The roles for one player and one place file, which a server reads when the
    /// launcher starts it; the data store is the SQLite file in the `save` folder.
    pub fn single_player(setup: ServerSetup, save: &Path) -> Result<Roles, String> {
        let network = LoopbackNetwork::new();
        let connector = Box::new(network.connector());
        let save = save.to_owned();
        let clock = GameClock::default();
        let runs_by = clock.clone();
        let make = move || single_player_link(setup, &save, &network, &runs_by);
        let link = LinkThread::start_by(&clock, make)?;
        Ok(Roles {
            coordinator: Box::new(link),
            connector,
            clock: Some(clock),
        })
    }
}

/// The link of one player to a coordinator and launcher of its own, made on the
/// thread [`LinkThread`] runs them on: the places of `setup`, whose servers
/// keep their data in `save` and run by `clock`, listening on `network`.
fn single_player_link(
    setup: ServerSetup,
    save: &Path,
    network: &LoopbackNetwork,
    clock: &GameClock,
) -> Result<Box<dyn CoordinatorLink>, String> {
    let (tell, notices) = mpsc::channel();
    let places = setup.places.clone();
    let sells = setup.sells.clone();
    let servers = Servers::new(setup, save, tell, clock);
    let launcher = {
        let network = network.clone();
        InProcessLauncher::new(move |spec| {
            let address = ServerAddress(format!("local:{}", spec.server));
            // The address is taken here, so a client can connect the moment the
            // join is answered.
            let listener = network
                .listen(&address.0)
                .map_err(|error| format!("cannot listen at `{address}`: {error}"))?;
            servers.launch(spec, address, listener)
        })
    };
    let signer = TicketSigner::generate(wall_clock())?;
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    coordinator.add_launcher(Box::new(launcher));
    places.tell(&mut coordinator, 1);
    let coordinator = Hearing::new(Box::new(coordinator), notices);
    if places.logins.has_screen() {
        let link = DeskLink::new(
            Box::new(coordinator),
            Box::new(accounts(&places.logins, save)?),
            placewright_store::guest_key(save)?,
        );
        let erasing = Erasing::start(stores(&places, save), None)?;
        let ending = ending(&sells, &places, save)?;
        return Ok(Box::new(AloneLink {
            link,
            erasing,
            _ending: ending,
        }));
    }
    // Alone, the player is the fixed local user.
    let identity = Box::new(LocalIdentity::default());
    Ok(Box::new(InProcessLink::new(
        Box::new(coordinator),
        identity,
        Login::Local,
    )))
}

/// How often it is looked whether a subscription of a user who was deleted is to be cancelled.
const ENDS_EVERY: Duration = Duration::from_secs(5);

/// Cancels the subscriptions of those who deleted their account, whom no game server has any
/// more. The record stays until the relay has done it, and is gone on with at each start.
fn ending(sells: &Alone, places: &Places, save: &Path) -> Result<Option<Renewing>, String> {
    let Some(data) = stores(places, save).data else {
        return Ok(None);
    };
    let sells = sells.clone();
    let open = move || {
        let tellers = sells.renewers(|| Box::<Internet>::default());
        tellers.unwrap_or_default()
    };
    renewing::start(open, ENDS_EVERY, places.target.game, data)
}

/// Where what the game keeps of its players is: all of it in the save folder.
fn stores(places: &Places, save: &Path) -> erasing::Stores {
    let (people, data) = (save.to_path_buf(), save.to_path_buf());
    let words = |error: DataError| error.to_string();
    erasing::Stores {
        game: places.target.game,
        people: Arc::new(move || Ok(Box::new(SqliteUserRecords::open_in(&people)?))),
        data: Some(Arc::new(move || {
            Ok(Box::new(SqliteDataStore::open_in(&data).map_err(words)?))
        })),
        keys: places.player_keys.clone(),
    }
}

/// The link of a player alone who logs in, and the erasing of whom they delete.
struct AloneLink {
    link: DeskLink,
    erasing: Erasing,
    /// Ends with this.
    _ending: Option<Renewing>,
}

impl CoordinatorLink for AloneLink {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        self.link.ask_join(game, place);
    }

    fn poll_join(&mut self) -> Option<Joined> {
        self.link.poll_join()
    }

    fn enter_as(&mut self, entry: EnterAs) {
        self.link.enter_as(entry);
    }

    fn session_ended(&self) -> bool {
        self.link.session_ended()
    }

    fn ask_login(&mut self, ask: LoginAsk) {
        self.link.ask_login(ask);
    }

    fn poll_login(&mut self) -> Option<Result<LoginReply, String>> {
        // Nobody else plays, and who deletes their account has left the game for it.
        self.erasing.turn(None);
        self.link.poll_login()
    }

    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool {
        self.link.poll_left(game, server, user)
    }
}

/// The identity role of a game's players, their records in the save folder. A provider's
/// page sends them back to this machine alone.
fn accounts(logins: &Logins, save: &Path) -> Result<AccountIdentity, String> {
    let records = Box::new(SqliteUserRecords::open_in(save)?);
    let outside = Arc::new(Https::default());
    let logins = logins.clone();
    Ok(AccountIdentity::new(
        logins,
        Vec::new(),
        records,
        wall_clock(),
        outside,
    ))
}

impl Roles {
    /// The roles of a client joining the coordinator at `url`, trusted if it holds
    /// the game key `key` or, unless `ways` is locked down, has a public certificate for
    /// its domain name, as the guest whose key is kept in the `save` folder (made there on
    /// the first run). The client reaches game servers over QUIC, or over a WebSocket
    /// through the coordinator.
    pub fn joining(
        url: &str,
        key: Option<GamePublicKey>,
        save: &Path,
        ways: JoinWays,
    ) -> Result<Roles, String> {
        let url = CoordinatorUrl::parse(url)?;
        let client = match ways.locked_down {
            true => HttpsClient::pinned(url, key.map(KeyPin::Key))?,
            false => HttpsClient::new(url, key)?,
        };
        Roles::joining_through(client, save, ways)
    }

    /// The roles of a client joining the coordinator a friend's join code names,
    /// trusted only if its key has the code's fingerprint.
    pub fn joining_code(code: &JoinCode, save: &Path, ways: JoinWays) -> Result<Roles, String> {
        let pin = KeyPin::Fingerprint(code.fingerprint);
        let client = HttpsClient::pinned(code.url.clone(), Some(pin))?;
        Roles::joining_through(client, save, ways)
    }

    /// The roles of a client that asks its coordinator through `client`. A WebSocket to
    /// the coordinator is trusted as `client`'s requests are.
    pub fn joining_through(
        client: HttpsClient,
        save: &Path,
        ways: JoinWays,
    ) -> Result<Roles, String> {
        let guest = placewright_store::guest_key(save)?;
        let url = client.url();
        let socket = WebSocketConnector::new(&url.host, url.port, client.tls());
        let started = Instant::now();
        let connector = RoutedConnector::new(
            Box::new(QuicConnector::new()),
            Box::new(socket),
            ways.route,
            KeptRoute::open(ways.remembered),
            move || started.elapsed().as_secs_f64(),
        );
        Ok(Roles {
            coordinator: Box::new(HttpsCoordinator::new(client, guest)?),
            connector: Box::new(connector),
            clock: None,
        })
    }

    /// Takes in friends on the local network at `ip`, and the roles of this player
    /// joining as one of them: a coordinator on a thread of its own, serving its API
    /// over HTTPS on a port the system chooses, with a key kept in the `save` folder
    /// (made there the first time), which friends trust by the join code's
    /// fingerprint; guests' records in the save folder; and each game server on a
    /// thread, listening for QUIC at `ip`. Everything stops when the [`Hosting`] is
    /// dropped.
    pub fn hosting(
        setup: ServerSetup,
        save: &Path,
        ip: IpAddr,
    ) -> Result<(Roles, Hosting), String> {
        let hosting = Hosting::start(setup, save, ip, &GameClock::default())?;
        let client = HttpsClient::pinned(
            hosting.code.url.clone(),
            Some(KeyPin::Fingerprint(hosting.code.fingerprint)),
        )?;
        let roles = Roles::joining_through(client, save, JoinWays::default())?;
        Ok((roles, hosting))
    }
}

impl Hosting {
    /// The same with no player of its own, by `clock`.
    pub fn start(
        setup: ServerSetup,
        save: &Path,
        ip: IpAddr,
        clock: &GameClock,
    ) -> Result<Hosting, String> {
        let (key, _) = GameKey::load_or_make(save)?;
        let public = key.public().clone();
        let (certificate, private) = key.certificate()?;
        let tls = trust::server_config(vec![certificate], private)?;
        let listener = TcpListener::bind(SocketAddr::new(ip, 0))
            .map_err(|error| format!("cannot take in friends at {ip}: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("cannot take in friends at {ip}: {error}"))?
            .port();
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, readied) = mpsc::channel();
        let thread = {
            let (save, stop) = (save.to_owned(), Arc::clone(&stop));
            let clock = clock.clone();
            std::thread::Builder::new()
                .name("coordinator".to_owned())
                .spawn(move || {
                    if let Err(error) =
                        coordinate(setup, &save, &clock, ip, listener, tls, &stop, &ready)
                    {
                        // Before it was ready, the error is told there; after, here.
                        if ready.send(Err(error.clone())).is_err() {
                            eprintln!("error: the game for friends stopped: {error}");
                        }
                    }
                })
                .map_err(|error| format!("cannot start the coordinator's thread: {error}"))?
        };
        let hosting = Hosting {
            code: JoinCode {
                url: CoordinatorUrl {
                    secure: true,
                    host: ip.to_string(),
                    port,
                },
                fingerprint: public.fingerprint(),
            },
            stop,
            thread: Some(thread),
        };
        readied
            .recv()
            .map_err(|_| "the coordinator stopped as it started".to_owned())??;
        Ok(hosting)
    }
}

/// How often the thread of a [`LinkThread`] polls its link for answers while it is
/// asked nothing.
const LINK_POLL: Duration = Duration::from_millis(5);

/// The same while the game stands still.
const LINK_RESTS: Duration = Duration::from_millis(500);

/// What is answered for a thread that has ended.
const STOPPED: &str = "the game's coordinator has stopped";

/// What the window's thread asks of a [`LinkThread`].
enum Ask {
    Join(GameId, PlaceId),
    Left(GameId, ServerId, UserId, mpsc::Sender<bool>),
    EnterAs(EnterAs),
    Login(LoginAsk),
}

/// What a [`LinkThread`]'s link answered.
enum Answered {
    /// A join, and whether it was refused because the session has ended.
    Join(Joined, bool),
    Login(Result<LoginReply, String>),
}

/// A link to a coordinator that runs, with whatever it starts, on a thread of its
/// own: an ask returns at once and its answer comes over a channel, however long the
/// coordinator takes, as when it starts a game server that loads a large place.
/// Dropping it ends the thread, which drops the coordinator and so stops its servers,
/// and waits for that.
pub struct LinkThread {
    asks: Option<mpsc::Sender<Ask>>,
    answers: mpsc::Receiver<Answered>,
    joins: VecDeque<Joined>,
    logins: VecDeque<Result<LoginReply, String>>,
    session_ended: bool,
    thread: Option<JoinHandle<()>>,
}

impl LinkThread {
    /// Makes a link with `make` on a thread of its own, and waits until it is made. It looks
    /// for answers less often while `clock` stands still.
    pub fn start_by(
        clock: &GameClock,
        make: impl FnOnce() -> Result<Box<dyn CoordinatorLink>, String> + Send + 'static,
    ) -> Result<LinkThread, String> {
        let clock = clock.clone();
        let (asks, asked) = mpsc::channel::<Ask>();
        let (answer, answers) = mpsc::channel();
        let (ready, readied) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("coordinator".to_owned())
            .spawn(move || {
                let mut link = match make() {
                    Ok(link) => link,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let _ = ready.send(Ok(()));
                loop {
                    let turn = match clock.stands() {
                        true => LINK_RESTS,
                        false => LINK_POLL,
                    };
                    match asked.recv_timeout(turn) {
                        Ok(Ask::Join(game, place)) => link.ask_join(game, place),
                        Ok(Ask::Left(game, server, user, reply)) => {
                            let _ = reply.send(link.poll_left(game, server, user));
                        }
                        Ok(Ask::EnterAs(entry)) => link.enter_as(entry),
                        Ok(Ask::Login(ask)) => link.ask_login(ask),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    while let Some(joined) = link.poll_join() {
                        let ended = link.session_ended();
                        if answer.send(Answered::Join(joined, ended)).is_err() {
                            return;
                        }
                    }
                    while let Some(login) = link.poll_login() {
                        if answer.send(Answered::Login(login)).is_err() {
                            return;
                        }
                    }
                }
            })
            .map_err(|error| format!("cannot start the coordinator's thread: {error}"))?;
        readied
            .recv()
            .map_err(|_| "the coordinator stopped as it started".to_owned())??;
        Ok(LinkThread {
            asks: Some(asks),
            answers,
            joins: VecDeque::new(),
            logins: VecDeque::new(),
            session_ended: false,
            thread: Some(thread),
        })
    }

    fn take_answers(&mut self) {
        for answered in self.answers.try_iter() {
            match answered {
                Answered::Join(joined, ended) => {
                    self.session_ended = ended;
                    self.joins.push_back(joined);
                }
                Answered::Login(login) => self.logins.push_back(login),
            }
        }
    }

    fn ask(&self, ask: Ask) -> bool {
        self.asks
            .as_ref()
            .is_some_and(|asks| asks.send(ask).is_ok())
    }
}

impl CoordinatorLink for LinkThread {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        if !self.ask(Ask::Join(game, place)) {
            // The thread is gone; the join is answered that it cannot be made.
            self.joins.push_back(Err(STOPPED.to_owned()));
        }
    }

    fn poll_join(&mut self) -> Option<Joined> {
        self.take_answers();
        self.joins.pop_front()
    }

    fn enter_as(&mut self, entry: EnterAs) {
        self.ask(Ask::EnterAs(entry));
    }

    fn session_ended(&self) -> bool {
        self.session_ended
    }

    fn ask_login(&mut self, ask: LoginAsk) {
        if !self.ask(Ask::Login(ask)) {
            self.logins.push_back(Err(STOPPED.to_owned()));
        }
    }

    fn poll_login(&mut self) -> Option<Result<LoginReply, String>> {
        self.take_answers();
        self.logins.pop_front()
    }

    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool {
        let (reply, replied) = mpsc::channel();
        // A thread that is gone holds no seat.
        !self.ask(Ask::Left(game, server, user, reply)) || replied.recv().unwrap_or(true)
    }
}

impl Drop for LinkThread {
    fn drop(&mut self) {
        self.asks = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The coordinator friends join, running on its own thread until it is dropped:
/// then its servers stop, and every friend still in one is told the game has ended.
pub struct Hosting {
    /// What a friend joins with.
    pub code: JoinCode,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Hosting {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The address of this machine on its local network: the one it would send from to
/// reach beyond it. Nothing is sent. `None` if the machine is on no network.
pub fn local_network_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)).ok()?;
    // An address kept for documentation, never used: only the route to it is asked.
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// The coordinator friends join, on the thread [`Roles::hosting`] starts: it says it
/// is ready on `ready`, then answers the API's requests and looks at its servers
/// until `stop` is set.
#[allow(clippy::too_many_arguments)]
fn coordinate(
    setup: ServerSetup,
    save: &Path,
    clock: &GameClock,
    ip: IpAddr,
    listener: TcpListener,
    tls: Arc<rustls::ServerConfig>,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let (tell, notices) = mpsc::channel();
    let places = setup.places.clone();
    let servers = Servers::new(setup, save, tell, clock);
    let launcher = InProcessLauncher::new(move |spec| {
        let identity = ServerIdentity::generate()?;
        let at = SocketAddr::new(ip, 0).to_string();
        let listener = QuicListener::bind(
            &at,
            &identity,
            QuicConfig::for_players(Some(spec.max_players)),
        )
        .map_err(|error| format!("cannot listen at {at}: {error}"))?;
        let address = ServerAddress(listener.address_for(&ip.to_string()));
        servers.launch(spec, address, listener)
    });
    let signer = TicketSigner::generate(wall_clock())?;
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    coordinator.add_launcher(Box::new(launcher));
    places.tell(&mut coordinator, FRIENDS_TO_A_SERVER);
    let mut coordinator = Hearing::new(coordinator, notices);
    let mut erasing = Erasing::start(stores(&places, save), None)?;
    let mut identity = accounts(&places.logins, save)?;
    let mut desk = Desk::default();
    let (ask, asks) = mpsc::channel();
    let mut face = Face::start(listener, Some(tls), ask, None)?;
    let _ = ready.send(Ok(()));
    while !stop.load(Ordering::Relaxed) {
        match asks.recv_timeout(POLL_EVERY) {
            Ok(Asked::Client(request, from, answer)) => {
                // A sign-in is answered on a later turn.
                let taken = desk.take(&mut identity, &mut coordinator, &request, from, answer);
                if let Some((answer, bytes)) = taken {
                    let _ = answer.send(bytes);
                }
            }
            Ok(Asked::Servers(answer)) => {
                coordinator.poll();
                let _ = answer.send(coordinator.servers(places.target.game));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        for (answer, bytes) in desk.answered(&mut identity) {
            let _ = answer.send(bytes);
        }
        coordinator.poll();
        erasing.turn(Some(coordinator.inner()));
    }
    // No more requests; then every server is stopped, telling its players why.
    face.stop();
    drop(coordinator);
    Ok(())
}

/// What the servers of each place played with no pack read of the files beside it, once the
/// first has read them: they can be large, and each teleport starts a server.
type BesidePlace = Arc<Mutex<HashMap<PlaceId, loose::Beside>>>;

/// What every game server a launcher of this process starts is given.
struct Servers {
    setup: ServerSetup,
    save: PathBuf,
    hubs: Hubs,
    /// Tells the coordinator who has left.
    tell: mpsc::Sender<ServerNotice>,
    /// What they run by.
    clock: GameClock,
}

impl Servers {
    fn new(
        setup: ServerSetup,
        save: &Path,
        tell: mpsc::Sender<ServerNotice>,
        clock: &GameClock,
    ) -> Servers {
        Servers {
            setup,
            save: save.to_owned(),
            hubs: Hubs::new(),
            tell,
            clock: clock.clone(),
        }
    }

    /// Starts the game server `spec` asks for on a thread of its own, taking clients
    /// from `listener`, which they reach at `address`.
    fn launch(
        &self,
        spec: &ServerSpec,
        address: ServerAddress,
        listener: impl Listener + Send + 'static,
    ) -> Result<Box<dyn RunningServer>, LaunchError> {
        let (spec, setup, save, hubs, tell, clock) = (
            spec.clone(),
            self.setup.clone(),
            self.save.clone(),
            self.hubs.clone(),
            self.tell.clone(),
            self.clock.clone(),
        );
        let (answers, replies) = mpsc::channel();
        let start =
            move || start_server(&spec, &setup, listener, &save, &hubs, tell, replies, &clock);
        Ok(Box::new(LocalServer {
            thread: ServerThread::spawn(address, answers, start)?,
            failed: Arc::clone(&self.setup.failed),
        }))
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

    fn tell(&mut self, number: u64, reply: &ServerReply) {
        self.thread.tell(number, reply);
    }

    fn exited(&mut self) -> Option<Result<(), String>> {
        let exit = self.thread.exited();
        if let Some(Err(_)) = &exit {
            self.failed.store(true, Ordering::Relaxed);
        }
        exit
    }
}

/// What opens the server's side of the game's pack, once for each feed over it. It gives
/// nothing for a place that has none.
type Loaders<'a> = Box<dyn Fn() -> Result<Option<placewright_pack::Loader>, String> + 'a>;

/// Starts a game server, on its own thread: loads the place into a tree of its own,
/// opens its own handles on the game's data, memory store and messaging, lets in the holders of the coordinator's
/// tickets, and runs the scripts it was set up with.
#[allow(clippy::too_many_arguments)]
fn start_server(
    spec: &ServerSpec,
    setup: &ServerSetup,
    listener: impl Listener + 'static,
    save: &Path,
    hubs: &Hubs,
    tell: mpsc::Sender<ServerNotice>,
    replies: Replies,
    clock: &GameClock,
) -> Result<Served, String> {
    let classes = Rc::new(placewright_classdata::class_db());
    // The place, and what the server reads of its content while it runs: the meshes its
    // parts collide as, the game's own animations, and how long its sounds are.
    let mut sources = HashMap::new();
    let mut there = HashSet::new();
    let mut numbers = HashMap::new();
    let (model, loader): (_, Loaders) = match &setup.place {
        PlaceFrom::Source(source, _) => {
            let alone = &source.place(spec.place)?.alone;
            let opened = alone.open(&classes).map_err(|why| why.to_string())?;
            for warning in &opened.warnings {
                eprintln!("placewright-player: warning: {warning}");
            }
            sources = opened.sources;
            numbers = opened.numbers;
            let mut model = opened.model;
            if matches!(setup.place, PlaceFrom::Source(_, Some(_))) {
                there = model.instances().collect();
            }
            let mut unions = loose::mesh_unions(&mut model, &alone.assets);
            unions.meshes.extend(opened.unions.meshes);
            for (name, why) in &unions.boxes {
                eprintln!("placewright-player: warning: {name} is drawn as its box: {why}");
            }
            let mut known = hubs.beside.lock().map_err(|error| error.to_string())?;
            let beside = match known.get(&spec.place) {
                Some(beside) => beside.clone(),
                None => {
                    let around = crate::session::pack::around(alone);
                    let beside = loose::beside_of(&around, &source.named(), &unions, BUILD_ID)?;
                    known.entry(spec.place).or_insert(beside).clone()
                }
            };
            drop(known);
            (model, Box::new(move || Ok(Some(beside.loader()))))
        }
        #[cfg(test)]
        PlaceFrom::Baked { name, bytes } => {
            let model = placewright_assets::content::read_place(bytes, &classes)
                .map_err(|error| format!("{name}: {error}"))?;
            (model, Box::new(|| Ok(None)))
        }
        PlaceFrom::Pack { name, found } => {
            let bytes = crate::session::pack::place(found, setup.places.named(spec.place))?;
            let model = placewright_assets::content::read_place(&bytes, &classes)
                .map_err(|error| format!("{name}: {error}"))?;
            (
                model,
                Box::new(move || found.loader(Side::Server).map(Some)),
            )
        }
    };
    let outside = setup
        .outside
        .open(|file| placewright_native::files::read_text(file))?;
    let stores = Stores {
        game: spec.game,
        data: Box::new(SqliteDataStore::open_in(save).map_err(|error| error.to_string())?),
        messaging: Box::new(hubs.messaging.connect()),
        memory: Box::new(hubs.memory.connect()),
        unix_ms: Box::new(unix_ms),
        outside: Outside {
            web: Some(outside.web),
            secrets: outside.secrets,
            filter: outside.filter,
        },
    };
    let gate = TicketGate::new(
        &spec.ticket_key,
        spec.game,
        spec.place,
        spec.server,
        wall_clock(),
    )?;
    let door = Door {
        gate,
        max_players: Some(spec.max_players),
        player_list: setup.places.player_list,
        job: spec.job.clone(),
        private_server: spec.private_server.clone().unwrap_or_default(),
        replies: Some(replies),
        notices: Box::new(move |notice| {
            // A coordinator that is gone has nobody left to tell.
            let _ = tell.send(notice.clone());
        }),
    };
    let failed = Arc::clone(&setup.failed);
    let sink = terminal_output(move || failed.store(true, Ordering::Relaxed));
    let listener = Lagging::between(Box::new(listener), setup.lag, {
        let clock = clock.clone();
        Rc::new(move || clock.seconds())
    });
    let scripts = &setup.scripts;
    let before = |runtime: &Runtime| {
        if let PlaceFrom::Source(source, Some(tool)) = &setup.place {
            let name = source.place(spec.place).map(|it| it.alone.name.as_str());
            tool.before(runtime, name.unwrap_or_default(), clock);
        }
    };
    let fails = || setup.failed.store(true, Ordering::Relaxed);
    let mut served = Served::start(
        model, listener, door, stores, sink, scripts, clock, before, fails,
    )?;
    if let PlaceFrom::Source(source, Some(tool)) = &setup.place {
        let alone = &source.place(spec.place)?.alone;
        let is_file = !placewright_project::is_project(&alone.place);
        served.beside = Some(tool.started(Started {
            place: spec.place,
            alone,
            file: is_file.then_some((alone.place.as_path(), there)),
            sources,
            numbers,
            clock,
        }));
    }
    // A place played from its file is one being made: what it sells is bought at once and
    // costs nothing. A game from its pack sells as that says, or else nothing.
    if let PlaceFrom::Source(..) = &setup.place {
        served
            .server
            .runtime()
            .set_checkout(Box::<Practice>::default());
    } else if !setup.sells.is_empty() {
        let cashier = setup.sells.open(Box::<Internet>::default())?;
        served.server.runtime().set_checkout(Box::new(cashier));
    }
    if let Some(meshes) = loader()? {
        let cuts = placewright_native::work::runner("collision hulls");
        (served.server).set_meshes(MeshFeed::new(meshes).with_runner(cuts));
    }
    if let Some(animations) = loader()? {
        served.server.set_animations(AnimationFeed::new(animations));
    }
    if let Some(sounds) = loader()? {
        served.server.set_sounds(SoundLengths::new(sounds));
    }
    if let Some(models) = loader()? {
        served.server.set_models(ModelFeed::new(models));
    }
    if let Some(details) = loader()? {
        served.server.set_details(DetailFeed::new(details));
    }
    Ok(served)
}
