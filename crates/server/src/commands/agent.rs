//! The `agent` command's loop: an agent on a host machine that has joined a
//! coordinator, starts and stops game servers when told, and tells the coordinator
//! what they do. Its startup in `run.rs` hands it the launcher its servers run under.
//!
//! The main thread holds the launcher, which may take a while to start a server.
//! The coordinator is reached on two threads of their own, so that it keeps hearing
//! from the agent meanwhile: one asks for orders, waiting on the coordinator, which
//! is also how the coordinator knows the agent is there; one tells it the news.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use placewright_http::agent::{
    self, AgentClient, AgentError, AgentSecret, AgentServer, Do, Event, News, Order,
};
use placewright_login::servers;
use placewright_roles::{
    hex, Exit, GameId, LaunchError, Launcher, PlaceId, ServerId, ServerNotice, ServerReport,
    ServerSpec, ServerState, TicketKey,
};
use placewright_server::lock;

use crate::commands::stop::Stop;

/// How long the agent waits before it asks again after the coordinator could not be
/// reached.
const RETRY_AFTER: Duration = Duration::from_secs(1);

/// What the agent says it can host.
pub struct Capacity {
    pub max_servers: usize,
    pub ports: Option<String>,
    pub host: Option<String>,
}

/// What the thread that asks for orders hands the main thread.
enum Heard {
    /// The agent has joined, as this number.
    Joined(u64),
    Order(Order),
    /// The coordinator no longer knows the agent, or has not been reached within the
    /// time limit, and has forgotten its servers.
    Lost(String),
    /// The coordinator refused the agent: there is no use asking again.
    Refused(String),
}

/// The token of the agent's stay with the coordinator, while it has one.
type Session = Arc<Mutex<Option<String>>>;

/// Joins the coordinator and serves it until asked to stop, or refused.
pub fn serve(
    mut launcher: Box<dyn Launcher>,
    notices: mpsc::Receiver<ServerNotice>,
    client: AgentClient,
    secret: AgentSecret,
    capacity: Capacity,
    stop: &Stop,
) -> Result<(), String> {
    eprintln!(
        "placewright-server: agent for the coordinator at {}, up to {} game servers",
        client.url(),
        capacity.max_servers
    );
    crate::commands::start::joining(&client.url());
    let session = Session::default();
    let quit = Arc::new(AtomicBool::new(false));
    let (hear, heard) = mpsc::channel();
    {
        let (client, session, quit) = (client.clone(), Arc::clone(&session), Arc::clone(&quit));
        std::thread::Builder::new()
            .name("agent orders".to_owned())
            .spawn(move || ask_for_orders(&client, &secret, &capacity, &session, &quit, &hear))
            .map_err(|error| format!("cannot start the agent's thread: {error}"))?;
    }
    let (tell, told) = mpsc::channel::<(Vec<AgentServer>, Vec<Event>)>();
    let teller = {
        let (client, session) = (client.clone(), Arc::clone(&session));
        std::thread::Builder::new()
            .name("agent news".to_owned())
            .spawn(move || tell_news(&client, &session, &told))
            .map_err(|error| format!("cannot start the agent's thread: {error}"))?
    };

    let exits = Rc::new(RefCell::new(Vec::new()));
    {
        let exits = Rc::clone(&exits);
        launcher.report_to(Box::new(move |report: &ServerReport| {
            exits.borrow_mut().push(report.clone());
        }));
    }
    let mut events = Vec::new();
    let mut told_servers = None;
    let mut refused = None;
    while !stop.asked() {
        match heard.recv_timeout(Duration::from_millis(20)) {
            Ok(Heard::Joined(number)) => {
                eprintln!("placewright-server: joined the coordinator as agent {number}");
                // It is told every server anew.
                told_servers = None;
            }
            Ok(Heard::Order(order)) => {
                if let Some(event) = carry_out(&mut *launcher, order.order) {
                    events.push(event);
                }
            }
            Ok(Heard::Lost(why)) => {
                let running = launcher.servers();
                eprintln!(
                    "placewright-server: {why}; its {} game servers are stopped, and the \
                     agent joins again",
                    running.len()
                );
                for server in running {
                    let _ = launcher.stop(server.game, server.server);
                }
            }
            Ok(Heard::Refused(why)) => {
                refused = Some(why);
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                refused = Some("the agent's thread has ended".to_owned());
                break;
            }
        }
        launcher.watch();
        events.extend(exits.borrow_mut().drain(..).map(Event::exited));
        while let Ok(notice) = notices.try_recv() {
            match notice {
                ServerNotice::Left { game, server, user } => {
                    eprintln!(
                        "placewright-server: user {} left game server {server}",
                        user.0
                    );
                    events.push(Event::Left {
                        game: game.0,
                        server: server.0,
                        user: user.0,
                    });
                }
                ServerNotice::Asked {
                    game,
                    server,
                    number,
                    ask,
                } => events.push(Event::Asked {
                    game: game.0,
                    server: server.0,
                    number,
                    ask: servers::ask_word(&ask),
                }),
                other => eprintln!("warning: the agent does not know {other:?}"),
            }
        }
        let servers = listed(&*launcher);
        if !events.is_empty() || told_servers.as_ref() != Some(&servers) {
            let _ = tell.send((servers.clone(), std::mem::take(&mut events)));
            told_servers = Some(servers);
        }
    }
    quit.store(true, Ordering::Relaxed);
    // Every server is asked to stop and waited for; the coordinator is told.
    let running = launcher.servers();
    if !running.is_empty() {
        eprintln!(
            "placewright-server: stopping {} game servers",
            running.len()
        );
    }
    drop(launcher);
    events.extend(exits.borrow_mut().drain(..).map(Event::exited));
    events.extend(running.iter().map(|status| {
        Event::exited(ServerReport {
            game: status.game,
            server: status.server,
            exit: Exit::Stopped,
        })
    }));
    let _ = tell.send((Vec::new(), events));
    drop(tell);
    let _ = teller.join();
    match refused {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Does what the coordinator ordered; a start is answered with an event.
fn carry_out(launcher: &mut dyn Launcher, order: Do) -> Option<Event> {
    match order {
        Do::Start {
            game,
            place,
            server,
            ticket_key,
            max_players,
            job,
            private_server,
        } => {
            let Some(key) = hex::decode_array(&ticket_key) else {
                return Some(Event::NotStarted {
                    server,
                    full: false,
                    why: "the ticket key is not 64 hex digits".to_owned(),
                });
            };
            let spec = ServerSpec {
                game: GameId(game),
                place: PlaceId(place),
                server: ServerId(server),
                ticket_key: TicketKey(key),
                max_players,
                job,
                private_server,
            };
            Some(match launcher.start(&spec) {
                Ok(address) => Event::Started {
                    server,
                    address: address.0,
                },
                Err(LaunchError::Full) => Event::NotStarted {
                    server,
                    full: true,
                    why: LaunchError::Full.to_string(),
                },
                Err(error) => {
                    eprintln!("placewright-server: game server {server} did not start: {error}");
                    Event::NotStarted {
                        server,
                        full: false,
                        why: error.to_string(),
                    }
                }
            })
        }
        Do::Tell {
            game,
            server,
            number,
            reply,
        } => {
            match servers::read_reply(&reply) {
                Some(reply) => launcher.tell(GameId(game), ServerId(server), number, &reply),
                None => eprintln!("warning: an answer of the coordinator does not read"),
            }
            None
        }
        Do::Stop { game, server } => {
            // One already gone is reported as gone.
            let _ = launcher.stop(GameId(game), ServerId(server));
            None
        }
    }
}

fn listed(launcher: &dyn Launcher) -> Vec<AgentServer> {
    launcher
        .servers()
        .into_iter()
        .map(|status| AgentServer {
            game: status.game.0,
            place: status.place.0,
            server: status.server.0,
            address: status.address.0,
            stopping: status.state == ServerState::Stopping,
        })
        .collect()
}

/// Joins, then asks for orders over and over, until the main thread quits. The
/// coordinator holds each ask a moment, so the agent is heard from every few seconds.
fn ask_for_orders(
    client: &AgentClient,
    secret: &AgentSecret,
    capacity: &Capacity,
    session: &Session,
    quit: &AtomicBool,
    hear: &mpsc::Sender<Heard>,
) {
    let limit = Duration::from_millis(agent::TIME_LIMIT_MS);
    let mut last_heard = Instant::now();
    let mut taken = 0;
    // Whether the agent has been told it is lost since it last reached the
    // coordinator, and whether it has been warned it cannot reach it.
    let mut lost = true;
    let mut warned = false;
    while !quit.load(Ordering::Relaxed) {
        let token = lock(session).clone();
        let failed = match token {
            None => {
                match client.join(
                    secret,
                    placewright_roles::build::id(),
                    capacity.max_servers,
                    capacity.ports.clone(),
                    capacity.host.clone(),
                ) {
                    Ok(joined) => {
                        *lock(session) = Some(joined.token);
                        taken = 0;
                        (last_heard, lost, warned) = (Instant::now(), false, false);
                        let _ = hear.send(Heard::Joined(joined.agent));
                        None
                    }
                    Err(AgentError::Refused(why)) => {
                        let _ = hear.send(Heard::Refused(AgentError::Refused(why).to_string()));
                        return;
                    }
                    Err(error) => Some(error),
                }
            }
            Some(token) => match client.orders(&token, taken) {
                Ok(orders) => {
                    (last_heard, warned) = (Instant::now(), false);
                    for order in orders {
                        if order.number > taken {
                            taken = order.number;
                            let _ = hear.send(Heard::Order(order));
                        }
                    }
                    None
                }
                Err(AgentError::Forgotten | AgentError::Refused(_)) => {
                    *lock(session) = None;
                    if !lost {
                        lost = true;
                        let _ = hear.send(Heard::Lost(AgentError::Forgotten.to_string()));
                    }
                    None
                }
                Err(error) => Some(error),
            },
        };
        let Some(error) = failed else {
            continue;
        };
        if !warned {
            warned = true;
            eprintln!("warning: {error}; the agent tries again every second");
        }
        if !lost && last_heard.elapsed() > limit {
            // The coordinator has forgotten this agent's servers by now.
            lost = true;
            *lock(session) = None;
            let _ = hear.send(Heard::Lost(format!(
                "the coordinator has not been reached in {} seconds",
                limit.as_secs()
            )));
        }
        std::thread::sleep(RETRY_AFTER);
    }
}

/// Tells the coordinator each piece of news from the main thread, keeping what could
/// not be told for the next try, until the main thread lets go.
fn tell_news(
    client: &AgentClient,
    session: &Session,
    told: &mpsc::Receiver<(Vec<AgentServer>, Vec<Event>)>,
) {
    let mut servers = Vec::new();
    let mut events = Vec::new();
    let mut untold = false;
    let mut open = true;
    while open || untold {
        let wait = if untold { RETRY_AFTER / 2 } else { RETRY_AFTER };
        match told.recv_timeout(wait) {
            Ok((now, more)) => {
                (servers, untold) = (now, true);
                events.extend(more);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => open = false,
        }
        // Everything waiting is told at once.
        while let Ok((now, more)) = told.try_recv() {
            servers = now;
            events.extend(more);
        }
        if !untold {
            continue;
        }
        let Some(token) = lock(session).clone() else {
            if !open {
                return;
            }
            continue;
        };
        let news = News {
            token,
            servers: servers.clone(),
            events: events.clone(),
        };
        match client.tell(&news) {
            Ok(()) | Err(AgentError::Forgotten | AgentError::Refused(_)) => {
                events.clear();
                untold = false;
            }
            // Tried again in a moment; once the main thread has let go, only once.
            Err(_) if !open => return,
            Err(_) => {}
        }
    }
}
