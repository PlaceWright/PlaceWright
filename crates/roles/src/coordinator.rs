//! The coordinator: the registry of running servers and the answer to a join.

use std::collections::HashMap;
use std::fmt;

use crate::{GameId, LaunchError, Launcher, PlaceId, ServerAddress, ServerId, ServerSpec, UserId};

/// A user asking to play a place. A teleport is the same request, made by a game
/// server for one of its players.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinRequest {
    pub game: GameId,
    pub place: PlaceId,
    pub user: UserId,
}

/// What lets a user into the server a join was answered with.
///
/// A placeholder: the coordinator does not sign it yet and a game server does not
/// check it, so it holds no bytes that mean anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ticket(pub Vec<u8>);

/// The server a join was given, and what the client needs to connect to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinAnswer {
    pub server: ServerId,
    pub address: ServerAddress,
    pub ticket: Ticket,
}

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
    /// There is no launcher to start a server.
    NoLauncher,
    /// A launcher could not start a server.
    Launch(LaunchError),
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JoinError::UnknownPlace => f.write_str("there is no such place"),
            JoinError::NoLauncher => f.write_str("there is no launcher to start a server"),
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
    /// asked to stop.
    fn leave(&mut self, game: GameId, server: ServerId, user: UserId);

    /// The running servers of one game, in the order they were started.
    fn servers(&self, game: GameId) -> Vec<ServerRecord>;

    /// Takes the launchers' reports and forgets the servers that have exited.
    fn poll(&mut self);
}

struct Entry {
    record: ServerRecord,
    /// Which launcher runs it.
    launcher: usize,
}

/// A coordinator that lives in the caller's process and holds its launchers
/// directly.
#[derive(Default)]
pub struct InProcessCoordinator {
    launchers: Vec<Box<dyn Launcher>>,
    /// The most players a server of each place takes.
    places: HashMap<(GameId, PlaceId), usize>,
    registry: Vec<Entry>,
    last_server: u64,
}

impl InProcessCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a launcher that new servers can be started on.
    pub fn add_launcher(&mut self, launcher: Box<dyn Launcher>) {
        self.launchers.push(launcher);
    }

    /// Makes a place of a game known, with the most players one server of it takes.
    pub fn add_place(&mut self, game: GameId, place: PlaceId, max_players: usize) {
        self.places.insert((game, place), max_players);
    }

    fn answer(entry: &Entry) -> JoinAnswer {
        JoinAnswer {
            server: entry.record.server,
            address: entry.record.address.clone(),
            ticket: Ticket::default(),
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
        let seated = |entry: &&mut Entry| entry.record.players.contains(&request.user);
        if let Some(entry) = self.registry.iter_mut().filter(open).find(seated) {
            return Ok(Self::answer(entry));
        }
        let has_room = |entry: &&mut Entry| entry.record.players.len() < entry.record.max_players;
        if let Some(entry) = self.registry.iter_mut().filter(open).find(has_room) {
            entry.record.players.push(request.user);
            return Ok(Self::answer(entry));
        }

        // The launcher running the fewest servers starts the new one.
        let (index, launcher) = self
            .launchers
            .iter_mut()
            .enumerate()
            .min_by_key(|(_, launcher)| launcher.servers().len())
            .ok_or(JoinError::NoLauncher)?;
        let server = ServerId(self.last_server + 1);
        let address = launcher
            .start(&ServerSpec {
                game: request.game,
                place: request.place,
                server,
            })
            .map_err(JoinError::Launch)?;
        self.last_server = server.0;
        let entry = Entry {
            record: ServerRecord {
                game: request.game,
                place: request.place,
                server,
                address,
                players: vec![request.user],
                max_players,
                closing: false,
            },
            launcher: index,
        };
        let answer = Self::answer(&entry);
        self.registry.push(entry);
        Ok(answer)
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        let Some(entry) = self
            .registry
            .iter_mut()
            .find(|entry| entry.record.game == game && entry.record.server == server)
        else {
            return;
        };
        entry.record.players.retain(|&player| player != user);
        if entry.record.players.is_empty() && !entry.record.closing {
            entry.record.closing = true;
            // A launcher that no longer runs it reports that at the next poll.
            let _ = self.launchers[entry.launcher].stop(game, server);
        }
    }

    fn servers(&self, game: GameId) -> Vec<ServerRecord> {
        self.registry
            .iter()
            .filter(|entry| entry.record.game == game)
            .map(|entry| entry.record.clone())
            .collect()
    }

    fn poll(&mut self) {
        for (index, launcher) in self.launchers.iter_mut().enumerate() {
            for report in launcher.poll() {
                self.registry.retain(|entry| {
                    entry.launcher != index
                        || entry.record.game != report.game
                        || entry.record.server != report.server
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::fake::{self, Started};

    const GAME: GameId = GameId(7);
    const PLACE: PlaceId = PlaceId(1);

    fn coordinator(max_players: usize) -> (InProcessCoordinator, Started) {
        let (launcher, started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new();
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GAME, PLACE, max_players);
        (coordinator, started)
    }

    fn join(coordinator: &mut InProcessCoordinator, user: i64) -> JoinAnswer {
        let request = JoinRequest {
            game: GAME,
            place: PLACE,
            user: UserId(user),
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
        assert_eq!(second, first);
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
            user: UserId(1),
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
            user: UserId(2),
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
        let mut coordinator = InProcessCoordinator::new();
        coordinator.add_place(GAME, PLACE, 2);
        let request = JoinRequest {
            game: GAME,
            place: PLACE,
            user: UserId(1),
        };
        assert_eq!(coordinator.join(&request), Err(JoinError::NoLauncher));
        coordinator.add_launcher(Box::new(crate::InProcessLauncher::new(|_| {
            Err("no place".to_owned())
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
    fn a_new_server_goes_to_the_launcher_running_fewest() {
        let (first, started_first) = fake::launcher();
        let (second, started_second) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new();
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
