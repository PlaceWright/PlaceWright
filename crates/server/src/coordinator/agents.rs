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
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use placewright_http::agent::{
    self, AgentJoin, AgentJoined, AgentSecret, AgentServer, Challenge, Do, Event, News, Order,
    Orders, OrdersAsk,
};
use placewright_login::servers;
use placewright_roles::{
    GameId, LaunchError, Launcher, PlaceId, ReportSink, ServerAddress, ServerId, ServerNotice,
    ServerReply, ServerReport, ServerSpec, ServerState, ServerStatus, Unreachable, UserId,
};
use tokio::sync::Notify;

use crate::lock;

/// How long a challenge may be answered.
const CHALLENGE_LIFE: Duration = Duration::from_secs(30);
/// The most challenges outstanding; the oldest is dropped for a new one.
const MOST_CHALLENGES: usize = 256;
/// How long the coordinator waits for an agent to say a server it was told to start
/// has started: the agent waits 60 seconds for the server, and the word takes a
/// moment to come.
const START_WAIT: Duration = Duration::from_secs(75);

/// One agent that has joined.
struct Joined {
    /// The most game servers it runs at once.
    max_servers: usize,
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
}

#[derive(Default)]
struct Hub {
    challenges: Vec<(Vec<u8>, Instant)>,
    agents: HashMap<u64, Joined>,
    tokens: HashMap<String, u64>,
    last_agent: u64,
    /// Agents that have joined and not yet been taken by the coordinator's thread.
    new: Vec<u64>,
}

/// The agents of one coordinator, shared by the API's thread and the coordinator's.
pub struct Agents {
    secret: AgentSecret,
    hub: Mutex<Hub>,
    /// Told whenever an agent's word arrives, for a start waiting on it.
    heard: Condvar,
    notices: Mutex<mpsc::Sender<ServerNotice>>,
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
            limit,
        })
    }

    fn hub(&self) -> MutexGuard<'_, Hub> {
        lock(&self.hub)
    }

    /// Each agent that has joined since the last call, as a launcher for the
    /// coordinator.
    pub fn joined(self: &Arc<Self>) -> Vec<Box<dyn Launcher>> {
        let new = std::mem::take(&mut self.hub().new);
        new.into_iter()
            .map(|number| {
                Box::new(AgentLauncher {
                    agents: Arc::clone(self),
                    number,
                    sink: None,
                    unpolled: Vec::new(),
                    stopping: Vec::new(),
                }) as Box<dyn Launcher>
            })
            .collect()
    }

    /// Forgets every agent, as a coordinator does that is stopping: each is told so
    /// at once, at its next request or the one it is waiting on, and stops its
    /// servers.
    pub fn forget_all(&self) {
        let mut hub = self.hub();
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

async fn challenge(State(agents): State<Arc<Agents>>) -> Response {
    let Ok(challenge) = agent::new_challenge() else {
        return words(StatusCode::INTERNAL_SERVER_ERROR, "no randomness");
    };
    let mut hub = agents.hub();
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

async fn join(State(agents): State<Arc<Agents>>, body: Bytes) -> Response {
    let join: AgentJoin = match serde_json::from_slice(&body) {
        Ok(join) => join,
        Err(error) => return unreadable(&error),
    };
    let mut hub = agents.hub();
    // A challenge is good once, and only while it is fresh.
    let challenge = agent::from_hex(&join.challenge).unwrap_or_default();
    let now = Instant::now();
    let given = hub
        .challenges
        .iter()
        .position(|(bytes, at)| *bytes == challenge && now.duration_since(*at) < CHALLENGE_LIFE);
    let Some(given) = given else {
        eprintln!(
            "placewright-server: an agent was refused: its challenge was not given or has expired"
        );
        return words(
            StatusCode::FORBIDDEN,
            "the challenge was not given or has expired",
        );
    };
    hub.challenges.remove(given);
    let proof = agent::from_hex(&join.proof).unwrap_or_default();
    if !agents.secret.proves(&challenge, &proof) {
        eprintln!("placewright-server: an agent was refused: it does not hold the agents' secret");
        return words(
            StatusCode::FORBIDDEN,
            "it does not hold this coordinator's agents' secret",
        );
    }
    let build = placewright_roles::build::id();
    if join.build != build {
        eprintln!(
            "placewright-server: an agent of build {} was refused: this is build {build}",
            join.build
        );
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
            last_heard: now,
            gone: false,
            orders: Vec::new(),
            last_order: 0,
            wake: Arc::new(Notify::new()),
            servers: Vec::new(),
            started: HashMap::new(),
            exits: Vec::new(),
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

async fn news(State(agents): State<Arc<Agents>>, body: Bytes) -> Response {
    let news: News = match serde_json::from_slice(&body) {
        Ok(news) => news,
        Err(error) => return unreadable(&error),
    };
    let mut told = Vec::new();
    {
        let mut hub = agents.hub();
        let Some((number, joined)) = heard_from(&mut hub, &news.token) else {
            return forgotten();
        };
        joined.servers = news.servers;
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
                    None => eprintln!(
                        "warning: what game server {server} on agent {number} asks does not read"
                    ),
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
    let notices = lock(&agents.notices);
    for notice in told {
        // A coordinator that is gone has nobody left to tell.
        let _ = notices.send(notice);
    }
    StatusCode::NO_CONTENT.into_response()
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
}

impl AgentLauncher {
    /// Gives the agent an order, and wakes its ask for orders.
    fn order(joined: &mut Joined, order: Do) {
        joined.last_order += 1;
        joined.orders.push(Order {
            number: joined.last_order,
            order,
        });
        joined.wake.notify_one();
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
        let mut hub = self.agents.hub();
        {
            let Some(joined) = hub.agents.get_mut(&self.number) else {
                return Err(LaunchError::Unreachable);
            };
            if self.quiet(joined) {
                return Err(LaunchError::Unreachable);
            }
            if joined.servers.len() >= joined.max_servers {
                return Err(LaunchError::Full);
            }
            AgentLauncher::order(
                joined,
                Do::Start {
                    game: spec.game.0,
                    place: spec.place.0,
                    server,
                    ticket_key: agent::hex(&spec.ticket_key.0),
                    max_players: spec.max_players,
                    job: spec.job.clone(),
                    private_server: spec.private_server.clone(),
                },
            );
        }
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
                AgentLauncher::order(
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
            AgentLauncher::order(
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
            AgentLauncher::order(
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
