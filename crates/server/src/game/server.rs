//! A game server: one place in its own runtime, and the clients connected to it.
//!
//! It shares nothing with a client. It is handed a tree and a listener, and from
//! then on everything it tells a client, and everything a client tells it, is a
//! message on a connection. Nothing here must be reachable from a client, so that a
//! game server can run in a thread of its own or in another process.

use placewright_character::Follower;
use placewright_core::ownership::Ownership;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::{
    close, Change, ClientView, MovementLimits, Replicator, ToClient, ToServer, Verdict,
};
use placewright_roles::{build, NoticeSink, UserId, UserRecord};
use placewright_script::{
    ExitReason, Outcome, OutputSink, Request, Runtime, SoundPlayed, Stores, TrackMirror, User,
    DEFAULT_SCRIPT_TIMEOUT,
};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;
use placewright_ticket::{Refusal, TicketGate};
use placewright_transport::{Channel, Connection, Listener, MessageConnection};
use std::cell::RefCell;
use std::rc::Rc;

use crate::game::ownership::Owners;
use crate::game::remotes::Calls;
use crate::game::teleports::{Departing, Replies};
use crate::pace::Pace;
use crate::simulation::{self, animations::AnimationFeed, tracks, MeshFeed};

/// One connected client.
pub(super) struct Remote {
    connection: Box<dyn Connection>,
    pub(super) view: ClientView,
    /// The user its ticket admitted, once it has joined.
    pub(super) user: Option<UserId>,
    /// The user as its ticket named it.
    pub(super) record: Option<UserRecord>,
    /// Set once it was told to go to another server.
    pub(super) departing: Option<Departing>,
    /// Whether its player has left while the connection closes.
    left: bool,
    /// The remotes it used that the scripts have not heard of yet.
    pub(super) calls: Calls,
    /// The server's time when its round trip was last measured.
    measured: Option<f64>,
}

impl Remote {
    /// Its player, while that is in the game.
    pub(super) fn here(&self) -> Option<InstanceId> {
        self.view.player().filter(|_| !self.left)
    }
}

/// Who a game server lets in, and where it says who has left.
pub struct Door {
    /// Checks the ticket of each join.
    pub gate: TicketGate,
    /// The coordinator, as far as the server reaches it.
    pub notices: NoticeSink,
    /// The most players the server takes, which scripts read as `Players.MaxPlayers`.
    /// The coordinator seats no more; a server that is told none takes all who hold a
    /// ticket.
    pub max_players: Option<usize>,
    /// The server's `JobId`, and its `PrivateServerId`, which is empty for a server open
    /// to all.
    pub job: String,
    pub private_server: String,
    /// What the coordinator answers. A server that has none cannot teleport anybody.
    pub replies: Option<Replies>,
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
    pub(super) runtime: Runtime,
    listener: Box<dyn Listener>,
    pub(super) door: Door,
    pub(super) clients: Vec<Remote>,
    /// Whether the server is to stop.
    closing: bool,
    pub(super) replicator: Replicator,
    pace: Pace,
    /// The players' characters, which their clients move: the signals of their
    /// `Humanoid`s fire here from what the clients say.
    pub(super) followers: Follower,
    /// How far a client may say its character went.
    limits: MovementLimits,
    /// What brings the game's own animations.
    animations: AnimationFeed,
    /// The loose parts the clients simulate.
    pub(super) owners: Owners,
    /// What brings the meshes parts collide as, if the host gave it anything.
    meshes: Option<MeshFeed>,
    clock: Rc<dyn Fn() -> f64>,
}

/// What a client is told when its server stops.
pub const SHUT_DOWN_REASON: &str =
    "the game has ended: its server shut down, or the player hosting it left";

/// What a client is told when the server has as many players as it takes.
const FULL_REASON: &str = "the server is full";

/// What a client is told when its user joins the same server again from elsewhere.
pub const JOINED_ELSEWHERE_REASON: &str =
    "You joined this game again from another window or device, so this one was \
     disconnected. Join again here to play from this one instead.";

/// What a player is told whom a script disconnected without a word.
pub const KICKED_REASON: &str = "The game disconnected you.";

/// How often each client's round trip is measured, in seconds.
const MEASURE_EVERY: f64 = 1.0;

impl Drop for GameServer {
    /// A server that stops tells each client why as it closes the connection, and its
    /// scripts that each player leaves.
    fn drop(&mut self) {
        for index in 0..self.clients.len() {
            let connection = &mut self.clients[index].connection;
            if !connection.is_closed() {
                connection.close(close::SHUT_DOWN, SHUT_DOWN_REASON);
            }
            self.leave(index, ExitReason::Unknown);
        }
    }
}

pub(super) fn warn(text: &str) {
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
        let clock: Rc<dyn Fn() -> f64> = Rc::new(clock);
        {
            let clock = Rc::clone(&clock);
            runtime.set_clock(move || clock());
        }
        runtime.set_script_timeout(DEFAULT_SCRIPT_TIMEOUT);
        runtime.set_stores(stores);
        runtime.carry_remotes();
        runtime.set_here(&Self::here(&door));
        if door.replies.is_some() {
            runtime.carry_teleports();
        }
        // A player's character is moved by that player's client. The server moves
        // the characters nobody else does.
        let world = simulation::attach(&runtime, |model, character| {
            simulation::player_of(model, character).is_none()
                && Ownership::of(model).is_none_or(|owners| !owners.is_given(character))
        });
        runtime.feed_animations();
        if let Some(most) = door.max_players {
            let mut model = runtime.model().borrow_mut();
            let players = model.create_service("Players");
            let players = players.map_err(|error| error.to_string())?;
            let most = Value::Int(i64::try_from(most).unwrap_or(i64::MAX));
            let _ = model.set_unchecked(players, "MaxPlayers", most);
        }
        prepare(&runtime);
        runtime.start_scripts();
        Ok(GameServer {
            runtime,
            listener,
            door,
            clients: Vec::new(),
            closing: false,
            replicator,
            pace: Pace::default(),
            followers: Follower::new(),
            limits: MovementLimits::default(),
            animations: AnimationFeed::default(),
            owners: Owners::new(world),
            meshes: None,
            clock,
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

    /// Runs a file of source on the server, as a `Script`'s.
    pub fn run_file(&self, path: &str, source: &str) -> Outcome {
        self.runtime.run_file(path, source, "Script")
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
        self.load_meshes();
        for _ in 0..steps {
            self.decide_owners();
            simulation::step(&self.runtime, &|_| true);
        }
        self.send();
        self.run_teleports();
    }

    /// Gives the server the pack the meshes its parts collide as come from. The host does
    /// it at startup. A server given nothing has them collide as their boxes.
    pub fn set_meshes(&mut self, meshes: MeshFeed) {
        self.meshes = Some(meshes);
        self.load_meshes();
    }

    /// Asks for the meshes parts collide as and takes one that has come.
    fn load_meshes(&mut self) {
        let warning = self.meshes.as_mut().and_then(|meshes| {
            let model = self.runtime.model().borrow();
            meshes.run(&model, self.owners.world(), (self.clock)())
        });
        if let Some(warning) = warning {
            warn(&warning);
        }
    }

    /// The server is to stop: lets nobody else in, and runs what its scripts bound to the
    /// close while the players are still here. It is given turns until its runtime
    /// [`is_closed`](Runtime::is_closed).
    pub fn begin_close(&mut self) {
        self.closing = true;
        self.runtime.begin_close();
    }

    /// Accepts new connections and takes every message that has arrived.
    pub fn receive(&mut self) {
        while let Some(mut connection) = self.listener.accept() {
            if self.closing {
                connection.close(close::SHUT_DOWN, SHUT_DOWN_REASON);
                continue;
            }
            self.clients.push(Remote {
                connection,
                view: ClientView::new(),
                user: None,
                record: None,
                departing: None,
                left: false,
                calls: Calls::default(),
                measured: None,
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
            self.run_remotes(index);
            if self.clients[index].connection.is_closed() {
                self.leave(index, ExitReason::Unknown);
                let gone = self.clients.remove(index);
                if let Some(user) = gone.user {
                    self.give_back(self.door.gate.server(), user);
                }
            } else {
                index += 1;
            }
        }
    }

    fn handle(&mut self, index: usize, message: ToServer) {
        match message {
            ToServer::Join {
                build_id,
                ticket,
                data,
            } => {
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
                // the coordinator is not told of a leave, unless the user was teleported
                // from here to here and has a seat for each.
                for other in 0..self.clients.len() {
                    if other == index || self.clients[other].user != Some(seat.user) {
                        continue;
                    }
                    let replaced = &mut self.clients[other];
                    replaced.user = None;
                    let here = self.door.gate.server();
                    let twice = replaced.departing.is_some_and(|to| to.server == here);
                    replaced
                        .connection
                        .close(close::JOINED_ELSEWHERE, JOINED_ELSEWHERE_REASON);
                    self.leave(other, ExitReason::Unknown);
                    if twice {
                        self.give_back(here, seat.user);
                    }
                }
                let seated = self.clients.iter().filter(|c| c.here().is_some()).count();
                if self.door.max_players.is_some_and(|most| seated >= most) {
                    let connection = &mut self.clients[index].connection;
                    connection.close(close::FULL, FULL_REASON);
                    self.give_back(self.door.gate.server(), seat.user);
                    return;
                }
                let arrival = self.arrival(&seat, &data);
                let arrived = arrival.is_some();
                self.clients[index].record = Some(UserRecord {
                    user: seat.user,
                    name: seat.name.clone(),
                    display_name: seat.display_name.clone(),
                });
                let user = User {
                    name: seat.name,
                    display_name: seat.display_name,
                    user_id: seat.user.0,
                };
                let joined = self
                    .runtime
                    .add_arriving_player(&user, arrival)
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
                        // One that `PlayerAdded` turned away is told nothing of the
                        // place.
                        self.kick();
                        if self.clients[index].here().is_none() {
                            return;
                        }
                        // Everything the client is told of the tree, the new player
                        // and its character included, and then which player is the
                        // client's. The others hear of the new player now too.
                        self.send();
                        let player = self.replicator.name(player);
                        let server = self.facts(arrived);
                        self.send_to(index, &ToClient::LocalPlayer { player, server });
                    }
                    Err(error) => {
                        warn(&format!("a player could not join: {error}"));
                        let connection = &mut self.clients[index].connection;
                        connection.close(close::JOIN_FAILED, "the join failed");
                    }
                }
            }
            ToServer::Parts { sequence, parts } => self.parts_arrived(index, sequence, &parts),
            ToServer::Sound {
                sound,
                playing,
                from_start,
            } => {
                let sound = self.replicator.instance(sound);
                if let Some(sound) = sound.filter(|id| self.clients[index].view.knows(*id)) {
                    self.runtime.play_for_client(SoundPlayed {
                        sound,
                        playing,
                        from_start,
                    });
                }
            }
            ToServer::Remote(call) => self.remote_arrived(index, call),
            ToServer::Teleport(wish) => self.teleport_wished(index, wish),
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
                let player = self.clients[index].here();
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

    /// The player of a client leaves, if it has not already.
    fn leave(&mut self, index: usize, reason: ExitReason) {
        if let Some(player) = self.clients[index].here() {
            self.clients[index].left = true;
            self.runtime.remove_player(player, reason);
        }
    }

    /// Disconnects the players the scripts kicked, each with the script's words.
    fn kick(&mut self) {
        for (player, message) in self.runtime.take_kicked() {
            let Some(index) = (self.clients.iter()).position(|c| c.here() == Some(player)) else {
                continue;
            };
            let reason = message.unwrap_or_else(|| KICKED_REASON.to_owned());
            let connection = &mut self.clients[index].connection;
            connection.close(close::KICKED, &reason);
            self.leave(index, ExitReason::CreatorKick);
        }
    }

    /// Measures how long a message takes to a client and back, and tells its scripts and
    /// ours.
    fn measure(&mut self, index: usize, player: InstanceId, now: f64) {
        let client = &mut self.clients[index];
        if client.measured.is_some_and(|at| now - at < MEASURE_EVERY) {
            return;
        }
        client.measured = Some(now);
        if let Some(seconds) = client.connection.round_trip() {
            self.runtime.set_ping(player, seconds);
            let seconds = seconds as f32;
            let time = self.runtime.server_time();
            self.send_to(index, &ToClient::Ping { seconds, time });
        }
    }

    pub(super) fn send_to(&mut self, index: usize, message: &ToClient) {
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
        self.check_owners();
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
            let Some(player) = self.clients[index].here() else {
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
            let places = |change: &Change| {
                matches!(change, Change::Set { property, .. }
                    if matches!(&**property, "CFrame" | "AssemblyLinearVelocity"))
            };
            if changes.iter().any(places) {
                self.send_to(index, &ToClient::Clock { time: now });
            }
            let made = {
                let model = self.runtime.model().borrow();
                self.clients[index].view.made_before(&model, &changes)
            };
            for message in &made {
                self.send_to(index, message);
            }
            for message in ToClient::batches(changes) {
                self.send_to(index, &message);
            }
            for message in self.replicator.owned(&mut self.clients[index].view) {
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
            self.measure(index, player, now);
        }
        // What the scripts fired comes after the changes they made before it.
        self.send_remotes();
        self.kick();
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
