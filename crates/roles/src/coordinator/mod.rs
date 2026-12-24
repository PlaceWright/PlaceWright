//! The coordinator: the registry of running servers and the answer to a join.

pub(crate) mod client_join;
pub(crate) mod launcher;
pub(crate) mod link;
pub(crate) mod teleport;
pub(crate) mod ticket;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::rc::Rc;

use crate::{
    Arrival, GameId, LaunchError, Launcher, PlaceId, Refused, ServerAddress, ServerAsk, ServerId,
    ServerReport, ServerSpec, TeleportError, Ticket, TicketIssuer, Unreachable, UserId, UserRecord,
};

/// What becomes of a server when its last player leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum WhenEmpty {
    /// It is asked to stop at once, as on Roblox.
    #[default]
    Stop,
    /// It keeps running and takes the next players who join.
    Keep,
    /// It keeps running if it is the place's last server that takes players, ready for
    /// the next player, who then waits for no server to start; any other stops.
    KeepOne,
}

/// A user asking to play a place. A [teleport](crate::Teleport) is the same request,
/// made by a game server for its players.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinRequest {
    pub game: GameId,
    pub place: PlaceId,
    /// Who is joining, as the identity role gave them.
    pub user: UserRecord,
}

/// The server a join was given, and what the client needs to connect to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinAnswer {
    pub server: ServerId,
    pub address: ServerAddress,
    pub ticket: Ticket,
}

/// A game server's word to its coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerNotice {
    /// A user's connection to the server has closed. The coordinator hears it as
    /// [`Coordinator::leave`].
    Left {
        game: GameId,
        server: ServerId,
        user: UserId,
    },
    /// The server asks something of the coordinator. The answer comes back to it, with
    /// the same number, as [`Launcher::tell`](crate::Launcher::tell) carries it.
    Asked {
        game: GameId,
        server: ServerId,
        number: u64,
        ask: ServerAsk,
    },
}

/// Where a game server sends its word to the coordinator, however that is reached.
/// The wiring hands one to each server it starts.
pub type NoticeSink = Box<dyn FnMut(&ServerNotice)>;

/// One running server in the coordinator's registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerRecord {
    pub game: GameId,
    pub place: PlaceId,
    pub server: ServerId,
    /// The server's name among all that ever run, which scripts read as `game.JobId`.
    pub job: String,
    /// Its `PrivateServerId` if it is reserved: nobody joins it but by teleport.
    pub private_server: Option<String>,
    pub address: ServerAddress,
    /// The users given a seat here who have not left. One who is teleported to the
    /// server they are in has two until the connection they leave has closed.
    pub players: Vec<UserId>,
    pub max_players: usize,
    /// Asked to stop because it emptied. It takes no more players.
    pub closing: bool,
}

/// A join was not answered with a server.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JoinError {
    /// The coordinator knows no such place of that game.
    UnknownPlace,
    /// There is no launcher to start a server: no machine can host one.
    NoLauncher,
    /// A launcher could not start a server.
    Launch(LaunchError),
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JoinError::UnknownPlace => f.write_str("there is no such place"),
            JoinError::NoLauncher => {
                f.write_str("no machine can host a server of the game yet: try again later")
            }
            JoinError::Launch(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for JoinError {}

/// Keeps the registry of running servers and routes joins to them.
pub trait Coordinator {
    /// Gives the user a seat in a server of the place: one that has room, or a new
    /// one started by a launcher. A user who already has a seat in a server of the
    /// place is answered with that server again.
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError>;

    /// A game server's word that a user has left it. A server that empties is
    /// asked to stop, unless its place keeps empty servers.
    fn leave(&mut self, game: GameId, server: ServerId, user: UserId);

    /// Something a game server asks: carried out, and answered through the launcher
    /// that runs the server.
    fn asked(&mut self, game: GameId, server: ServerId, number: u64, ask: &ServerAsk);

    /// The running servers of one game, in the order they were started.
    fn servers(&self, game: GameId) -> Vec<ServerRecord>;

    /// A launcher's word that a server has exited: the server is forgotten. Word of
    /// a server it does not know, or knows no longer, changes nothing, so the same
    /// exit may be told more than once.
    fn report(&mut self, report: &ServerReport);

    /// Asks every launcher what has exited, in case one could not say so itself,
    /// and forgets those servers. The servers of a launcher that does not answer
    /// are forgotten too.
    fn poll(&mut self);
}

struct Entry {
    record: ServerRecord,
    /// The number of the launcher that runs it.
    launcher: u64,
}

/// A launcher, and the number the coordinator knows it by, which is never given
/// twice.
struct Held {
    number: u64,
    launcher: Box<dyn Launcher>,
}

/// A coordinator that lives in the caller's process and holds its launchers
/// directly.
pub struct InProcessCoordinator {
    issuer: Box<dyn TicketIssuer>,
    launchers: Vec<Held>,
    last_launcher: u64,
    /// The most players a server of each place takes.
    places: BTreeMap<(GameId, PlaceId), usize>,
    /// The places whose servers do something other than stop when they empty.
    when_empty: HashMap<(GameId, PlaceId), WhenEmpty>,
    registry: Vec<Entry>,
    last_server: u64,
    /// What the launchers have told of their own accord and is not yet taken in.
    told: Rc<RefCell<Vec<ServerReport>>>,
}

impl InProcessCoordinator {
    /// A coordinator that answers every join with a ticket from `issuer`.
    pub fn new(issuer: Box<dyn TicketIssuer>) -> Self {
        InProcessCoordinator {
            issuer,
            launchers: Vec::new(),
            last_launcher: 0,
            places: BTreeMap::new(),
            when_empty: HashMap::new(),
            registry: Vec::new(),
            last_server: 0,
            told: Rc::default(),
        }
    }

    /// Adds a launcher that new servers can be started on, at any time. A launcher
    /// that does not answer [`poll`](Coordinator::poll) is forgotten with its
    /// servers.
    pub fn add_launcher(&mut self, mut launcher: Box<dyn Launcher>) {
        // A launcher in this process cannot call the coordinator while the
        // coordinator is calling it, so its word waits here until the call is over.
        let told = Rc::clone(&self.told);
        launcher.report_to(Box::new(move |report| {
            told.borrow_mut().push(report.clone());
        }));
        self.last_launcher += 1;
        self.launchers.push(Held {
            number: self.last_launcher,
            launcher,
        });
    }

    /// Takes in what the launchers have told of their own accord.
    fn hear(&mut self) {
        let told = std::mem::take(&mut *self.told.borrow_mut());
        for report in &told {
            self.report(report);
        }
    }

    /// Makes a place of a game known, with the most players one server of it takes.
    pub fn add_place(&mut self, game: GameId, place: PlaceId, max_players: usize) {
        self.places.insert((game, place), max_players);
    }

    /// Says what a place's servers do when they empty. Without this they stop.
    pub fn set_when_empty(&mut self, game: GameId, place: PlaceId, when_empty: WhenEmpty) {
        self.when_empty.insert((game, place), when_empty);
    }

    /// Starts a server of a known place with no players, unless one that takes players
    /// is running, so that the next player to join waits for none to start. Returns
    /// the server started, if any.
    pub fn start_ready(
        &mut self,
        game: GameId,
        place: PlaceId,
    ) -> Result<Option<ServerId>, JoinError> {
        self.poll();
        let &max_players = self
            .places
            .get(&(game, place))
            .ok_or(JoinError::UnknownPlace)?;
        let open = |entry: &Entry| {
            let record = &entry.record;
            record.is_open_to_all(game, place)
        };
        if self.registry.iter().any(open) {
            return Ok(None);
        }
        let entry = self.start_server(game, place, None, max_players, Vec::new())?;
        let server = entry.record.server;
        self.registry.push(entry);
        Ok(Some(server))
    }

    /// Starts a server of the place on the launcher running the fewest, seating
    /// `players` in it. A launcher that is full or does not answer is passed over for
    /// the next fewest.
    fn start_server(
        &mut self,
        game: GameId,
        place: PlaceId,
        private_server: Option<&str>,
        max_players: usize,
        players: Vec<UserId>,
    ) -> Result<Entry, JoinError> {
        let mut order: Vec<(usize, usize)> = self
            .launchers
            .iter()
            .enumerate()
            .map(|(at, held)| (held.launcher.servers().len(), at))
            .collect();
        // The fewest first; of equals, the one added first.
        order.sort_unstable();
        let mut spec = ServerSpec {
            game,
            place,
            server: ServerId(self.last_server + 1),
            job: teleport::uuid(self.issuer.random()),
            private_server: private_server.map(str::to_owned),
            ticket_key: self.issuer.key(),
            max_players,
        };
        let mut why = JoinError::NoLauncher;
        for (_, at) in order {
            spec.server = ServerId(self.last_server + 1);
            let server = spec.server;
            let held = &mut self.launchers[at];
            match held.launcher.start(&spec) {
                Ok(address) => {
                    self.last_server = server.0;
                    return Ok(Entry {
                        record: ServerRecord {
                            game,
                            place,
                            server,
                            job: spec.job,
                            private_server: spec.private_server,
                            address,
                            players,
                            max_players,
                            closing: false,
                        },
                        launcher: held.number,
                    });
                }
                Err(LaunchError::Full) => why = JoinError::Launch(LaunchError::Full),
                Err(LaunchError::Unreachable) => {
                    // The id may have reached it before it went quiet: it is not
                    // given again.
                    self.last_server = server.0;
                    why = JoinError::Launch(LaunchError::Unreachable);
                }
                Err(error) => {
                    // The id may have reached the launcher; it is not given again.
                    self.last_server = server.0;
                    return Err(JoinError::Launch(error));
                }
            }
        }
        Err(why)
    }

    /// The answer to a join or a teleport to the server at `at` of the registry: the
    /// server, and a new ticket for the user's seat in it.
    fn answer(&mut self, at: usize, user: &UserRecord, arrival: Option<Arrival>) -> JoinAnswer {
        let record = &self.registry[at].record;
        let ticket = self.issuer.issue(&teleport::seat_of(record, user, arrival));
        JoinAnswer {
            server: record.server,
            address: record.address.clone(),
            ticket,
        }
    }

    /// The places of a game, in the order of their ids.
    fn places_of(&self, game: GameId) -> impl Iterator<Item = PlaceId> + '_ {
        let of_game = move |&(of, place): &(GameId, PlaceId)| (of == game).then_some(place);
        self.places.keys().filter_map(of_game)
    }

    /// Bytes nobody can guess, never the same twice.
    fn random(&mut self) -> [u8; 16] {
        self.issuer.random()
    }

    /// The place a running server is of.
    fn place_of(&self, game: GameId, server: ServerId) -> Option<PlaceId> {
        let of = |record: &&ServerRecord| record.game == game && record.server == server;
        self.records().find(of).map(|record| record.place)
    }

    fn records(&self) -> impl Iterator<Item = &ServerRecord> {
        self.registry.iter().map(|entry| &entry.record)
    }

    fn record(&self, at: usize) -> &ServerRecord {
        &self.registry[at].record
    }

    /// Where a user is, as the newest server that has a seat for them.
    fn server_of(&self, game: GameId, user: UserId) -> Option<(PlaceId, String)> {
        let of = |record: &&ServerRecord| record.game == game && record.players.contains(&user);
        let record = self.records().filter(of).last()?;
        Some((record.place, record.job.clone()))
    }

    /// The server of that `JobId`, unless it is stopping.
    fn with_job(&self, game: GameId, job: &str) -> Option<usize> {
        self.records()
            .position(|record| record.game == game && record.job == job && !record.closing)
    }

    /// Whether `users`, who are in the server `from`, fit in the server at `at`.
    fn has_room(&self, at: usize, from: ServerId, users: &[UserId]) -> bool {
        let record = self.record(at);
        let leaves = |player: &&UserId| record.server == from && users.contains(player);
        let staying = record.players.iter().filter(|p| !leaves(p)).count();
        staying + users.len() <= record.max_players
    }

    /// Seats `users`, who are in the server `from`, in the server at `at`.
    fn seat_in(
        &mut self,
        at: usize,
        from: ServerId,
        users: &[UserId],
    ) -> Result<(), TeleportError> {
        if !self.has_room(at, from, users) {
            return Err(TeleportError::new(Refused::Full, "the server is full"));
        }
        self.registry[at].record.players.extend_from_slice(users);
        Ok(())
    }

    /// Seats `users`, who are in the server `from`, together in one server of the place:
    /// the reserved one named, else a public one with room, and a new one if there is
    /// none. The server they are in counts only if somebody stays in it, since one that
    /// empties stops.
    fn seat(
        &mut self,
        game: GameId,
        place: PlaceId,
        from: ServerId,
        private_server: Option<&str>,
        users: &[UserId],
    ) -> Result<usize, TeleportError> {
        let &max_players = self
            .places
            .get(&(game, place))
            .ok_or(JoinError::UnknownPlace)?;
        if users.len() > max_players {
            return Err(TeleportError::new(
                Refused::Full,
                format!("a server of the place takes {max_players} players at most"),
            ));
        }
        for at in 0..self.registry.len() {
            let record = self.record(at);
            let fits = (record.game, record.place) == (game, place)
                && !record.closing
                && record.private_server.as_deref() == private_server;
            if !fits {
                continue;
            }
            if private_server.is_some() {
                self.seat_in(at, from, users)?;
                return Ok(at);
            }
            let empties = record.server == from && record.players.iter().all(|p| users.contains(p));
            if !empties && self.has_room(at, from, users) {
                self.seat_in(at, from, users)?;
                return Ok(at);
            }
        }
        let entry = self.start_server(game, place, private_server, max_players, users.to_vec())?;
        self.registry.push(entry);
        Ok(self.registry.len() - 1)
    }
}

impl ServerRecord {
    /// Whether it is a server of the place that anybody may join.
    fn is_open_to_all(&self, game: GameId, place: PlaceId) -> bool {
        (self.game, self.place) == (game, place) && !self.closing && self.private_server.is_none()
    }
}

impl Coordinator for InProcessCoordinator {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError> {
        // A server that has exited must not be given out.
        self.poll();
        let &max_players = self
            .places
            .get(&(request.game, request.place))
            .ok_or(JoinError::UnknownPlace)?;
        let open = |record: &ServerRecord| record.is_open_to_all(request.game, request.place);
        let user = request.user.user;
        let seated = |record: &ServerRecord| open(record) && record.players.contains(&user);
        let at = self.records().position(seated);
        if let Some(at) = at {
            return Ok(self.answer(at, &request.user, None));
        }
        let has_room =
            |record: &ServerRecord| open(record) && record.players.len() < record.max_players;
        let at = self.records().position(has_room);
        if let Some(at) = at {
            self.registry[at].record.players.push(user);
            return Ok(self.answer(at, &request.user, None));
        }

        // The launcher running the fewest servers starts the new one.
        let entry =
            self.start_server(request.game, request.place, None, max_players, vec![user])?;
        self.registry.push(entry);
        Ok(self.answer(self.registry.len() - 1, &request.user, None))
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        let Some(at) = self
            .registry
            .iter()
            .position(|entry| entry.record.game == game && entry.record.server == server)
        else {
            return;
        };
        let record = &mut self.registry[at].record;
        if let Some(seat) = record.players.iter().position(|&player| player == user) {
            record.players.remove(seat);
        }
        let place = (game, record.place);
        let private = record.private_server.is_some();
        let others_open = self
            .registry
            .iter()
            .enumerate()
            .any(|(other, entry)| other != at && entry.record.is_open_to_all(place.0, place.1));
        let when_empty = self.when_empty.get(&place).copied().unwrap_or_default();
        let stops = match when_empty {
            // A reserved server starts again when somebody is next sent to it.
            _ if private => true,
            WhenEmpty::Stop => true,
            WhenEmpty::Keep => false,
            WhenEmpty::KeepOne => others_open,
        };
        let entry = &mut self.registry[at];
        if stops && entry.record.players.is_empty() && !entry.record.closing {
            entry.record.closing = true;
            // A launcher that no longer runs it reports that at the next poll.
            let number = entry.launcher;
            if let Some(held) = self.launchers.iter_mut().find(|h| h.number == number) {
                let _ = held.launcher.stop(game, server);
            }
        }
    }

    fn asked(&mut self, game: GameId, server: ServerId, number: u64, ask: &ServerAsk) {
        // What this same call hears of must not be answered from a stale registry.
        self.poll();
        let reply = self.answer_server(game, server, ask);
        let of = |entry: &&Entry| entry.record.game == game && entry.record.server == server;
        let Some(number_of_launcher) = self.registry.iter().find(of).map(|entry| entry.launcher)
        else {
            return;
        };
        let held = self.launchers.iter_mut();
        if let Some(held) = held.into_iter().find(|h| h.number == number_of_launcher) {
            held.launcher.tell(game, server, number, &reply);
        }
    }

    fn servers(&self, game: GameId) -> Vec<ServerRecord> {
        self.registry
            .iter()
            .filter(|entry| entry.record.game == game)
            .map(|entry| entry.record.clone())
            .collect()
    }

    fn report(&mut self, report: &ServerReport) {
        self.registry.retain(|entry| {
            entry.record.game != report.game || entry.record.server != report.server
        });
    }

    fn poll(&mut self) {
        let mut at = 0;
        while at < self.launchers.len() {
            let number = self.launchers[at].number;
            let launcher = &mut self.launchers[at].launcher;
            match launcher.poll() {
                Ok(reports) => reports.iter().for_each(|report| self.report(report)),
                Err(Unreachable) => {
                    // Its servers cannot be reached through it, nor stopped: they
                    // and it are forgotten.
                    self.registry.retain(|entry| entry.launcher != number);
                    self.launchers.remove(at);
                    continue;
                }
            }
            // A server that has moved is given out where it is now.
            let statuses = self.launchers[at].launcher.servers();
            for entry in self.registry.iter_mut().filter(|e| e.launcher == number) {
                let record = &mut entry.record;
                let now = statuses
                    .iter()
                    .find(|status| status.game == record.game && status.server == record.server);
                if let Some(status) = now {
                    record.address.clone_from(&status.address);
                }
            }
            at += 1;
        }
        self.hear();
    }
}

/// A boxed coordinator is one, so a wrapper can hold either a box or the coordinator
/// itself.
impl<C: Coordinator + ?Sized> Coordinator for Box<C> {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError> {
        (**self).join(request)
    }
    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        (**self).leave(game, server, user);
    }
    fn asked(&mut self, game: GameId, server: ServerId, number: u64, ask: &ServerAsk) {
        (**self).asked(game, server, number, ask);
    }
    fn servers(&self, game: GameId) -> Vec<ServerRecord> {
        (**self).servers(game)
    }
    fn report(&mut self, report: &ServerReport) {
        (**self).report(report);
    }
    fn poll(&mut self) {
        (**self).poll();
    }
}

#[cfg(test)]
mod tests;
