//! Teleports: a game server's request that its players be moved to a server of a
//! place, and what else a server's scripts ask of the coordinator about places and
//! servers.
//!
//! A server asks through its door ([`ServerNotice::Asked`](crate::ServerNotice)) and
//! goes on; the coordinator answers when it has the answer, through the launcher that
//! runs the server ([`Launcher::tell`](crate::Launcher::tell)). A teleport is answered
//! with the join answer of each player: the address of the server they go to and a
//! ticket for it, which the server passes on to their clients. Where they come from and
//! the hash of the data they bring are in the ticket. The data itself goes with the
//! client, from the server it leaves to the one it joins, which takes it only if it
//! matches: so a client cannot change it, and the coordinator never carries it.

use std::fmt;

use crate::{
    hex, Coordinator, GameId, InProcessCoordinator, JoinAnswer, JoinError, LaunchError, PlaceId,
    Seat, ServerId, UserId, UserRecord,
};

/// The most players one teleport takes, as documented for `TeleportAsync`.
pub const MOST_TELEPORTED: usize = 50;

/// Which server of a place players are to go to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Destination {
    /// Any public server with room for them all, or a new one.
    #[default]
    Public,
    /// The running public server of that `JobId`.
    Server(String),
    /// The reserved server of that id, started if it is not running.
    Reserved(String),
    /// The reserved server an access code stands for, started if it is not running.
    Code(String),
    /// A new reserved server.
    NewReserved,
}

/// A game server's request to move players of its to a server of a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Teleport {
    pub place: PlaceId,
    pub to: Destination,
    pub players: Vec<UserRecord>,
    /// The name of the `SpawnLocation` they arrive at, or empty.
    pub spawn: String,
    /// The SHA-256 of the teleport data as the server encoded it, if there is any.
    pub data: Option<[u8; 32]>,
    /// Whether a script of the server asked, and not one of a client.
    pub by_server: bool,
}

/// Where a player teleported from, and with what. It crosses in the ticket, and the
/// coordinator, not the player, says where from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub game: GameId,
    pub place: PlaceId,
    /// Everyone who was teleported together, the player among them.
    pub members: Vec<UserId>,
    /// The name of the `SpawnLocation` to arrive at, or empty.
    pub spawn: String,
    /// The SHA-256 of the teleport data the player brings, if there is any.
    pub data: Option<[u8; 32]>,
    /// The access code of the reserved server the player was sent to by one, or empty.
    pub access_code: String,
    pub by_server: bool,
}

/// What a game server asks of its coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerAsk {
    Teleport(Teleport),
    /// Reserve a server of a place: an access code and the id of a new one.
    Reserve {
        place: PlaceId,
    },
    /// Which server of the game a user is in.
    Find {
        user: UserId,
    },
}

/// The coordinator's answer to a [`ServerAsk`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerReply {
    Teleported(Teleported),
    Reserved(Reservation),
    /// The place and the `JobId` of the server the user is in.
    Found {
        place: PlaceId,
        job: String,
    },
    Refused(TeleportError),
}

/// The server a teleport goes to, with each player's way in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Teleported {
    pub place: PlaceId,
    /// The server's `JobId`.
    pub job: String,
    /// Its `PrivateServerId`, or empty for a public server.
    pub private_server: String,
    /// The access code it was reached by or now has, or empty.
    pub access_code: String,
    pub seats: Vec<(UserId, JoinAnswer)>,
}

/// A reserved server that can be teleported to. It starts when somebody is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reservation {
    pub access_code: String,
    /// Its `PrivateServerId`.
    pub private_server: String,
}

/// Why a teleport was refused, as `Enum.TeleportResult` has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Failure,
    NotFound,
    Ended,
    Full,
    Unauthorized,
}

/// A refusal, with words for the script and the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeleportError {
    pub why: Refused,
    pub message: String,
}

impl TeleportError {
    pub fn new(why: Refused, message: impl Into<String>) -> TeleportError {
        TeleportError {
            why,
            message: message.into(),
        }
    }
}

impl fmt::Display for TeleportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TeleportError {}

impl From<JoinError> for TeleportError {
    fn from(error: JoinError) -> TeleportError {
        let why = match &error {
            JoinError::UnknownPlace => Refused::NotFound,
            JoinError::Launch(LaunchError::Full) => Refused::Full,
            _ => Refused::Failure,
        };
        TeleportError::new(why, error.to_string())
    }
}

/// Sixteen bytes as a UUID of version 4.
pub(crate) fn uuid(bytes: [u8; 16]) -> String {
    let bits = u128::from_be_bytes(bytes);
    let bits = bits & !(0xf << 76) & !(0x3 << 62) | (0x4 << 76) | (0x2 << 62);
    let digits = format!("{bits:032x}");
    [
        &digits[..8],
        &digits[8..12],
        &digits[12..16],
        &digits[16..20],
        &digits[20..],
    ]
    .join("-")
}

/// The access code of the reserved server `private_server` of `place`. It holds both,
/// so it is good for as long as a game keeps it, whatever has restarted since. Only
/// game servers can use one, and the id in it cannot be guessed.
fn access_code(place: PlaceId, private_server: &str) -> String {
    let mut bytes = place.0.to_be_bytes().to_vec();
    bytes.extend_from_slice(private_server.as_bytes());
    hex::encode(&bytes)
}

/// The place and the reserved server an access code stands for.
fn read_access_code(code: &str) -> Option<(PlaceId, String)> {
    let bytes = hex::decode(code)?;
    let (place, id) = bytes.split_first_chunk::<8>()?;
    let id = std::str::from_utf8(id).ok().filter(|id| !id.is_empty())?;
    Some((PlaceId(u64::from_be_bytes(*place)), id.to_owned()))
}

impl InProcessCoordinator {
    /// The place a teleport to `place` goes to. In a game of one place that is always
    /// the one, whatever id the script names.
    fn teleport_place(&self, game: GameId, place: PlaceId) -> Result<PlaceId, TeleportError> {
        let places: Vec<PlaceId> = self.places_of(game).collect();
        match places[..] {
            [only] => Ok(only),
            _ if places.contains(&place) => Ok(place),
            _ => Err(TeleportError::new(
                Refused::NotFound,
                format!("this game has no place {place}"),
            )),
        }
    }

    /// Answers what a game server asked.
    pub(crate) fn answer_server(
        &mut self,
        game: GameId,
        server: ServerId,
        ask: &ServerAsk,
    ) -> ServerReply {
        let answer = match ask {
            ServerAsk::Teleport(teleport) => self
                .teleport(game, server, teleport)
                .map(ServerReply::Teleported),
            ServerAsk::Reserve { place } => self.teleport_place(game, *place).map(|place| {
                let private_server = uuid(self.random());
                ServerReply::Reserved(Reservation {
                    access_code: access_code(place, &private_server),
                    private_server,
                })
            }),
            ServerAsk::Find { user } => self
                .server_of(game, *user)
                .map(|(place, job)| ServerReply::Found { place, job })
                .ok_or_else(|| {
                    TeleportError::new(Refused::NotFound, format!("user {user} is not in the game"))
                }),
        };
        answer.unwrap_or_else(ServerReply::Refused)
    }

    /// Gives each player a seat in one server of the place and says how to reach it.
    /// They still hold their seats in `from` until it says they left.
    pub fn teleport(
        &mut self,
        game: GameId,
        from: ServerId,
        teleport: &Teleport,
    ) -> Result<Teleported, TeleportError> {
        self.poll();
        let source = self
            .place_of(game, from)
            .ok_or_else(|| TeleportError::new(Refused::Failure, "the server is not known"))?;
        let mut access = String::new();
        let mut place = self.teleport_place(game, teleport.place)?;
        let private = match &teleport.to {
            Destination::Public | Destination::Server(_) => None,
            Destination::Reserved(id) => Some(id.clone()),
            Destination::NewReserved => {
                let id = uuid(self.random());
                access = access_code(place, &id);
                Some(id)
            }
            Destination::Code(code) => {
                let of = read_access_code(code)
                    .filter(|(of, _)| self.teleport_place(game, *of).is_ok_and(|of| of == place));
                let (_, id) = of.ok_or_else(|| {
                    TeleportError::new(
                        Refused::Unauthorized,
                        "the access code is for no reserved server of that place",
                    )
                })?;
                access.clone_from(code);
                Some(id)
            }
        };
        let users: Vec<UserId> = teleport.players.iter().map(|player| player.user).collect();
        let at = match &teleport.to {
            Destination::Server(job) => {
                let at = self.with_job(game, job).ok_or_else(|| {
                    TeleportError::new(Refused::Ended, "the server is no longer running")
                })?;
                let record = self.record(at);
                if record.private_server.is_some() {
                    return Err(TeleportError::new(
                        Refused::Unauthorized,
                        "the server is reserved: only its own id or access code leads to it",
                    ));
                }
                if record.place != place {
                    return Err(TeleportError::new(
                        Refused::NotFound,
                        "the server is of another place",
                    ));
                }
                self.seat_in(at, from, &users)?;
                at
            }
            _ => self.seat(game, place, from, private.as_deref(), &users)?,
        };
        place = self.record(at).place;
        let arrival = Arrival {
            game,
            place: source,
            members: users,
            spawn: teleport.spawn.clone(),
            data: teleport.data,
            access_code: access.clone(),
            by_server: teleport.by_server,
        };
        let seats = teleport
            .players
            .iter()
            .map(|player| {
                let answer = self.answer(at, player, Some(arrival.clone()));
                (player.user, answer)
            })
            .collect();
        let record = self.record(at);
        Ok(Teleported {
            place,
            job: record.job.clone(),
            private_server: record.private_server.clone().unwrap_or_default(),
            access_code: access,
            seats,
        })
    }
}

/// The seat a ticket is for.
pub(crate) fn seat_of(
    record: &crate::ServerRecord,
    user: &UserRecord,
    arrival: Option<Arrival>,
) -> Seat {
    Seat {
        game: record.game,
        place: record.place,
        server: record.server,
        user: user.user,
        name: user.name.clone(),
        display_name: user.display_name.clone(),
        arrival,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::launcher::fake::{self, Started};
    use crate::coordinator::ticket::fake::Issuer;
    use crate::{JoinRequest, TicketIssuer};

    const GAME: GameId = GameId(7);
    const LOBBY: PlaceId = PlaceId(100);
    const ARENA: PlaceId = PlaceId(200);

    fn user(id: i64) -> UserRecord {
        UserRecord {
            user: UserId(id),
            name: format!("User{id}"),
            display_name: format!("User {id}"),
        }
    }

    fn game(places: &[(PlaceId, usize)]) -> (InProcessCoordinator, Started) {
        let (launcher, started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(launcher));
        for &(place, most) in places {
            coordinator.add_place(GAME, place, most);
        }
        (coordinator, started)
    }

    fn join(coordinator: &mut InProcessCoordinator, place: PlaceId, id: i64) -> ServerId {
        let request = JoinRequest {
            game: GAME,
            place,
            user: user(id),
        };
        coordinator.join(&request).unwrap().server
    }

    fn to(place: PlaceId, to: Destination, users: &[i64]) -> Teleport {
        Teleport {
            place,
            to,
            players: users.iter().map(|&id| user(id)).collect(),
            spawn: String::new(),
            data: None,
            by_server: true,
        }
    }

    fn players(coordinator: &InProcessCoordinator, server: ServerId) -> Vec<i64> {
        let of = |record: crate::ServerRecord| (record.server == server).then_some(record.players);
        let found = coordinator.servers(GAME).into_iter().find_map(of);
        found
            .unwrap_or_default()
            .iter()
            .map(|user| user.0)
            .collect()
    }

    #[test]
    fn a_group_lands_together_in_one_server_of_the_other_place() {
        let (mut coordinator, started) = game(&[(LOBBY, 5), (ARENA, 3)]);
        let lobby = join(&mut coordinator, LOBBY, 1);
        join(&mut coordinator, LOBBY, 2);
        // An arena with room for one, not for both.
        let arena = join(&mut coordinator, ARENA, 8);
        join(&mut coordinator, ARENA, 9);
        let teleport = to(ARENA, Destination::Public, &[1, 2]);
        let went = coordinator.teleport(GAME, lobby, &teleport).unwrap();
        assert_eq!(went.place, ARENA);
        let new = went.seats[0].1.server;
        assert!(went.seats.iter().all(|(_, answer)| answer.server == new));
        assert_ne!(new, arena);
        assert_eq!(players(&coordinator, new), [1, 2]);
        assert_eq!(started.specs().last().unwrap().job, went.job);
        assert_eq!((went.private_server, went.access_code), Default::default());
        // Both are in the lobby until it says they left.
        assert_eq!(players(&coordinator, lobby), [1, 2]);
        coordinator.leave(GAME, lobby, UserId(1));
        coordinator.leave(GAME, lobby, UserId(2));
        assert_eq!(players(&coordinator, new), [1, 2]);
    }

    #[test]
    fn in_a_game_of_one_place_every_teleport_goes_to_it() {
        let (mut coordinator, _started) = game(&[(LOBBY, 5)]);
        let lobby = join(&mut coordinator, LOBBY, 1);
        let teleport = to(PlaceId(987_654), Destination::Public, &[1]);
        let went = coordinator.teleport(GAME, lobby, &teleport).unwrap();
        assert_eq!(went.place, LOBBY);
        // The player was alone, so the server they leave stops: they get a new one.
        assert_ne!(went.seats[0].1.server, lobby);
        // One of several who goes is seated where the others stay.
        join(&mut coordinator, LOBBY, 2);
        let (_, job) = coordinator.server_of(GAME, UserId(2)).unwrap();
        let of = coordinator.with_job(GAME, &job).unwrap();
        let from = coordinator.record(of).server;
        join(&mut coordinator, LOBBY, 3);
        let went = coordinator.teleport(GAME, from, &to(ARENA, Destination::Public, &[2]));
        assert_eq!(went.unwrap().seats[0].1.server, from);
        // Two seats until the old connection has closed.
        let twos =
            |c: &InProcessCoordinator| players(c, from).iter().filter(|&&id| id == 2).count();
        assert_eq!(twos(&coordinator), 2);
        coordinator.leave(GAME, from, UserId(2));
        assert_eq!(twos(&coordinator), 1);
    }

    #[test]
    fn a_place_the_game_does_not_have_is_not_found() {
        let (mut coordinator, _started) = game(&[(LOBBY, 5), (ARENA, 3)]);
        let lobby = join(&mut coordinator, LOBBY, 1);
        let teleport = to(PlaceId(3), Destination::Public, &[1]);
        let error = coordinator.teleport(GAME, lobby, &teleport).unwrap_err();
        assert_eq!(error.why, Refused::NotFound);
        let full = to(ARENA, Destination::Public, &[1, 2, 3, 4]);
        let error = coordinator.teleport(GAME, lobby, &full).unwrap_err();
        assert_eq!(error.why, Refused::Full);
    }

    #[test]
    fn a_reserved_server_is_reached_by_its_id_or_its_code_alone() {
        let (mut coordinator, started) = game(&[(LOBBY, 5), (ARENA, 2)]);
        let lobby = join(&mut coordinator, LOBBY, 1);
        let ServerReply::Reserved(reserved) =
            coordinator.answer_server(GAME, lobby, &ServerAsk::Reserve { place: ARENA })
        else {
            panic!("the server was not reserved");
        };
        // Nothing starts until somebody is sent there.
        assert_eq!(started.specs().len(), 1);
        let by_code = Destination::Code(reserved.access_code.clone());
        let went = coordinator
            .teleport(GAME, lobby, &to(ARENA, by_code.clone(), &[1]))
            .unwrap();
        assert_eq!(went.private_server, reserved.private_server);
        assert_eq!(went.access_code, reserved.access_code);
        let server = went.seats[0].1.server;
        assert_eq!(
            started.specs()[1].private_server.as_ref(),
            Some(&reserved.private_server)
        );
        // Nobody else is put there, by a join, a teleport or its `JobId`.
        assert_ne!(join(&mut coordinator, ARENA, 5), server);
        let public = to(ARENA, Destination::Public, &[1]);
        let elsewhere = coordinator.teleport(GAME, lobby, &public).unwrap();
        assert_ne!(elsewhere.seats[0].1.server, server);
        let named = to(ARENA, Destination::Server(went.job), &[1]);
        let error = coordinator.teleport(GAME, lobby, &named).unwrap_err();
        assert_eq!(error.why, Refused::Unauthorized);
        // Its id leads there too, while there is room.
        let by_id = Destination::Reserved(reserved.private_server.clone());
        let more = coordinator
            .teleport(GAME, lobby, &to(ARENA, by_id.clone(), &[2]))
            .unwrap();
        assert_eq!(more.seats[0].1.server, server);
        let error = coordinator
            .teleport(GAME, lobby, &to(ARENA, by_id, &[3]))
            .unwrap_err();
        assert_eq!(error.why, Refused::Full);
        // Emptied it stops, and the code starts another under the same id.
        coordinator.leave(GAME, server, UserId(1));
        coordinator.leave(GAME, server, UserId(2));
        let again = coordinator
            .teleport(GAME, lobby, &to(ARENA, by_code, &[1]))
            .unwrap();
        assert_ne!(again.seats[0].1.server, server);
        assert_eq!(again.private_server, reserved.private_server);
        // A code for one place is no way into another, nor is anything else.
        for code in [reserved.access_code, "nonsense".to_owned(), String::new()] {
            let error = coordinator
                .teleport(GAME, lobby, &to(LOBBY, Destination::Code(code), &[1]))
                .unwrap_err();
            assert_eq!(error.why, Refused::Unauthorized);
        }
    }

    #[test]
    fn a_user_is_found_and_followed_by_the_servers_name() {
        let (mut coordinator, started) = game(&[(LOBBY, 5), (ARENA, 2)]);
        let lobby = join(&mut coordinator, LOBBY, 1);
        let arena = join(&mut coordinator, ARENA, 2);
        let find = ServerAsk::Find { user: UserId(2) };
        coordinator.asked(GAME, lobby, 4, &find);
        let told = started.told();
        let [(to_lobby, 4, ServerReply::Found { place, job })] = &told[..] else {
            panic!("{told:?}");
        };
        assert_eq!((*to_lobby, *place), (lobby, ARENA));
        let follow = to(ARENA, Destination::Server(job.clone()), &[1]);
        let went = coordinator.teleport(GAME, lobby, &follow).unwrap();
        assert_eq!(went.seats[0].1.server, arena);
        coordinator.asked(GAME, lobby, 5, &ServerAsk::Find { user: UserId(77) });
        assert!(matches!(
            &started.told()[..],
            [(_, 5, ServerReply::Refused(error))] if error.why == Refused::NotFound
        ));
        started.end(arena, Ok(()));
        let error = coordinator.teleport(GAME, lobby, &follow).unwrap_err();
        assert_eq!(error.why, Refused::Ended);
    }

    #[test]
    fn an_id_made_of_random_bytes_is_a_uuid() {
        assert_eq!(uuid([0xff; 16]), "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert_ne!(uuid(Issuer.random()), uuid(Issuer.random()));
    }
}
