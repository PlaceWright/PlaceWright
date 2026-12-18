//! A game server: one place in its own runtime, and the clients connected to it.
//!
//! It shares nothing with a client. It is handed a tree and a listener, and from
//! then on everything it tells a client, and everything a client tells it, is a
//! message on a connection. Nothing here must be reachable from a client, so that a
//! game server can run in a thread of its own or in another process.

use placewright_core::DataModel;
use placewright_replication::{ClientView, Replicator, ToClient, ToServer};
use placewright_script::{Outcome, OutputSink, Runtime, User, DEFAULT_SCRIPT_TIMEOUT};
use placewright_transport::{Channel, Connection, Listener, MessageConnection};
use std::cell::RefCell;
use std::rc::Rc;

use crate::pace::Pace;
use crate::simulation;

/// One connected client.
struct Remote {
    connection: Box<dyn Connection>,
    view: ClientView,
}

pub struct GameServer {
    runtime: Runtime,
    listener: Box<dyn Listener>,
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
    /// script timeout. Clients are accepted from `listener` each time it is pumped.
    pub fn start(
        model: DataModel,
        listener: Box<dyn Listener>,
        sink: impl OutputSink + 'static,
        clock: impl Fn() -> f64 + 'static,
    ) -> Result<GameServer, String> {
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
            clients: Vec::new(),
            replicator: Replicator::new(),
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
            } else {
                index += 1;
            }
        }
    }

    fn handle(&mut self, index: usize, message: ToServer) {
        match message {
            ToServer::Join {
                name,
                display_name,
                user_id,
            } => {
                if self.clients[index].view.player().is_some() {
                    return;
                }
                let user = User {
                    name,
                    display_name,
                    user_id,
                };
                match self.runtime.add_player(&user) {
                    Ok(player) => {
                        self.clients[index].view.set_player(player);
                        // The whole replicated tree, the new player and its
                        // character included, and then which player is the client's.
                        self.send_changes(index);
                        let player = self.replicator.name(player);
                        self.send_to(index, &ToClient::LocalPlayer { player });
                    }
                    Err(error) => {
                        warn(&format!("a player could not join: {error}"));
                        self.clients[index].connection.close(1, "the join failed");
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

    fn send_changes(&mut self, index: usize) {
        let changes = {
            let model = self.runtime.model().borrow();
            self.replicator
                .changes(&model, &mut self.clients[index].view)
        };
        for message in ToClient::batches(changes) {
            self.send_to(index, &message);
        }
    }

    /// Tells each client that has joined what changed since it was last told.
    pub fn send(&mut self) {
        for index in 0..self.clients.len() {
            if self.clients[index].view.player().is_some() {
                self.send_changes(index);
            }
        }
    }
}
