//! The coordinator: the registry of running servers and the answer to a join.

pub(crate) mod client_join;
pub(crate) mod launcher;
pub(crate) mod link;
pub(crate) mod ticket;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use crate::{
    GameId, LaunchError, Launcher, PlaceId, Seat, ServerAddress, ServerId, ServerReport,
    ServerSpec, Ticket, TicketIssuer, Unreachable, UserId, UserRecord,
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

/// A user asking to play a place. A teleport is the same request, made by a game
/// server for one of its players.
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
    pub address: ServerAddress,
    /// The users given a seat here who have not left.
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
    places: HashMap<(GameId, PlaceId), usize>,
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
            places: HashMap::new(),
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
            record.game == game && record.place == place && !record.closing
        };
        if self.registry.iter().any(open) {
            return Ok(None);
        }
        let entry = self.start_server(game, place, max_players, Vec::new())?;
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

    /// The answer to a join: the server, and a new ticket for the user's seat in it.
    fn answer(
        issuer: &mut dyn TicketIssuer,
        record: &ServerRecord,
        user: &UserRecord,
    ) -> JoinAnswer {
        let ticket = issuer.issue(&Seat {
            game: record.game,
            place: record.place,
            server: record.server,
            user: user.user,
            name: user.name.clone(),
            display_name: user.display_name.clone(),
        });
        JoinAnswer {
            server: record.server,
            address: record.address.clone(),
            ticket,
        }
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
        let open = |entry: &&mut Entry| {
            let record = &entry.record;
            record.game == request.game && record.place == request.place && !record.closing
        };
        let user = request.user.user;
        let seated = |entry: &&mut Entry| entry.record.players.contains(&user);
        if let Some(entry) = self.registry.iter_mut().filter(open).find(seated) {
            return Ok(Self::answer(
                &mut *self.issuer,
                &entry.record,
                &request.user,
            ));
        }
        let has_room = |entry: &&mut Entry| entry.record.players.len() < entry.record.max_players;
        if let Some(entry) = self.registry.iter_mut().filter(open).find(has_room) {
            entry.record.players.push(user);
            return Ok(Self::answer(
                &mut *self.issuer,
                &entry.record,
                &request.user,
            ));
        }

        // The launcher running the fewest servers starts the new one.
        let entry = self.start_server(request.game, request.place, max_players, vec![user])?;
        let answer = Self::answer(&mut *self.issuer, &entry.record, &request.user);
        self.registry.push(entry);
        Ok(answer)
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        let Some(at) = self
            .registry
            .iter()
            .position(|entry| entry.record.game == game && entry.record.server == server)
        else {
            return;
        };
        self.registry[at]
            .record
            .players
            .retain(|&player| player != user);
        let place = (game, self.registry[at].record.place);
        let others_open = self.registry.iter().enumerate().any(|(other, entry)| {
            other != at && (entry.record.game, entry.record.place) == place && !entry.record.closing
        });
        let stops = match self.when_empty.get(&place).copied().unwrap_or_default() {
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
mod tests {
    use super::*;
    use crate::coordinator::launcher::fake::{self, Started};
    use crate::coordinator::ticket::fake::Issuer;

    fn user(id: i64) -> UserRecord {
        UserRecord {
            user: UserId(id),
            name: format!("User{id}"),
            display_name: format!("User {id}"),
        }
    }

    const GAME: GameId = GameId(7);
    const PLACE: PlaceId = PlaceId(1);

    fn coordinator(max_players: usize) -> (InProcessCoordinator, Started) {
        let (launcher, started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GAME, PLACE, max_players);
        (coordinator, started)
    }

    fn join(coordinator: &mut InProcessCoordinator, user: i64) -> JoinAnswer {
        let request = JoinRequest {
            game: GAME,
            place: PLACE,
            user: self::user(user),
        };
        coordinator.join(&request).unwrap()
    }

    #[test]
    fn a_server_with_room_is_used_again_and_a_full_one_is_not() {
        let (mut coordinator, started) = coordinator(2);
        let first = join(&mut coordinator, 1);
        assert_eq!(started.specs().len(), 1);
        assert_eq!(started.specs()[0].game, GAME);
        assert_eq!(first.address, ServerAddress("fake:1".to_owned()));

        let second = join(&mut coordinator, 2);
        assert_eq!(
            (&second.server, &second.address),
            (&first.server, &first.address)
        );
        assert_eq!(started.specs().len(), 1);

        let third = join(&mut coordinator, 3);
        assert_ne!(third.server, first.server);
        assert_eq!(started.specs().len(), 2);

        let servers = coordinator.servers(GAME);
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0].players, [UserId(1), UserId(2)]);
        assert_eq!(servers[1].players, [UserId(3)]);
    }

    #[test]
    fn a_server_that_moves_is_given_out_where_it_is_now() {
        let (mut coordinator, started) = coordinator(2);
        let first = join(&mut coordinator, 1);
        started.move_to(first.server, "fake:moved");
        let second = join(&mut coordinator, 2);
        assert_eq!(second.server, first.server);
        assert_eq!(second.address, ServerAddress("fake:moved".to_owned()));
        assert_eq!(coordinator.servers(GAME)[0].address, second.address);
    }

    #[test]
    fn every_answer_carries_a_ticket_for_that_user_and_the_server_gets_the_key() {
        let (mut coordinator, started) = coordinator(2);
        let first = join(&mut coordinator, 1);
        let second = join(&mut coordinator, 2);
        assert_eq!(first.ticket, Issuer.issue(&seat(first.server, 1)));
        assert_eq!(second.ticket, Issuer.issue(&seat(first.server, 2)));
        assert_eq!(started.specs()[0].ticket_key, Issuer.key());
    }

    fn seat(server: ServerId, id: i64) -> Seat {
        let user = user(id);
        Seat {
            game: GAME,
            place: PLACE,
            server,
            user: user.user,
            name: user.name,
            display_name: user.display_name,
        }
    }

    #[test]
    fn a_user_who_joins_again_keeps_the_same_seat() {
        let (mut coordinator, started) = coordinator(1);
        let first = join(&mut coordinator, 1);
        assert_eq!(join(&mut coordinator, 1), first);
        assert_eq!(started.specs().len(), 1);
        assert_eq!(coordinator.servers(GAME)[0].players, [UserId(1)]);
    }

    #[test]
    fn a_place_must_be_known_under_the_game_that_asks() {
        let (mut coordinator, started) = coordinator(2);
        let request = JoinRequest {
            game: GameId(8),
            place: PLACE,
            user: user(1),
        };
        assert_eq!(coordinator.join(&request), Err(JoinError::UnknownPlace));
        assert!(started.specs().is_empty());
    }

    #[test]
    fn games_do_not_share_servers_or_see_each_others() {
        let (mut coordinator, started) = coordinator(2);
        coordinator.add_place(GameId(8), PLACE, 2);
        let mine = join(&mut coordinator, 1);
        let request = JoinRequest {
            game: GameId(8),
            place: PLACE,
            user: user(2),
        };
        let theirs = coordinator.join(&request).unwrap();
        assert_ne!(mine.server, theirs.server);
        assert_eq!(started.specs().len(), 2);
        assert_eq!(coordinator.servers(GAME).len(), 1);
        assert_eq!(coordinator.servers(GameId(8))[0].server, theirs.server);
        assert!(coordinator.servers(GameId(9)).is_empty());
    }

    #[test]
    fn a_server_that_has_exited_is_forgotten_and_not_given_out() {
        let (mut coordinator, started) = coordinator(2);
        let first = join(&mut coordinator, 1);
        started.end(first.server, Err("it fell over".to_owned()));
        coordinator.poll();
        assert!(coordinator.servers(GAME).is_empty());

        let second = join(&mut coordinator, 2);
        started.end(second.server, Ok(()));
        // No poll: the join looks for itself.
        let third = join(&mut coordinator, 3);
        assert_ne!(third.server, second.server);
        assert_eq!(coordinator.servers(GAME).len(), 1);
    }

    #[test]
    fn word_of_an_exit_is_taken_once_however_often_it_is_told() {
        let (mut coordinator, _started) = coordinator(2);
        let first = join(&mut coordinator, 1);
        let other = join(&mut coordinator, 2);
        assert_eq!(first.server, other.server);
        let report = ServerReport {
            game: GAME,
            server: first.server,
            exit: crate::Exit::Finished,
        };
        coordinator.report(&report);
        assert!(coordinator.servers(GAME).is_empty());
        let next = join(&mut coordinator, 1);
        coordinator.report(&report);
        assert_eq!(coordinator.servers(GAME)[0].server, next.server);
        // Another game's server with the same id is not touched.
        coordinator.report(&ServerReport {
            game: GameId(8),
            ..report
        });
        assert_eq!(coordinator.servers(GAME).len(), 1);
    }

    #[test]
    fn the_servers_of_a_launcher_that_does_not_answer_are_forgotten() {
        /// Answers its first look, and none after.
        struct Dead(bool);
        impl Launcher for Dead {
            fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError> {
                Ok(ServerAddress(format!("dead:{}", spec.server)))
            }
            fn stop(&mut self, _: GameId, _: ServerId) -> Result<(), LaunchError> {
                Ok(())
            }
            fn servers(&self) -> Vec<crate::ServerStatus> {
                Vec::new()
            }
            fn report_to(&mut self, _: crate::ReportSink) {}
            fn watch(&mut self) {}
            fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable> {
                let answered = std::mem::replace(&mut self.0, false);
                answered.then(Vec::new).ok_or(Unreachable)
            }
        }
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(Dead(true)));
        coordinator.add_place(GAME, PLACE, 2);
        let request = JoinRequest {
            game: GAME,
            place: PLACE,
            user: user(1),
        };
        coordinator.join(&request).unwrap();
        assert_eq!(coordinator.servers(GAME).len(), 1);
        coordinator.poll();
        assert!(coordinator.servers(GAME).is_empty());
        // It is forgotten too: no machine can host the next.
        assert_eq!(coordinator.join(&request), Err(JoinError::NoLauncher));
    }

    #[test]
    fn a_place_can_keep_its_empty_servers() {
        let (mut coordinator, started) = coordinator(2);
        coordinator.set_when_empty(GAME, PLACE, WhenEmpty::Keep);
        let first = join(&mut coordinator, 1);
        coordinator.leave(GAME, first.server, UserId(1));
        let record = &coordinator.servers(GAME)[0];
        assert!(record.players.is_empty() && !record.closing);
        // The next player is given the server that was kept.
        assert_eq!(join(&mut coordinator, 2).server, first.server);
        assert_eq!(started.specs().len(), 1);
    }

    #[test]
    fn a_place_can_keep_one_server_ready() {
        let (mut coordinator, started) = coordinator(1);
        coordinator.set_when_empty(GAME, PLACE, WhenEmpty::KeepOne);
        let ready = coordinator.start_ready(GAME, PLACE).unwrap().unwrap();
        assert!(coordinator.servers(GAME)[0].players.is_empty());
        // One is running, so no other is started.
        assert_eq!(coordinator.start_ready(GAME, PLACE), Ok(None));
        // The first player is given the ready server and waits for none to start.
        assert_eq!(join(&mut coordinator, 1).server, ready);
        let second = join(&mut coordinator, 2).server;
        assert_eq!(started.specs().len(), 2);
        // A server that empties while another takes players stops; the last is kept.
        coordinator.leave(GAME, ready, UserId(1));
        assert!(coordinator.servers(GAME)[0].closing);
        coordinator.leave(GAME, second, UserId(2));
        let kept = &coordinator.servers(GAME)[1];
        assert!(kept.server == second && !kept.closing);
        assert_eq!(
            coordinator.start_ready(GAME, PlaceId(9)),
            Err(JoinError::UnknownPlace)
        );
    }

    #[test]
    fn a_server_that_empties_is_stopped() {
        let (mut coordinator, started) = coordinator(2);
        let first = join(&mut coordinator, 1);
        join(&mut coordinator, 2);
        coordinator.leave(GAME, first.server, UserId(1));
        assert!(!coordinator.servers(GAME)[0].closing);
        // Another game's word about this server is not taken.
        coordinator.leave(GameId(8), first.server, UserId(2));
        assert_eq!(coordinator.servers(GAME)[0].players, [UserId(2)]);
        coordinator.leave(GAME, first.server, UserId(2));
        assert!(coordinator.servers(GAME)[0].closing);

        // A closing server takes nobody; the fake one has exited by the next look.
        let next = join(&mut coordinator, 3);
        assert_ne!(next.server, first.server);
        assert_eq!(started.specs().len(), 2);
        assert_eq!(coordinator.servers(GAME).len(), 1);
    }

    #[test]
    fn a_join_fails_when_no_server_can_be_started() {
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_place(GAME, PLACE, 2);
        let request = JoinRequest {
            game: GAME,
            place: PLACE,
            user: user(1),
        };
        assert_eq!(coordinator.join(&request), Err(JoinError::NoLauncher));
        coordinator.add_launcher(Box::new(crate::InProcessLauncher::new(|_| {
            Err("no place".to_owned().into())
        })));
        assert_eq!(
            coordinator.join(&request),
            Err(JoinError::Launch(LaunchError::Failed(
                "no place".to_owned()
            )))
        );
        assert!(coordinator.servers(GAME).is_empty());
    }

    #[test]
    fn a_full_launcher_is_passed_over_and_one_that_does_not_answer_is_forgotten() {
        /// A launcher that refuses every start in the same way.
        struct Refuses(LaunchError);
        impl Launcher for Refuses {
            fn start(&mut self, _: &ServerSpec) -> Result<ServerAddress, LaunchError> {
                Err(self.0.clone())
            }
            fn stop(&mut self, _: GameId, _: ServerId) -> Result<(), LaunchError> {
                Err(LaunchError::UnknownServer)
            }
            fn servers(&self) -> Vec<crate::ServerStatus> {
                Vec::new()
            }
            fn report_to(&mut self, _: crate::ReportSink) {}
            fn watch(&mut self) {}
            fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable> {
                match self.0 {
                    LaunchError::Unreachable => Err(Unreachable),
                    _ => Ok(Vec::new()),
                }
            }
        }
        let request = |id| JoinRequest {
            game: GAME,
            place: PLACE,
            user: user(id),
        };
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_place(GAME, PLACE, 1);
        assert_eq!(coordinator.join(&request(1)), Err(JoinError::NoLauncher));
        assert!(JoinError::NoLauncher
            .to_string()
            .contains("no machine can host"));
        coordinator.add_launcher(Box::new(Refuses(LaunchError::Full)));
        assert_eq!(
            coordinator.join(&request(1)),
            Err(JoinError::Launch(LaunchError::Full))
        );
        let (launcher, started) = fake::launcher();
        coordinator.add_launcher(Box::new(launcher));
        // The full one runs fewer, and is asked first; the next one starts it.
        coordinator.join(&request(1)).unwrap();
        assert_eq!(started.specs().len(), 1);
        coordinator.add_launcher(Box::new(Refuses(LaunchError::Unreachable)));
        // The quiet one is forgotten at the next look, before it is asked.
        let second = coordinator.join(&request(2)).unwrap();
        assert_eq!(started.specs().len(), 2);
        assert_eq!(coordinator.launchers.len(), 2);
        // Ids are never given twice.
        assert_eq!(second.server, ServerId(2));
    }

    #[test]
    fn a_new_server_goes_to_the_launcher_running_fewest() {
        let (first, started_first) = fake::launcher();
        let (second, started_second) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(first));
        coordinator.add_launcher(Box::new(second));
        coordinator.add_place(GAME, PLACE, 1);
        for user in 1..=3 {
            join(&mut coordinator, user);
        }
        assert_eq!(started_first.specs().len(), 2);
        assert_eq!(started_second.specs().len(), 1);
    }
}
