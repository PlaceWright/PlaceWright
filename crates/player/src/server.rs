//! A game server: one place in its own runtime, and the clients connected to it.
//!
//! It shares nothing with a client. It is handed a tree and a listener, and from
//! then on everything it tells a client, and everything a client tells it, is a
//! message on a connection. Nothing here must be reachable from a client, so that a
//! game server can run in a thread of its own or in another process.

use placewright_core::DataModel;
use placewright_replication::{close, ClientView, Replicator, ToClient, ToServer};
use placewright_roles::{NoticeSink, ServerNotice, UserId};
use placewright_script::{Outcome, OutputSink, Runtime, User, DEFAULT_SCRIPT_TIMEOUT};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;
use placewright_ticket::{Refusal, TicketGate};
use placewright_transport::{Channel, Connection, Listener, MessageConnection};
use std::cell::RefCell;
use std::rc::Rc;

use crate::pace::Pace;
use crate::simulation;

/// One connected client.
struct Remote {
    connection: Box<dyn Connection>,
    view: ClientView,
    /// The user its ticket admitted, once it has joined.
    user: Option<UserId>,
}

/// Who a game server lets in, and where it says who has left.
pub struct Door {
    /// Checks the ticket of each join.
    pub gate: TicketGate,
    /// The coordinator, as far as the server reaches it.
    pub notices: NoticeSink,
}

/// The code a connection is closed with for each refusal of a ticket.
fn close_code(refusal: Refusal) -> u32 {
    match refusal {
        Refusal::Missing => close::TICKET_MISSING,
        Refusal::Malformed => close::TICKET_MALFORMED,
        Refusal::Altered => close::TICKET_ALTERED,
        Refusal::Expired => close::TICKET_EXPIRED,
        Refusal::Elsewhere => close::TICKET_ELSEWHERE,
        Refusal::Used => close::TICKET_USED,
    }
}

pub struct GameServer {
    runtime: Runtime,
    listener: Box<dyn Listener>,
    door: Door,
    clients: Vec<Remote>,
    replicator: Replicator,
    pace: Pace,
}

fn warn(text: &str) {
    eprintln!("warning: game server: {text}");
}

impl GameServer {
    /// Starts a game server on a loaded place: its own runtime, its own physics,
    /// and the place's scripts. `clock` is the machine's clock in seconds, for the
    /// script timeout. Clients are accepted from `listener` each time it is pumped,
    /// and let in through `door`.
    pub fn start(
        mut model: DataModel,
        listener: Box<dyn Listener>,
        door: Door,
        sink: impl OutputSink + 'static,
        clock: impl Fn() -> f64 + 'static,
    ) -> Result<GameServer, String> {
        // The default scripts are in the place's starter containers, where a
        // developer finds them. They never run here and are never sent: each client
        // has its own copy.
        defaults::install(&mut model, Wanted::ALL).map_err(|error| error.to_string())?;
        let mut replicator = Replicator::attach(&mut model);
        replicator.set_skip(defaults::is_default);
        replicator.set_other_coder(placewright_classdata::wire::encode_other);
        let runtime =
            Runtime::new(Rc::new(RefCell::new(model)), sink).map_err(|error| error.to_string())?;
        runtime.set_clock(clock);
        runtime.set_script_timeout(DEFAULT_SCRIPT_TIMEOUT);
        // A player's character is moved by that player's client. The server moves
        // the characters nobody else does.
        simulation::attach(&runtime, |model, character| {
            simulation::player_of(model, character).is_none()
        });
        runtime.start_scripts();
        Ok(GameServer {
            runtime,
            listener,
            door,
            clients: Vec::new(),
            replicator,
            pace: Pace::default(),
        })
    }

    /// The server's runtime.
    #[cfg(test)]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Runs a chunk of source on the server.
    pub fn run_source(&self, chunk_name: &str, source: &str) -> Outcome {
        self.runtime.run_source(chunk_name, source)
    }

    /// One turn of the server at the clock's reading `now`, in seconds: takes what
    /// the clients sent, runs the steps that are due, and tells each client what
    /// changed.
    pub fn pump(&mut self, now: f64) {
        let steps = self.pace.steps_due(now);
        self.pump_steps(steps);
    }

    /// How long, in seconds, until the next step is due.
    pub fn until_next_step(&self) -> f64 {
        self.pace.until_next()
    }

    /// As [`pump`](Self::pump), with the number of steps given.
    pub fn pump_steps(&mut self, steps: u32) {
        self.receive();
        for _ in 0..steps {
            self.runtime.step(Pace::step_length());
        }
        self.send();
    }

    /// Accepts new connections and takes every message that has arrived.
    pub fn receive(&mut self) {
        while let Some(connection) = self.listener.accept() {
            self.clients.push(Remote {
                connection,
                view: ClientView::new(),
                user: None,
            });
        }
        let mut index = 0;
        while index < self.clients.len() {
            while let Some(message) = self.clients[index]
                .connection
                .recv_message::<ToServer>(Channel::Reliable)
            {
                match message {
                    Ok(message) => self.handle(index, message),
                    Err(error) => warn(&format!("a message was dropped: {error}")),
                }
            }
            if self.clients[index].connection.is_closed() {
                let gone = self.clients.remove(index);
                if let Some(player) = gone.view.player() {
                    self.runtime.remove_player(player);
                }
                if let Some(user) = gone.user {
                    (self.door.notices)(&ServerNotice::Left {
                        game: self.door.gate.game(),
                        server: self.door.gate.server(),
                        user,
                    });
                }
            } else {
                index += 1;
            }
        }
    }

    fn handle(&mut self, index: usize, message: ToServer) {
        match message {
            ToServer::Join { ticket } => {
                if self.clients[index].view.player().is_some() {
                    return;
                }
                // Who is joining is what the ticket says, and nothing the client says.
                let seat = match self.door.gate.admit(&ticket) {
                    Ok(seat) => seat,
                    Err(refusal) => {
                        let reason = refusal.to_string();
                        let connection = &mut self.clients[index].connection;
                        connection.close(close_code(refusal), &reason);
                        return;
                    }
                };
                let user = User {
                    name: seat.name,
                    display_name: seat.display_name,
                    user_id: seat.user.0,
                };
                let joined = self
                    .runtime
                    .add_player(&user)
                    .map_err(|error| error.to_string())
                    .and_then(|player| {
                        // The player's settings, and the starter scripts into its
                        // `PlayerScripts` and its characters.
                        starter::attach(self.runtime.model(), player)
                            .map_err(|error| error.to_string())?;
                        Ok(player)
                    });
                match joined {
                    Ok(player) => {
                        self.clients[index].view.set_player(player);
                        self.clients[index].user = Some(seat.user);
                        // Everything the client is told of the tree, the new player
                        // and its character included, and then which player is the
                        // client's. The others hear of the new player now too.
                        self.send();
                        let player = self.replicator.name(player);
                        self.send_to(index, &ToClient::LocalPlayer { player });
                    }
                    Err(error) => {
                        warn(&format!("a player could not join: {error}"));
                        let connection = &mut self.clients[index].connection;
                        connection.close(close::JOIN_FAILED, "the join failed");
                    }
                }
            }
            ToServer::Moved { part, cframe } => {
                if let Some(part) = self.replicator.instance(part) {
                    let mut model = self.runtime.model().borrow_mut();
                    self.clients[index]
                        .view
                        .accept_move(&mut model, part, cframe);
                }
            }
            ToServer::HumanoidState { humanoid, state } => {
                if let Some(humanoid) = self.replicator.instance(humanoid) {
                    let mut model = self.runtime.model().borrow_mut();
                    self.clients[index]
                        .view
                        .accept_state(&mut model, humanoid, state);
                }
            }
        }
    }

    fn send_to(&mut self, index: usize, message: &ToClient) {
        let connection = &mut self.clients[index].connection;
        if let Err(error) = connection.send_message(Channel::Reliable, message) {
            if !connection.is_closed() {
                warn(&format!("a message could not be sent: {error}"));
            }
        }
    }

    /// Tells each client that has joined what changed since it was last told, and
    /// one that has been told nothing everything.
    pub fn send(&mut self) {
        {
            let mut model = self.runtime.model().borrow_mut();
            let views = self.clients.iter_mut().map(|client| &mut client.view);
            self.replicator.gather(&mut model, views);
        }
        for index in 0..self.clients.len() {
            if self.clients[index].view.player().is_none() {
                continue;
            }
            let changes = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .changes(&model, &mut self.clients[index].view)
            };
            for message in ToClient::batches(changes) {
                self.send_to(index, &message);
            }
        }
    }
}
