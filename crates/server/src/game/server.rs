//! A game server: one place in its own runtime, and the clients connected to it.
//!
//! It shares nothing with a client. It is handed a tree and a listener, and from
//! then on everything it tells a client, and everything a client tells it, is a
//! message on a connection. Nothing here must be reachable from a client, so that a
//! game server can run in a thread of its own or in another process.

use placewright_character::Follower;
use placewright_core::{DataModel, InstanceId};
use placewright_replication::{
    close, ClientView, MovementLimits, Replicator, ToClient, ToServer, Verdict,
};
use placewright_roles::{build, NoticeSink, ServerNotice, UserId};
use placewright_script::{
    Outcome, OutputSink, Request, Runtime, Stores, TrackMirror, User, DEFAULT_SCRIPT_TIMEOUT,
};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;
use placewright_ticket::{Refusal, TicketGate};
use placewright_transport::{Channel, Connection, Listener, MessageConnection};
use std::cell::RefCell;
use std::rc::Rc;

use crate::pace::Pace;
use crate::simulation::{self, animations::AnimationFeed, tracks};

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
    /// The players' characters, which their clients move: the signals of their
    /// `Humanoid`s fire here from what the clients say.
    followers: Follower,
    /// How far a client may say its character went.
    limits: MovementLimits,
    /// What brings the game's own animations.
    animations: AnimationFeed,
}

/// What a client is told when its server stops.
pub const SHUT_DOWN_REASON: &str =
    "the game has ended: its server shut down, or the player hosting it left";

/// What a client is told when its user joins the same server again from elsewhere.
pub const JOINED_ELSEWHERE_REASON: &str =
    "You joined this game again from another window or device, so this one was \
     disconnected. Join again here to play from this one instead.";

impl Drop for GameServer {
    /// A server that stops tells each client why as it closes the connection.
    fn drop(&mut self) {
        for client in &mut self.clients {
            if !client.connection.is_closed() {
                client.connection.close(close::SHUT_DOWN, SHUT_DOWN_REASON);
            }
        }
    }
}

fn warn(text: &str) {
    eprintln!("warning: game server: {text}");
}

impl GameServer {
    /// Starts a game server on a loaded place: its own runtime, its own physics,
    /// and the place's scripts. `clock` is the machine's clock in seconds, for the
    /// script timeout. Clients are accepted from `listener` each time it is pumped,
    /// and let in through `door`. `stores` are the server's own handles on the
    /// game's data store, memory store and messaging, which its scripts reach
    /// through the store services and each step polls; dropping the server closes
    /// them.
    pub fn start(
        model: DataModel,
        listener: Box<dyn Listener>,
        door: Door,
        stores: Stores,
        sink: impl OutputSink + 'static,
        clock: impl Fn() -> f64 + 'static,
    ) -> Result<GameServer, String> {
        Self::start_prepared(model, listener, door, stores, sink, clock, |_| {})
    }

    /// As [`start`](Self::start), with `prepare` called on the runtime before the
    /// place's scripts start: a host gives it the time of day there.
    pub fn start_prepared(
        mut model: DataModel,
        listener: Box<dyn Listener>,
        door: Door,
        stores: Stores,
        sink: impl OutputSink + 'static,
        clock: impl Fn() -> f64 + 'static,
        prepare: impl FnOnce(&Runtime),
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
        runtime.set_stores(stores);
        // A player's character is moved by that player's client. The server moves
        // the characters nobody else does.
        simulation::attach(&runtime, |model, character| {
            simulation::player_of(model, character).is_none()
        });
        runtime.feed_animations();
        prepare(&runtime);
        runtime.start_scripts();
        Ok(GameServer {
            runtime,
            listener,
            door,
            clients: Vec::new(),
            replicator,
            pace: Pace::default(),
            followers: Follower::new(),
            limits: MovementLimits::default(),
            animations: AnimationFeed::default(),
        })
    }

    /// The server's runtime.
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Gives the server the pack the game's own animations come from. The host does it
    /// as it starts the server; what the place's scripts named by then has waited for
    /// it. A server given nothing has the engine's own alone.
    pub fn set_animations(&mut self, animations: AnimationFeed) {
        self.animations = animations;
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
        self.animations.run(&self.runtime, self.runtime.time());
        for _ in 0..steps {
            simulation::step(&self.runtime, &|_| true);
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
            for channel in [Channel::Reliable, Channel::Unreliable] {
                while let Some(message) = self.clients[index]
                    .connection
                    .recv_message::<ToServer>(channel)
                {
                    match message {
                        Ok(message) => self.handle(index, message),
                        // Before it has joined, a client's first word is its join, which
                        // a client of this build always sends readably: one that cannot
                        // be read is from another build.
                        Err(_)
                            if channel == Channel::Reliable
                                && self.clients[index].user.is_none() =>
                        {
                            let reason = build::unreadable_build(build::id());
                            let connection = &mut self.clients[index].connection;
                            connection.close(close::BUILD_MISMATCH, &reason);
                        }
                        Err(error) => warn(&format!("a message was dropped: {error}")),
                    }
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
            ToServer::Join { build_id, ticket } => {
                if self.clients[index].view.player().is_some() {
                    return;
                }
                if build_id != build::id() {
                    let reason = build::wrong_build(&build_id, build::id());
                    let connection = &mut self.clients[index].connection;
                    connection.close(close::BUILD_MISMATCH, &reason);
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
                // A user is in a server once. One who joins again, as from a second
                // window, takes the place of the connection that was here: that one is
                // told why and its player goes, and since the user still has the seat,
                // the coordinator is not told of a leave.
                for other in 0..self.clients.len() {
                    if other == index || self.clients[other].user != Some(seat.user) {
                        continue;
                    }
                    let replaced = &mut self.clients[other];
                    replaced.user = None;
                    replaced
                        .connection
                        .close(close::JOINED_ELSEWHERE, JOINED_ELSEWHERE_REASON);
                    if let Some(player) = replaced.view.player() {
                        self.runtime.remove_player(player);
                    }
                }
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
                        eprintln!("game server: user {} joined", seat.user);
                        self.clients[index].view.set_player(player);
                        self.clients[index].user = Some(seat.user);
                        // Everything the client is told of the tree, the new player
                        // and its character included, and then which player is the
                        // client's. The others hear of the new player now too.
                        self.send();
                        let player = self.replicator.name(player);
                        let job = {
                            let model = self.runtime.model().borrow();
                            let job = model.read(model.root()).text("JobId");
                            job.map(|job| job.to_string()).unwrap_or_default()
                        };
                        self.send_to(index, &ToClient::LocalPlayer { player, job });
                    }
                    Err(error) => {
                        warn(&format!("a player could not join: {error}"));
                        let connection = &mut self.clients[index].connection;
                        connection.close(close::JOIN_FAILED, "the join failed");
                    }
                }
            }
            ToServer::Moved(movement) => {
                let Some(part) = self.replicator.instance(movement.root) else {
                    return;
                };
                let now = self.runtime.time();
                let mut model = self.runtime.model().borrow_mut();
                let verdict = self.clients[index].view.accept_movement(
                    &mut model,
                    part,
                    &movement,
                    &self.limits,
                    now,
                );
                // A refused movement is answered with a correction when the client
                // is next told.
                if let Verdict::Taken(Some(humanoid)) = verdict {
                    self.followers
                        .moved(&mut model, humanoid, movement.velocity);
                }
            }
            ToServer::Humanoid {
                humanoid,
                states,
                floor_material,
                jump,
            } => {
                let Some(humanoid) = self.replicator.instance(humanoid) else {
                    return;
                };
                let mut model = self.runtime.model().borrow_mut();
                let view = &mut self.clients[index].view;
                if view.accept_humanoid(&mut model, humanoid, floor_material, jump) {
                    let entered = view.accept_states(&mut model, humanoid, &states);
                    for (old, new) in &entered {
                        self.followers.entered(&mut model, humanoid, *old, *new);
                    }
                    let entered: Vec<_> = entered.into_iter().map(|(_, new)| new).collect();
                    self.replicator.states_entered(humanoid, &entered);
                }
            }
            ToServer::Ask {
                what,
                about,
                numbers,
            } => {
                // About an instance that is gone, it asks for nothing.
                let about = about.map(|about| self.replicator.instance(about));
                let player = self.clients[index].view.player();
                if about != Some(None) {
                    let request = Request::from_parts(what, about.flatten(), numbers);
                    if let Some((player, request)) = player.zip(request) {
                        self.runtime.answer(player, request);
                    }
                }
            }
            ToServer::Animation { animator, tracks } => {
                let Some(animator) = self.replicator.instance(animator) else {
                    return;
                };
                let owned = {
                    let model = self.runtime.model().borrow();
                    self.clients[index].view.owns_animator(&model, animator)
                };
                if owned {
                    let tracks: Vec<TrackMirror> = tracks.iter().map(tracks::mirror).collect();
                    self.runtime.mirror_tracks(animator, &tracks);
                }
            }
        }
    }

    fn send_to(&mut self, index: usize, message: &ToClient) {
        let connection = &mut self.clients[index].connection;
        let sent = match message.channel() {
            Channel::Unreliable => connection.send_datagram_message(message).map(drop),
            channel => connection.send_message(channel, message),
        };
        if let Err(error) = sent {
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
        // What plays on each character, as this side plays it, for the clients that do
        // not play it themselves.
        for animator in self.runtime.animators() {
            let report = |tracks: Vec<TrackMirror>| tracks.iter().map(tracks::report).collect();
            let all = report(self.runtime.animator_tracks(animator));
            let own = report(self.runtime.own_animator_tracks(animator));
            self.replicator.set_tracks(animator, all, own);
        }
        // The terrain's chunks changed since the last turn, sent to each client
        // after its changes, so after any new grid.
        self.replicator.terrain(&self.runtime.model().borrow());
        let now = self.runtime.time();
        for index in 0..self.clients.len() {
            let Some(player) = self.clients[index].view.player() else {
                continue;
            };
            // The points a script asked to have streamed round this player.
            let asked = {
                let model = self.runtime.model().borrow();
                model
                    .attached::<placewright_core::streaming::StreamRequests>(player)
                    .map(|asked| asked.take())
                    .unwrap_or_default()
            };
            for (position, seconds) in asked {
                self.clients[index]
                    .view
                    .request_stream_around(position, now + seconds);
            }
            let changes = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .changes(&model, &mut self.clients[index].view)
            };
            for message in ToClient::batches(changes) {
                self.send_to(index, &message);
            }
            let terrain = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .terrain_for(&model, &mut self.clients[index].view, now)
            };
            for message in &terrain {
                self.send_to(index, message);
            }
            let streamed = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .remote(&model, &mut self.clients[index].view, now)
            };
            for message in streamed {
                self.send_to(index, &message);
            }
            self.correct(index);
        }
        self.followers.forget_gone(&self.runtime.model().borrow());
    }

    /// Streams the terrain around a point to a player's client for `timeout` seconds,
    /// as well as the terrain around its focus, as `Player:RequestStreamAroundAsync`
    /// asks. Nothing for a player with no client here, or while the place does not
    /// stream.
    pub fn request_stream_around(&mut self, player: InstanceId, position: [f32; 3], timeout: f64) {
        let until = self.runtime.time() + timeout;
        for client in &mut self.clients {
            if client.view.player() == Some(player) {
                client.view.request_stream_around(position, until);
            }
        }
    }

    /// Puts a client's character back where the server has it, if the server moved
    /// it or refused where the client said it was.
    fn correct(&mut self, index: usize) {
        let correction = {
            let model = self.runtime.model().borrow();
            self.clients[index].view.correction(&model)
        };
        if let Some((root, cframe, correction)) = correction {
            let root = self.replicator.name(root);
            let message = ToClient::Correct {
                correction,
                root,
                cframe,
            };
            self.send_to(index, &message);
        }
    }
}
