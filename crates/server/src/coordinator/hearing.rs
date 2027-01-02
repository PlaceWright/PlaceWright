//! A coordinator that hears its game servers' word on a channel.
//!
//! A game server tells the coordinator things through the `NoticeSink` in its door,
//! from wherever it runs: a thread, or a child process whose word a thread reads. The
//! wiring puts that word on a channel, and [`Hearing`] takes it in at the start of
//! every call that can change anything.

use std::net::IpAddr;
use std::sync::mpsc;
use std::time::Instant;

use placewright_roles::{
    Coordinator, GameId, JoinAnswer, JoinError, JoinRequest, ServerAsk, ServerId, ServerLoad,
    ServerNotice, ServerRecord, ServerReport, UserId,
};
use placewright_transport::places::network;

use crate::quiet::{Few, LeftOut};

/// A coordinator, and the channel its servers' word arrives on.
pub struct Hearing<C: Coordinator = Box<dyn Coordinator>> {
    coordinator: C,
    notices: mpsc::Receiver<ServerNotice>,
    on_joined: Option<OnJoined>,
    on_left: Option<OnPlayer>,
    lines: Lines,
    /// The address the request that is being answered came from, if it is known.
    from: Option<IpAddr>,
}

/// What is told of each who leaves a game server.
type OnPlayer = Box<dyn FnMut(GameId, ServerId, UserId)>;

/// What is told of each user a game server lets in, with whether the log is to say so.
type OnJoined = Box<dyn FnMut(GameId, ServerId, UserId, bool)>;

/// What a player caused a line of the log with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Caused {
    Ticket,
    Refusal,
    Joined,
    Left,
}

/// How many lines of each kind are written for a user in a minute, and how many of tickets
/// and refusals for a network. **Proposed:** a user who comes back again and again has a
/// few, and a hundred players behind one address each have theirs.
const MOST_OF_A_USER: u32 = 5;
const MOST_OF_A_NETWORK: u32 = 300;

/// The lines players cause, held to so many a minute.
struct Lines {
    began: Instant,
    users: Few<(Caused, UserId)>,
    networks: Few<Option<IpAddr>>,
}

impl Lines {
    fn new() -> Lines {
        Lines {
            began: Instant::now(),
            users: Few::new(MOST_OF_A_USER),
            networks: Few::new(MOST_OF_A_NETWORK),
        }
    }

    fn may(&mut self, what: Caused, user: UserId) -> bool {
        self.users
            .may((what, user), self.began.elapsed().as_secs_f64())
    }

    /// As [`may`](Self::may), for what anybody can ask for under ever new names.
    fn may_from(&mut self, what: Caused, user: UserId, from: Option<IpAddr>) -> bool {
        let now = self.began.elapsed().as_secs_f64();
        self.may(what, user) && self.networks.may(from.map(network), now)
    }

    fn tell(&mut self, now: f64) {
        for LeftOut { of, lines } in self.users.left_out(now) {
            let Some((what, user)) = of else {
                eprintln!("placewright-server: {lines} lines about many users were left out here");
                continue;
            };
            let what = match what {
                Caused::Ticket => "was given a ticket",
                Caused::Refusal => "could not join",
                Caused::Joined => "joined",
                Caused::Left => "left",
            };
            eprintln!("placewright-server: user {user} {what} {lines} more times, left out here");
        }
        for LeftOut { of, lines } in self.networks.left_out(now) {
            let from = match of.flatten() {
                Some(from) => format!("from {from}"),
                None => "from addresses that are not known".to_owned(),
            };
            eprintln!("placewright-server: {lines} more joins {from} were left out here");
        }
    }
}

impl Drop for Lines {
    fn drop(&mut self) {
        self.tell(f64::INFINITY);
    }
}

impl<C: Coordinator> Hearing<C> {
    pub fn new(coordinator: C, notices: mpsc::Receiver<ServerNotice>) -> Self {
        Hearing {
            coordinator,
            notices,
            on_joined: None,
            on_left: None,
            lines: Lines::new(),
            from: None,
        }
    }

    /// Says where the requests it is given next come from, so that whoever asks again and
    /// again does not fill the log.
    pub fn set_from(&mut self, from: Option<IpAddr>) {
        self.from = from;
    }

    /// Has `on_joined` told of each user a game server lets in from now on, and whether the
    /// log is to have a line of it: it has a few a minute of one user.
    pub fn on_joined(&mut self, on_joined: impl FnMut(GameId, ServerId, UserId, bool) + 'static) {
        self.on_joined = Some(Box::new(on_joined));
    }

    /// Has `on_left` told of each user who leaves a game server from now on.
    pub fn on_left(&mut self, on_left: impl FnMut(GameId, ServerId, UserId) + 'static) {
        self.on_left = Some(Box::new(on_left));
    }

    /// The coordinator itself, as the wiring made it, such as to give it a launcher
    /// that has just come.
    pub fn inner(&mut self) -> &mut C {
        &mut self.coordinator
    }

    fn hear(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                ServerNotice::Joined { game, server, user } => {
                    if let Some(on_joined) = &mut self.on_joined {
                        on_joined(game, server, user, self.lines.may(Caused::Joined, user));
                    }
                }
                ServerNotice::Left { game, server, user } => {
                    if self.lines.may(Caused::Left, user) {
                        eprintln!("placewright-server: user {user} left game server {server}");
                    }
                    if let Some(on_left) = &mut self.on_left {
                        on_left(game, server, user);
                    }
                    self.coordinator.leave(game, server, user);
                }
                ServerNotice::Asked {
                    game,
                    server,
                    number,
                    ask,
                } => self.coordinator.asked(game, server, number, &ask),
                ServerNotice::Done {
                    game,
                    server,
                    number,
                    done,
                } => self.coordinator.done(game, server, number, &done),
                ServerNotice::Load { game, server, load } => {
                    self.coordinator.load(game, server, &load);
                }
                other => eprintln!("warning: the coordinator does not know {other:?}"),
            }
        }
    }
}

impl<C: Coordinator> Coordinator for Hearing<C> {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError> {
        self.hear();
        let answer = self.coordinator.join(request);
        let user = request.user.user;
        match &answer {
            Ok(given) => {
                if self.lines.may_from(Caused::Ticket, user, self.from) {
                    let server = given.server;
                    eprintln!(
                        "placewright-server: user {user} given a ticket to game server {server}"
                    );
                }
            }
            Err(why) => {
                if self.lines.may_from(Caused::Refusal, user, self.from) {
                    eprintln!("placewright-server: user {user} cannot join: {why}");
                }
            }
        }
        answer
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        self.hear();
        self.coordinator.leave(game, server, user);
    }

    fn asked(&mut self, game: GameId, server: ServerId, number: u64, ask: &ServerAsk) {
        self.hear();
        self.coordinator.asked(game, server, number, ask);
    }

    fn done(&mut self, game: GameId, server: ServerId, number: u64, done: &Result<(), String>) {
        self.hear();
        self.coordinator.done(game, server, number, done);
    }

    fn load(&mut self, game: GameId, server: ServerId, load: &ServerLoad) {
        self.hear();
        self.coordinator.load(game, server, load);
    }

    fn servers(&self, game: GameId) -> Vec<ServerRecord> {
        self.coordinator.servers(game)
    }

    fn put_out(&mut self, game: GameId, user: UserId, message: &str) {
        self.hear();
        self.coordinator.put_out(game, user, message);
    }

    fn report(&mut self, report: &ServerReport) {
        self.hear();
        self.coordinator.report(report);
    }

    fn poll(&mut self) {
        self.hear();
        let now = self.lines.began.elapsed().as_secs_f64();
        self.lines.tell(now);
        self.coordinator.poll();
    }
}
