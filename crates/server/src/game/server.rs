//! A game server: one place in its own runtime, and the clients connected to it.
//!
//! It shares nothing with a client. It is handed a tree and a listener, and from
//! then on everything it tells a client, and everything a client tells it, is a
//! message on a connection. Nothing here must be reachable from a client, so that a
//! game server can run in a thread of its own or in another process.

use placewright_character::Follower;
use placewright_core::ownership::Ownership;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::{close, ClientView, MovementLimits, NetId, Replicator};
use placewright_roles::{NoticeSink, UserId, UserRecord};
use placewright_script::{
    ExitReason, Outcome, OutputSink, Runtime, Stores, DEFAULT_SCRIPT_TIMEOUT,
};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;
use placewright_ticket::TicketGate;
use placewright_transport::{Carried, Connection, Listener};
use std::cell::RefCell;
use std::rc::Rc;

use crate::game::hosting::{Hosted, Measured};
use crate::game::lines::Lines;
use crate::game::ownership::Owners;
use crate::game::remotes::Calls;
use crate::game::teleports::{Departing, Replies};
use crate::pace::Pace;
use crate::simulation::{
    self, animations::AnimationFeed, details::DetailFeed, models::ModelFeed, sounds::SoundLengths,
    MeshFeed,
};

/// One connected client.
pub(super) struct Remote {
    pub(super) connection: Box<dyn Connection>,
    pub(super) view: ClientView,
    /// The user its ticket admitted, once it has joined.
    pub(super) user: Option<UserId>,
    /// The user as its ticket named it.
    pub(super) record: Option<UserRecord>,
    /// Set once it was told to go to another server.
    pub(super) departing: Option<Departing>,
    /// Whether its player has left while the connection closes.
    pub(super) left: bool,
    /// The remotes it used that the scripts have not heard of yet.
    pub(super) calls: Calls,
    /// The server's time when its round trip was last measured.
    pub(super) measured: Option<f64>,
    /// When its connection was accepted, by the machine's clock.
    pub(super) connected: f64,
    /// When its player was let in, by the machine's clock.
    pub(super) came: f64,
    /// The bytes its connection had carried at the last report.
    pub(super) carried: Carried,
    /// How many messages that could not be read it sent since when, by the machine's clock.
    pub(super) unreadable: (u32, f64),
}

impl Remote {
    /// Its player, while that is in the game.
    pub(super) fn here(&self) -> Option<InstanceId> {
        self.view.player().filter(|_| !self.left)
    }

    /// Whether nothing more is read of what it sends in order until the scripts have been
    /// given some of its calls. What one said that has closed is not waited for.
    pub(super) fn is_held(&self) -> bool {
        self.calls.are_many() && !self.connection.is_closed()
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
    /// Whether the game has the engine's list of players, whose script is then among the
    /// default ones.
    pub player_list: bool,
    /// The server's `JobId`, and its `PrivateServerId`, which is empty for a server open
    /// to all.
    pub job: String,
    pub private_server: String,
    /// What the coordinator answers. A server that has none cannot teleport anybody.
    pub replies: Option<Replies>,
}

pub struct GameServer {
    pub(super) runtime: Runtime,
    pub(super) listener: Box<dyn Listener>,
    pub(super) door: Door,
    pub(super) clients: Vec<Remote>,
    /// Whether the server is to stop.
    pub(super) closing: bool,
    pub(super) replicator: Replicator,
    pace: Pace,
    /// The players' characters, which their clients move: the signals of their
    /// `Humanoid`s fire here from what the clients say.
    pub(super) followers: Follower,
    /// How far a client may say its character went.
    pub(super) limits: MovementLimits,
    /// What brings the game's own animations.
    animations: AnimationFeed,
    /// What brings the list of how long the game's sounds are.
    sounds: SoundLengths,
    /// What brings the game's own models, and what its pack says of its assets.
    models: ModelFeed,
    details: DetailFeed,
    /// The loose parts the clients simulate.
    pub(super) owners: Owners,
    /// What brings the meshes parts collide as, if the host gave it anything.
    meshes: Option<MeshFeed>,
    pub(super) clock: Rc<dyn Fn() -> f64>,
    /// What clients cause in the log.
    pub(super) lines: Lines,
    /// What it hears its host's orders on, if it has one, and what it measures for it.
    pub(super) hosted: Option<Hosted>,
    pub(super) measured: Measured,
    /// Once it drains, the users who are still let in: those who held a seat then.
    pub(super) seated: Option<Vec<UserId>>,
    /// What its clients are told when it stops.
    pub(super) shut_down_reason: String,
}

/// What a client is told when its server stops, unless its host gave other words.
pub const SHUT_DOWN_REASON: &str =
    "the game has ended: its server shut down, or the player hosting it left";

/// What a client is told when its user joins the same server again from elsewhere.
pub const JOINED_ELSEWHERE_REASON: &str =
    "You joined this game again from another window or device, so this one was \
     disconnected. Join again here to play from this one instead.";

/// What a player is told whom a script disconnected without a word.
pub const KICKED_REASON: &str = "The game disconnected you.";

impl Drop for GameServer {
    /// A server that stops tells each client why as it closes the connection, and its
    /// scripts that each player leaves.
    fn drop(&mut self) {
        for index in 0..self.clients.len() {
            let connection = &mut self.clients[index].connection;
            if !connection.is_closed() {
                connection.close(close::SHUT_DOWN, &self.shut_down_reason);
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
        // has its own copy. What a script of the place changes in a character's animation
        // script is.
        let wanted = Wanted {
            player_list: door.player_list,
            ..Wanted::ALL
        };
        defaults::install(&mut model, wanted).map_err(|error| error.to_string())?;
        let mut replicator = Replicator::attach(&mut model);
        replicator.set_skip(defaults::is_default);
        if let Some(script) = starter::default_animate(&model) {
            replicator.share(&model, script);
        }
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
        runtime.carry_streaming();
        runtime.set_here(&Self::here(&door));
        if door.replies.is_some() {
            runtime.carry_teleports();
        }
        // A player's character is moved by that player's client. The server moves
        // the characters nobody else does.
        let world = simulation::attach(&runtime, |model, character| {
            placewright_core::players::player_of(model, character).is_none()
                && Ownership::of(model).is_none_or(|owners| !owners.is_given(character))
        });
        let bodies = Rc::clone(&world);
        replicator.set_bodies(Rc::new(move |part| bodies.borrow().body_of(part)));
        runtime.feed_animations();
        runtime.feed_models();
        runtime.feed_details();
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
            sounds: SoundLengths::default(),
            models: ModelFeed::default(),
            details: DetailFeed::default(),
            owners: Owners::new(world),
            meshes: None,
            clock,
            lines: Lines::default(),
            hosted: None,
            measured: Measured::default(),
            seated: None,
            shut_down_reason: SHUT_DOWN_REASON.to_owned(),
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

    /// Gives the server the pack that has the list of how long the game's sounds and
    /// videos are. The host does it as it starts the server. In one given nothing, they
    /// never end.
    pub fn set_sounds(&mut self, sounds: SoundLengths) {
        self.sounds = sounds;
    }

    /// Gives the server the pack the game's own models come from, which scripts and
    /// descriptions name by asset id. The host does it as it starts the server. A server
    /// given nothing has none.
    pub fn set_models(&mut self, models: ModelFeed) {
        self.models = models;
    }

    /// Gives the server what the game's pack says of its assets, its bundles, its places
    /// and its people. The host does it as it starts the server.
    pub fn set_details(&mut self, details: DetailFeed) {
        self.details = details;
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
        self.pump_at_most(now, u32::MAX);
    }

    /// As [`pump`](Self::pump), running no more than `most` of the steps that are due.
    pub fn pump_at_most(&mut self, now: f64, most: u32) {
        let steps = self.pace.steps_due_at_most(now, most);
        self.turn(1, steps);
    }

    /// As [`pump`](Self::pump), running one step whatever is due.
    pub fn pump_one(&mut self, now: f64) {
        self.pace.steps_due(now);
        self.turn(1, 1);
    }

    /// The name an instance has on the wire, which a client knows its own copy by. `None` for
    /// one that no client was ever told of.
    pub fn net_name(&self, id: InstanceId) -> Option<NetId> {
        self.replicator.known_name(id)
    }

    /// The instance that has this name on the wire.
    pub fn named(&self, name: NetId) -> Option<InstanceId> {
        self.replicator.instance(name)
    }

    /// How long, in seconds, until the next step is due.
    pub fn until_next_step(&self) -> f64 {
        self.pace.until_next()
    }

    /// As [`pump`](Self::pump), with the number of steps given, each told to scripts as
    /// that of a server which keeps up.
    pub fn pump_steps(&mut self, steps: u32) {
        self.turn(steps, 1);
    }

    /// One turn, of so many frames of so many steps.
    fn turn(&mut self, frames: u32, steps: u32) {
        // Before anybody is let in, who may look as the pack says.
        self.details.run(&self.runtime, self.runtime.time());
        self.receive();
        self.models.run(&self.runtime, self.runtime.time());
        self.animations
            .run(&self.runtime, self.runtime.time(), &|| true);
        self.sounds.run(&self.runtime, self.runtime.time());
        self.load_meshes();
        let frames = if steps == 0 { 0 } else { frames };
        for _ in 0..frames {
            let began = (self.clock)();
            self.decide_owners();
            let mut step = simulation::open(&self.runtime, steps);
            for _ in 0..steps {
                self.runtime.simulate(&mut step);
            }
            simulation::close(&self.runtime, step, &|_| true);
            self.measured.took((self.clock)() - began, steps);
        }
        let passed = f64::from(frames * steps) * Pace::step_length();
        self.sounds.play_videos(&self.runtime, passed);
        self.send();
        self.run_teleports();
        self.run_hosting();
        self.lines.tell((self.clock)());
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
        // What the players are to be told has come before the word to stop.
        self.run_hosting();
        self.runtime.begin_close();
    }

    /// The player of a client leaves, if it has not already.
    pub(super) fn leave(&mut self, index: usize, reason: ExitReason) {
        if let Some(player) = self.clients[index].here() {
            self.clients[index].left = true;
            self.runtime.remove_player(player, reason);
        }
    }

    /// Disconnects the players the scripts kicked, each with the script's words.
    pub(super) fn kick(&mut self) {
        for (player, message) in self.runtime.take_kicked() {
            let Some(index) = (self.clients.iter()).position(|c| c.here() == Some(player)) else {
                continue;
            };
            let reason = message.unwrap_or_else(|| KICKED_REASON.to_owned());
            self.disconnect(index, &reason);
        }
    }
}
