//! The coordinator's side of its agents: the agents on host machines that have
//! joined it, each a [`Launcher`] to the coordinator.
//!
//! An agent's requests are answered here, on the API's own thread, and never wait on
//! the thread that holds the coordinator, which may itself be waiting for an agent to
//! start a server. [`Agents`] is what both threads share. The coordinator's thread
//! takes each agent that has joined with [`Agents::joined`] and adds it as a
//! launcher. Its `start` hands the agent an order and waits for the agent's word; its
//! `poll` finds an agent not heard from within the time limit gone, and the
//! coordinator forgets it and its servers.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use placewright_http::agent::{
    self, AgentJoin, AgentJoined, AgentSecret, AgentServer, Challenge, Do, Event, LogLine, News,
    Order, Orders, OrdersAsk,
};
use placewright_login::servers;
use placewright_roles::{
    GameId, HostedMachine, LaunchError, Launcher, MachineLoad, PlaceId, ReportSink, ServerAddress,
    ServerId, ServerNotice, ServerOrder, ServerReply, ServerReport, ServerSpec, ServerState,
    ServerStatus, Started, Unreachable, UserId,
};
use placewright_transport::places::network;
use tokio::sync::Notify;

use crate::coordinator::face::{forwarded_for, Peer};
use crate::lock;
use crate::quiet::{Few, LeftOut};

/// How long a challenge may be answered.
const CHALLENGE_LIFE: Duration = Duration::from_secs(30);
/// The most challenges outstanding; the oldest is dropped for a new one.
const MOST_CHALLENGES: usize = 256;
/// How many agents that were refused have a line in the log in a minute, for each network:
/// anybody may ask. **Proposed:** an agent asks again every second.
const REFUSED_LINES: u32 = 5;
/// How much of the build an agent says it is the log is given.
const MOST_OF_A_BUILD: usize = 64;
/// How long the coordinator waits for an agent to say a server it was told to start
/// has started: the agent waits 60 seconds for the server, and the word takes a
/// moment to come.
const START_WAIT: Duration = Duration::from_secs(75);

/// One agent that has joined.
struct Joined {
    /// The most game servers it runs at once.
    max_servers: usize,
    /// The UDP ports its game servers listen on, if it was given a range, and the host
    /// players reach them by.
    ports: Option<String>,
    host: Option<String>,
    /// Where the agent itself was seen to be, for a relay to reach its game servers at.
    seen_at: IpAddr,
    last_heard: Instant,
    gone: bool,
    /// Orders given and not yet taken, and the number of the last one given.
    orders: Vec<Order>,
    last_order: u64,
    /// Wakes its ask for orders.
    wake: Arc<Notify>,
    servers: Vec<AgentServer>,
    /// The answers to starts not yet collected.
    started: HashMap<u64, Result<ServerAddress, LaunchError>>,
    /// Exits told and not yet taken by its launcher.
    exits: Vec<ServerReport>,
    /// How busy its machine is, as it last said.
    machine: Option<MachineLoad>,
}

#[derive(Default)]
struct Hub {
    challenges: Vec<(Vec<u8>, Instant)>,
    agents: HashMap<u64, Joined>,
    tokens: HashMap<String, u64>,
    last_agent: u64,
    /// Agents that have joined and not yet been taken by the coordinator's thread.
    new: Vec<u64>,
    /// The coordinator is stopping: no agent joins it any more.
    stopping: bool,
}

/// A host machine, as its agent told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub agent: u64,
    /// The UDP ports its game servers listen on, if it was given a range.
    pub ports: Option<String>,
    /// The host players reach its game servers by, if it was given one.
    pub host: Option<String>,
    /// Where the agent was seen to be. Players are never told it.
    pub seen_at: IpAddr,
}

/// Takes what a machine, by its name, and its game servers wrote. It waits for nothing.
pub type Wrote = Box<dyn FnMut(&str, Vec<LogLine>) + Send>;

/// The agents of one coordinator, shared by the API's thread and the coordinator's.
pub struct Agents {
    secret: AgentSecret,
    hub: Mutex<Hub>,
    /// Told whenever an agent's word arrives, for a start waiting on it.
    heard: Condvar,
    notices: Mutex<mpsc::Sender<ServerNotice>>,
    wrote: Mutex<Option<Wrote>>,
    /// The users who were deleted, whom each agent erases from the stores of its machine.
    erased: Mutex<Vec<(GameId, UserId)>>,
    /// The networks agents were refused from, for the log.
    refused: Mutex<Few<IpAddr>>,
    began: Instant,
    /// How long an agent may go unheard before it is taken to be gone.
    limit: Duration,
}

impl Agents {
    /// Agents that prove `secret`, whose servers' word for the coordinator goes on
    /// `notices`. One not heard from within `limit` is gone: at most
    /// [`agent::TIME_LIMIT_MS`], after which an agent takes itself to be forgotten.
    pub fn new(
        secret: AgentSecret,
        notices: mpsc::Sender<ServerNotice>,
        limit: Duration,
    ) -> Arc<Agents> {
        Arc::new(Agents {
            secret,
            hub: Mutex::new(Hub::default()),
            heard: Condvar::new(),
            notices: Mutex::new(notices),
            wrote: Mutex::new(None),
            erased: Mutex::default(),
            refused: Mutex::new(Few::new(REFUSED_LINES)),
            began: Instant::now(),
            limit,
        })
    }

    /// Writes that an agent at `from` was refused, unless many were.
    fn refused(&self, from: IpAddr, why: &str) {
        let now = self.began.elapsed().as_secs_f64();
        if lock(&self.refused).may(network(from), now) {
            eprintln!("placewright-server: an agent at {from} was refused: {why}");
        }
    }

    /// Says what was left out of that, every now and then.
    pub fn tell(&self) {
        let now = self.began.elapsed().as_secs_f64();
        for LeftOut { of, lines } in lock(&self.refused).left_out(now) {
            let from = of.map_or_else(|| "many addresses".to_owned(), |from| from.to_string());
            eprintln!(
                "placewright-server: {lines} more refusals of an agent at {from} were left out here"
            );
        }
    }

    /// Hands `wrote` what the agents and their game servers write, which is dropped
    /// otherwise.
    pub fn on_written(&self, wrote: Wrote) {
        *lock(&self.wrote) = Some(wrote);
    }

    fn hub(&self) -> MutexGuard<'_, Hub> {
        lock(&self.hub)
    }

    /// Each agent that has joined since the last call, as a launcher for the
    /// coordinator.
    pub fn joined(self: &Arc<Self>) -> Vec<Box<dyn Launcher>> {
        let mut hub = self.hub();
        let new = std::mem::take(&mut hub.new);
        // What they missed while they were away.
        for (game, user) in lock(&self.erased).iter() {
            for number in &new {
                if let Some(joined) = hub.agents.get_mut(number) {
                    AgentLauncher::give(joined, erase(*game, *user));
                }
            }
        }
        drop(hub);
        new.into_iter()
            .map(|number| {
                Box::new(AgentLauncher {
                    agents: Arc::clone(self),
                    number,
                    sink: None,
                    unpolled: Vec::new(),
                    stopping: Vec::new(),
                    begun: Vec::new(),
                }) as Box<dyn Launcher>
            })
            .collect()
    }

    /// The machine a game server runs on, as its agent told of it; `None` for a server
    /// no agent runs.
    pub fn machine_of(&self, server: ServerId) -> Option<Machine> {
        let hub = self.hub();
        let runs = |joined: &&Joined| joined.servers.iter().any(|s| s.server == server.0);
        let (number, joined) = hub.agents.iter().find(|(_, joined)| runs(joined))?;
        Some(Machine {
            agent: *number,
            ports: joined.ports.clone(),
            host: joined.host.clone(),
            seen_at: joined.seen_at,
        })
    }

    /// Has every agent erase a user who was deleted, and each that joins from now on.
    pub fn erase(&self, game: GameId, user: UserId) {
        let mut hub = self.hub();
        let known = hub.new.clone();
        for (number, joined) in &mut hub.agents {
            // One that is not taken yet is told with the others it missed.
            if !joined.gone && !known.contains(number) {
                AgentLauncher::give(joined, erase(game, user));
            }
        }
        let mut erased = lock(&self.erased);
        if !erased.contains(&(game, user)) {
            erased.push((game, user));
        }
    }

    /// Forgets every agent, as a coordinator does that is stopping: each is told so
    /// at once, at its next request or the one it is waiting on, and stops its
    /// servers. None joins from then on, so one that tries again at once does not join
    /// this coordinator as it goes, but the one that starts in its place.
    pub fn forget_all(&self) {
        let mut hub = self.hub();
        hub.stopping = true;
        for joined in hub.agents.values_mut() {
            joined.gone = true;
            joined.wake.notify_one();
        }
        hub.tokens.clear();
    }

    /// The agents' paths of the API.
    pub fn routes<S>(self: &Arc<Self>) -> Router<S> {
        Router::new()
            .route(agent::CHALLENGE, post(challenge))
            .route(agent::JOIN, post(join))
            .route(agent::ORDERS, post(orders))
            .route(agent::NEWS, post(news))
            .with_state(Arc::clone(self))
    }
}

fn words(status: StatusCode, text: &str) -> Response {
    (status, format!("{text}\n")).into_response()
}

fn unreadable(error: &serde_json::Error) -> Response {
    words(
        StatusCode::BAD_REQUEST,
        &format!("the request does not read: {error}"),
    )
}

fn forgotten() -> Response {
    words(
        StatusCode::GONE,
        "the coordinator does not know this agent: join again",
    )
}

fn stopping() -> Response {
    words(
        StatusCode::SERVICE_UNAVAILABLE,
        "the coordinator is stopping: try again in a moment",
    )
}

async fn challenge(State(agents): State<Arc<Agents>>) -> Response {
    let Ok(challenge) = agent::new_challenge() else {
        return words(StatusCode::INTERNAL_SERVER_ERROR, "no randomness");
    };
    let mut hub = agents.hub();
    if hub.stopping {
        return stopping();
    }
    let now = Instant::now();
    hub.challenges
        .retain(|(_, given)| now.duration_since(*given) < CHALLENGE_LIFE);
    if hub.challenges.len() >= MOST_CHALLENGES {
        hub.challenges.remove(0);
    }
    hub.challenges.push((challenge.clone(), now));
    Json(Challenge {
        challenge: agent::hex(&challenge),
    })
    .into_response()
}

/// Where an agent is: the other end of its connection, or where a proxy on this machine
/// says that is.
fn whereabouts(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    match forwarded_for(headers) {
        Some(forwarded) if peer.ip().is_loopback() => forwarded,
        _ => peer.ip(),
    }
}

async fn join(
    State(agents): State<Arc<Agents>>,
    ConnectInfo(Peer(peer)): ConnectInfo<Peer>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let join: AgentJoin = match serde_json::from_slice(&body) {
        Ok(join) => join,
        Err(error) => return unreadable(&error),
    };
    let mut hub = agents.hub();
    if hub.stopping {
        return stopping();
    }
    // A challenge is good once, and only while it is fresh. One that is not is no refusal
    // of the agent: it may be of the coordinator that was here before this one.
    let challenge = agent::from_hex(&join.challenge).unwrap_or_default();
    let now = Instant::now();
    let given = hub
        .challenges
        .iter()
        .position(|(bytes, at)| *bytes == challenge && now.duration_since(*at) < CHALLENGE_LIFE);
    let Some(given) = given else {
        return words(
            StatusCode::GONE,
            "the challenge was not given or has expired: ask for another",
        );
    };
    hub.challenges.remove(given);
    let proof = agent::from_hex(&join.proof).unwrap_or_default();
    if !agents.secret.proves(&challenge, &proof) {
        let from = whereabouts(peer, &headers);
        agents.refused(from, "it does not hold the agents' secret");
        return words(
            StatusCode::FORBIDDEN,
            "it does not hold this coordinator's agents' secret",
        );
    }
    let build = placewright_roles::build::id();
    if join.build != build {
        let its: String = join.build.chars().take(MOST_OF_A_BUILD).collect();
        let why = format!("it is build {its:?}, and this is build {build}");
        agents.refused(whereabouts(peer, &headers), &why);
        return words(
            StatusCode::CONFLICT,
            &format!(
                "it is build {}, and the coordinator is build {build}: give both the same \
                 server output",
                join.build
            ),
        );
    }
    let Ok(token) = agent::random_bytes(16) else {
        return words(StatusCode::INTERNAL_SERVER_ERROR, "no randomness");
    };
    let token = agent::hex(&token);
    hub.last_agent += 1;
    let number = hub.last_agent;
    hub.agents.insert(
        number,
        Joined {
            max_servers: join.max_servers,
            ports: join.ports.clone(),
            host: join.host.clone(),
            seen_at: whereabouts(peer, &headers),
            last_heard: now,
            gone: false,
            orders: Vec::new(),
            last_order: 0,
            wake: Arc::new(Notify::new()),
            servers: Vec::new(),
            started: HashMap::new(),
            exits: Vec::new(),
            machine: None,
        },
    );
    hub.tokens.insert(token.clone(), number);
    hub.new.push(number);
    let ports = join
        .ports
        .map_or_else(String::new, |p| format!(", UDP ports {p}"));
    let host = join
        .host
        .map_or_else(String::new, |h| format!(", host {h}"));
    eprintln!(
        "placewright-server: agent {number} joined: up to {} game servers{ports}{host}",
        join.max_servers
    );
    Json(AgentJoined {
        agent: number,
        token,
    })
    .into_response()
}

/// The agent a token is, heard from now; `None` for one forgotten or gone.
fn heard_from<'a>(hub: &'a mut Hub, token: &str) -> Option<(u64, &'a mut Joined)> {
    let number = *hub.tokens.get(token)?;
    let joined = hub.agents.get_mut(&number)?;
    if joined.gone {
        return None;
    }
    joined.last_heard = Instant::now();
    Some((number, joined))
}

async fn orders(State(agents): State<Arc<Agents>>, body: Bytes) -> Response {
    let ask: OrdersAsk = match serde_json::from_slice(&body) {
        Ok(ask) => ask,
        Err(error) => return unreadable(&error),
    };
    let wake = {
        let mut hub = agents.hub();
        let Some((_, joined)) = heard_from(&mut hub, &ask.token) else {
            return forgotten();
        };
        joined
            .orders
            .retain(|order| order.number > ask.taken_through);
        if !joined.orders.is_empty() {
            return Json(Orders {
                orders: joined.orders.clone(),
            })
            .into_response();
        }
        Arc::clone(&joined.wake)
    };
    // A fifth of a shorter limit, so that an agent is heard from well within it.
    let hold = Duration::from_millis(agent::ORDERS_HOLD_MS).min(agents.limit / 5);
    let _ = tokio::time::timeout(hold, wake.notified()).await;
    let mut hub = agents.hub();
    let Some((_, joined)) = heard_from(&mut hub, &ask.token) else {
        return forgotten();
    };
    Json(Orders {
        orders: joined.orders.clone(),
    })
    .into_response()
}

fn unread(agent: u64, server: u64, what: &str) {
    eprintln!("warning: what game server {server} on agent {agent} {what} does not read");
}

async fn news(State(agents): State<Arc<Agents>>, body: Bytes) -> Response {
    let news: News = match serde_json::from_slice(&body) {
        Ok(news) => news,
        Err(error) => return unreadable(&error),
    };
    let mut told = Vec::new();
    let machine;
    {
        let mut hub = agents.hub();
        let Some((number, joined)) = heard_from(&mut hub, &news.token) else {
            return forgotten();
        };
        machine = match &joined.host {
            Some(host) => host.clone(),
            None => joined.seen_at.to_string(),
        };
        joined.servers = news.servers;
        joined.machine = news.machine.map(MachineLoad::from).or(joined.machine);
        for event in news.events {
            match event {
                Event::Started { server, address } => {
                    joined.started.insert(server, Ok(ServerAddress(address)));
                }
                Event::NotStarted { server, full, why } => {
                    let error = if full {
                        LaunchError::Full
                    } else {
                        LaunchError::Failed(format!("on agent {number}: {why}"))
                    };
                    joined.started.insert(server, Err(error));
                }
                Event::Joined { game, server, user } => told.push(ServerNotice::Joined {
                    game: GameId(game),
                    server: ServerId(server),
                    user: UserId(user),
                }),
                Event::Left { game, server, user } => told.push(ServerNotice::Left {
                    game: GameId(game),
                    server: ServerId(server),
                    user: UserId(user),
                }),
                Event::Asked {
                    game,
                    server,
                    number: asked,
                    ask,
                } => match servers::read_ask(&ask) {
                    Some(ask) => told.push(ServerNotice::Asked {
                        game: GameId(game),
                        server: ServerId(server),
                        number: asked,
                        ask,
                    }),
                    None => unread(number, server, "asks"),
                },
                Event::Done {
                    game,
                    server,
                    number: order,
                    done,
                } => match servers::read_done(&done) {
                    Some(done) => told.push(ServerNotice::Done {
                        game: GameId(game),
                        server: ServerId(server),
                        number: order,
                        done,
                    }),
                    None => unread(number, server, "answers"),
                },
                Event::Report {
                    game,
                    server,
                    report,
                } => match servers::read_load(&report) {
                    Some(load) => told.push(ServerNotice::Load {
                        game: GameId(game),
                        server: ServerId(server),
                        load,
                    }),
                    None => unread(number, server, "reports"),
                },
                Event::Exited {
                    game,
                    server,
                    exit,
                    why,
                } => {
                    joined.exits.push(ServerReport {
                        game: GameId(game),
                        server: ServerId(server),
                        exit: agent::exit_told(exit, why),
                    });
                }
            }
        }
    }
    agents.heard.notify_all();
    if let Some(wrote) = &mut *lock(&agents.wrote) {
        wrote(&machine, news.log);
    }
    let notices = lock(&agents.notices);
    for notice in told {
        // A coordinator that is gone has nobody left to tell.
        let _ = notices.send(notice);
    }
    StatusCode::NO_CONTENT.into_response()
}

fn erase(game: GameId, user: UserId) -> Do {
    Do::Erase {
        game: game.0,
        user: user.0,
    }
}

/// One agent, as the coordinator holds it: a launcher whose servers run on the
/// agent's machine.
struct AgentLauncher {
    agents: Arc<Agents>,
    number: u64,
    sink: Option<ReportSink>,
    unpolled: Vec<ServerReport>,
    /// The servers asked to stop, which it may not yet say are stopping.
    stopping: Vec<(GameId, ServerId)>,
    /// The servers begun and not yet known to have started, and since when.
    begun: Vec<(GameId, ServerId, Instant)>,
}

impl AgentLauncher {
    /// Gives the agent an order, and wakes its ask for orders.
    fn give(joined: &mut Joined, order: Do) {
        joined.last_order += 1;
        joined.orders.push(Order {
            number: joined.last_order,
            order,
        });
        joined.wake.notify_one();
    }

    /// Orders a server started, if the agent has room for one.
    fn order_start(&self, spec: &ServerSpec) -> Result<(), LaunchError> {
        let mut hub = self.agents.hub();
        let Some(joined) = hub.agents.get_mut(&self.number) else {
            return Err(LaunchError::Unreachable);
        };
        if self.quiet(joined) {
            return Err(LaunchError::Unreachable);
        }
        // One that has started and is not yet told of here is in both.
        let listed = |id: &ServerId| joined.servers.iter().any(|s| s.server == id.0);
        let begun = self.begun.iter().filter(|(_, id, _)| !listed(id)).count();
        if joined.servers.len() + begun >= joined.max_servers {
            return Err(LaunchError::Full);
        }
        AgentLauncher::give(
            joined,
            Do::Start {
                game: spec.game.0,
                place: spec.place.0,
                server: spec.server.0,
                ticket_key: agent::hex(&spec.ticket_key.0),
                max_players: spec.max_players,
                job: spec.job.clone(),
                private_server: spec.private_server.clone(),
            },
        );
        Ok(())
    }

    /// Whether the agent has not been heard from within the time limit, marking it
    /// gone if so: from then on it is told it is not known.
    fn quiet(&self, joined: &mut Joined) -> bool {
        if !joined.gone && joined.last_heard.elapsed() > self.agents.limit {
            joined.gone = true;
            eprintln!(
                "placewright-server: agent {} has not been heard from in {} seconds: its \
                 game servers are dropped",
                self.number,
                self.agents.limit.as_secs()
            );
        }
        joined.gone
    }
}

impl Launcher for AgentLauncher {
    fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError> {
        let server = spec.server.0;
        self.order_start(spec)?;
        let mut hub = self.agents.hub();
        let asked = Instant::now();
        loop {
            let Some(joined) = hub.agents.get_mut(&self.number) else {
                return Err(LaunchError::Unreachable);
            };
            if let Some(answer) = joined.started.remove(&server) {
                return answer;
            }
            if self.quiet(joined) {
                return Err(LaunchError::Unreachable);
            }
            if asked.elapsed() > START_WAIT {
                // Should it start after all, it is stopped: nobody is given it.
                AgentLauncher::give(
                    joined,
                    Do::Stop {
                        game: spec.game.0,
                        server,
                    },
                );
                return Err(LaunchError::Unreachable);
            }
            hub = self
                .agents
                .heard
                .wait_timeout(hub, Duration::from_millis(100))
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }

    fn begin(&mut self, spec: &ServerSpec) -> Result<(), LaunchError> {
        self.order_start(spec)?;
        self.begun.push((spec.game, spec.server, Instant::now()));
        Ok(())
    }

    fn begun(&mut self) -> Vec<Started> {
        let mut hub = self.agents.hub();
        let Some(joined) = hub.agents.get_mut(&self.number) else {
            return Vec::new();
        };
        let mut came = Vec::new();
        self.begun.retain(|&(game, server, since)| {
            let result = match joined.started.remove(&server.0) {
                Some(result) => result,
                None if since.elapsed() > START_WAIT => {
                    // Should it start after all, it is stopped: nobody is given it.
                    let (game, server) = (game.0, server.0);
                    AgentLauncher::give(joined, Do::Stop { game, server });
                    Err(LaunchError::Unreachable)
                }
                None => return true,
            };
            came.push((game, server, result));
            false
        });
        came
    }

    fn order(
        &mut self,
        game: GameId,
        server: ServerId,
        number: u64,
        order: &ServerOrder,
    ) -> Result<(), String> {
        let mut hub = self.agents.hub();
        let joined = hub.agents.get_mut(&self.number);
        let joined = joined.filter(|joined| !joined.gone);
        let joined = joined.ok_or_else(|| "its machine no longer answers".to_owned())?;
        AgentLauncher::give(
            joined,
            Do::Order {
                game: game.0,
                server: server.0,
                number,
                order: servers::order_word(order),
            },
        );
        Ok(())
    }

    fn machine(&self) -> Option<HostedMachine> {
        let hub = self.agents.hub();
        let joined = hub.agents.get(&self.number);
        Some(HostedMachine {
            agent: Some(self.number),
            host: joined.and_then(|joined| joined.host.clone()),
            ports: joined.and_then(|joined| joined.ports.clone()),
            seen_at: joined.map(|joined| joined.seen_at.to_string()),
            unheard_ms: joined.map(|joined| joined.last_heard.elapsed().as_millis() as u64),
            most_servers: joined.map(|joined| joined.max_servers),
            servers: 0,
            load: joined.and_then(|joined| joined.machine),
        })
    }

    fn stop(&mut self, game: GameId, server: ServerId) -> Result<(), LaunchError> {
        let mut hub = self.agents.hub();
        let Some(joined) = hub.agents.get_mut(&self.number) else {
            return Err(LaunchError::Unreachable);
        };
        let runs = joined
            .servers
            .iter()
            .any(|s| s.game == game.0 && s.server == server.0);
        if !runs {
            return Err(LaunchError::UnknownServer);
        }
        if !self.stopping.contains(&(game, server)) {
            self.stopping.push((game, server));
            AgentLauncher::give(
                joined,
                Do::Stop {
                    game: game.0,
                    server: server.0,
                },
            );
        }
        Ok(())
    }

    fn tell(&mut self, game: GameId, server: ServerId, number: u64, reply: &ServerReply) {
        let mut hub = self.agents.hub();
        if let Some(joined) = hub.agents.get_mut(&self.number) {
            let reply = servers::reply_word(reply);
            AgentLauncher::give(
                joined,
                Do::Tell {
                    game: game.0,
                    server: server.0,
                    number,
                    reply,
                },
            );
        }
    }

    fn servers(&self) -> Vec<ServerStatus> {
        let hub = self.agents.hub();
        let Some(joined) = hub.agents.get(&self.number) else {
            return Vec::new();
        };
        joined
            .servers
            .iter()
            .map(|s| {
                let (game, server) = (GameId(s.game), ServerId(s.server));
                let stopping = s.stopping || self.stopping.contains(&(game, server));
                ServerStatus {
                    game,
                    place: PlaceId(s.place),
                    server,
                    address: ServerAddress(s.address.clone()),
                    state: if stopping {
                        ServerState::Stopping
                    } else {
                        ServerState::Running
                    },
                }
            })
            .collect()
    }

    fn report_to(&mut self, sink: ReportSink) {
        self.sink = Some(sink);
    }

    fn watch(&mut self) {
        let mut reports = {
            let mut hub = self.agents.hub();
            match hub.agents.get_mut(&self.number) {
                Some(joined) => std::mem::take(&mut joined.exits),
                None => Vec::new(),
            }
        };
        for report in &reports {
            self.stopping
                .retain(|&(game, server)| (game, server) != (report.game, report.server));
        }
        if let Some(sink) = &mut self.sink {
            reports.iter().for_each(sink);
        }
        self.unpolled.append(&mut reports);
    }

    fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable> {
        let gone = {
            let mut hub = self.agents.hub();
            match hub.agents.get_mut(&self.number) {
                Some(joined) => self.quiet(joined),
                None => true,
            }
        };
        if gone {
            return Err(Unreachable);
        }
        self.watch();
        Ok(std::mem::take(&mut self.unpolled))
    }
}

impl Drop for AgentLauncher {
    /// A launcher the coordinator lets go of is an agent it no longer knows: the
    /// agent hears so at its next request, and stops its servers.
    fn drop(&mut self) {
        let mut hub = self.agents.hub();
        hub.agents.remove(&self.number);
        let number = self.number;
        hub.tokens.retain(|_, agent| *agent != number);
    }
}
