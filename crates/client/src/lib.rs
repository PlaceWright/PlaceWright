//! A client: its own runtime over its own tree, which starts with its camera alone
//! and is filled from what the game server sends. This is the one place that decides its runtime
//! has a local player.
//!
//! It shares nothing with the game server. It is handed a connection, and from then
//! on everything it knows of the game arrived on it as a message.
//!
//! It is client-safe: the native player and the browser client both run it, each
//! handing it a connection, a clock and where its output goes.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use placewright_character::Follower;
use placewright_chat::Chat;
use placewright_core::ownership::Ownership;
use placewright_core::players;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_interact::Interact;
use placewright_pack::{Fetches, GameOptions};
use placewright_replication::{
    Change, Interpolator, Mirror, Movement, NetId, ToServer, TrackReport,
};
use placewright_roles::{DeviceStore, Platform, Ticket};
use placewright_script::{OutputLevel, OutputSink, Runtime, DEFAULT_SCRIPT_TIMEOUT};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::interface::attach_interface;
use placewright_starter::starter;
use placewright_transport::{Channel, Connection, ConnectionState, MessageConnection};

use placewright_simulation as simulation;
pub use placewright_simulation::animations::AnimationFeed;
pub use placewright_simulation::details::DetailFeed;
use placewright_simulation::pace::Pace;

mod between;
mod chatting;
mod content;
mod feeds;
mod fonts;
mod ground;
pub mod limits;
mod looks;
mod own_character;
mod parts;
mod reaching;
mod receiving;
mod remotes;
mod sending;
mod shop;
mod smooth;
pub mod sound;
mod streaming;
mod subscribed;
mod teleports;
mod turns;
pub mod video;

pub use content::ContentFeed;
pub use fonts::FontFeed;
pub use placewright_simulation::MeshFeed;
pub use sound::Sounds;
pub use teleports::Departure;
pub use video::Videos;

use ground::Ground;

pub struct Client {
    pub runtime: Runtime,
    /// Where the runtime's output goes, which the client's own warnings share.
    sink: Rc<dyn OutputSink>,
    connection: Box<dyn Connection>,
    mirror: Mirror,
    /// The changes of a list that has not wholly arrived.
    waiting: VecDeque<Change>,
    /// Whether all of those have come and are being applied, some to a frame.
    applying: bool,
    player: Option<InstanceId>,
    /// The states the characters this client moves entered, since they were last
    /// told.
    entered: simulation::Entered,
    /// The physics world its steps run.
    world: simulation::World,
    /// Who builds the terrain's body, and whether it has been built whole yet.
    ground: Ground,
    /// Whether any of the terrain came from the server.
    ground_sent: bool,
    /// The sequence number of the last movement told.
    sequence: u32,
    /// The last correction the server sent, which every movement names.
    correction: u32,
    /// The last movement told, and whether it has also gone on the reliable channel,
    /// as it does once the character comes to rest.
    told_movement: Option<(Movement, bool)>,
    /// The `FloorMaterial` last told of each `Humanoid` the client simulates.
    told_floors: HashMap<NetId, u32>,
    /// The tracks last told, with the `Animator` they play on.
    told_tracks: Option<(NetId, Vec<TrackReport>)>,
    /// The loose parts it simulates.
    parts: parts::Parts,
    /// The loose parts another side moves that are on their way.
    smooth: smooth::Smooth,
    /// The movements of the other players' characters, by root part.
    remotes: HashMap<NetId, Interpolator>,
    /// The other players' characters: the signals of their `Humanoid`s fire here from
    /// what the server says.
    followers: Follower,
    /// The machine's clock, in seconds.
    clock: Rc<dyn Fn() -> f64>,
    /// When the join was sent, by `clock`, until the server has said which player is
    /// the client's.
    join_sent: Option<f64>,
    /// The seconds since the client's own character died, while it is dead.
    dead_for: Option<f64>,
    /// How far the frame is into the step that is not yet due, from 0 to 1.
    into_next: f64,
    /// How many steps the last frame that ran any ran.
    last_steps: u32,
    /// How far the frame's own time is past the runtime's, in seconds: that stands still
    /// from one step to the next.
    past_steps: f64,
    /// How many frames in a row have left some of what the server sent for the next.
    behind: u32,
    /// What the last step moved, and what is shown between it and the next.
    between: between::Between,
    /// What brings the interface's fonts, if the host gave it anything.
    fonts: Option<FontFeed>,
    /// What brings the game's own animations.
    animations: AnimationFeed,
    /// What brings what the game's pack says of its assets.
    details: DetailFeed,
    /// What brings the meshes parts collide as, if the host gave it anything.
    meshes: Option<MeshFeed>,
    /// What brings what scripts ask for ahead of need, if the host gave it anything.
    content: Option<ContentFeed>,
    /// What the client's loaders say of what they fetch.
    fetches: Fetches,
    /// What the client's sounds are heard through, if the host gave it anything.
    sounds: Option<Sounds>,
    /// What its videos come from, if the host gave it anything.
    videos: Option<Videos>,
    /// What it knows of a place that streams.
    streamed: streaming::Streamed,
    /// What the player brought from the server it was teleported from, until the scripts
    /// are given it.
    luggage: Option<teleports::Luggage>,
    /// Where the server has said the player goes next.
    departure: Option<Departure>,
    /// What the player reaches for in the world.
    interact: Interact,
    chat: Chat,
    /// How much of the top bar the chat's button takes.
    chat_bar: f32,
    /// Whether the game has the engine's list of players.
    player_list: bool,
    looks: looks::Looks,
    shop: Option<shop::Panel>,
    subscribed: subscribed::Subscribed,
    /// What the machine's language and country are set to; empty if nothing said.
    locale: String,
    platform: Platform,
}

/// Gives the tree the client's own camera, as `Workspace.CurrentCamera`. A server
/// tells a client nothing of the place's camera.
fn own_camera(model: &mut DataModel) -> Result<(), placewright_core::Error> {
    let workspace = model.create_service("Workspace")?;
    let camera = model.create("Camera")?;
    model.set_parent(camera, Some(workspace))?;
    model.set(workspace, "CurrentCamera", Value::Instance(Some(camera)))
}

impl Client {
    /// A client on a connection to a game server: a tree that holds only its own
    /// camera, with its own class data, its own runtime and its own physics. `clock` is the machine's clock in
    /// seconds, for the script timeout. `sink` takes what scripts print and the
    /// client's own warnings.
    pub fn new(
        connection: Box<dyn Connection>,
        sink: impl OutputSink + 'static,
        clock: impl Fn() -> f64 + 'static,
    ) -> Result<Client, String> {
        Self::with_fetches(connection, sink, clock, Fetches::default())
    }

    /// A new client sharing the pack index already read for this join.
    /// Use a fresh Fetches for each game so that another build at the same URL
    /// cannot be mistaken for the one the coordinator admitted.
    pub fn with_fetches(
        connection: Box<dyn Connection>,
        sink: impl OutputSink + 'static,
        clock: impl Fn() -> f64 + 'static,
        fetches: Fetches,
    ) -> Result<Client, String> {
        let classes = Rc::new(placewright_classdata::class_db());
        let model = Rc::new(RefCell::new(DataModel::new(classes)));
        let sink: Rc<dyn OutputSink> = Rc::new(sink);
        let runtime = {
            let sink = Rc::clone(&sink);
            Runtime::new(model, move |level: OutputLevel, text: &str| {
                sink.output(level, text);
            })
        }
        .map_err(|error| error.to_string())?;
        own_camera(&mut runtime.model().borrow_mut()).map_err(|error| error.to_string())?;
        let mut mirror = Mirror::new();
        mirror.set_other_coder(placewright_classdata::wire::decode_other);
        mirror.set_put_own(starter::put_animate);
        let clock: Rc<dyn Fn() -> f64> = Rc::new(clock);
        {
            let clock = Rc::clone(&clock);
            runtime.set_clock(move || clock());
        }
        runtime.set_script_timeout(DEFAULT_SCRIPT_TIMEOUT);
        // The tree is the server's to decide; this side follows it.
        runtime.follow_server();
        runtime.feed_animations();
        runtime.feed_details();
        runtime.feed_content();
        runtime.carry_remotes();
        runtime.carry_streaming();
        runtime.carry_teleports();
        // A client moves its own player's character, and those that are no player's which
        // the server gives it or its own scripts made.
        let streamed = streaming::Streamed::default();
        let held = streamed.held.clone();
        let mine = move |model: &DataModel, character| {
            let owner = players::player_of(model, character);
            match owner {
                // One that stands still is held where it is, as another player's is.
                Some(owner) => Some(owner) == players::local_player(model) && !held.own.get(),
                None if !model.is_held_by_host(character) => true,
                None => Ownership::of(model).is_some_and(|owners| owners.is_given(character)),
            }
        };
        let all = Rc::clone(&streamed.held.all);
        let (entered, world) = simulation::attach_client(&runtime, mine, all);
        Ok(Client {
            runtime,
            sink,
            connection,
            mirror,
            waiting: VecDeque::new(),
            applying: false,
            player: None,
            entered,
            world,
            ground: Ground::Steps,
            ground_sent: false,
            sequence: 0,
            correction: 0,
            told_movement: None,
            told_floors: HashMap::new(),
            told_tracks: None,
            parts: parts::Parts::default(),
            smooth: smooth::Smooth::default(),
            remotes: HashMap::new(),
            followers: Follower::new(),
            clock,
            join_sent: None,
            dead_for: None,
            into_next: 1.0,
            last_steps: 1,
            past_steps: 0.0,
            behind: 0,
            between: between::Between::default(),
            fonts: None,
            content: None,
            fetches,
            animations: AnimationFeed::default(),
            details: DetailFeed::default(),
            meshes: None,
            sounds: None,
            videos: None,
            streamed,
            luggage: None,
            departure: None,
            interact: Interact::default(),
            chat: Chat::default(),
            chat_bar: 0.0,
            player_list: true,
            looks: looks::Looks::default(),
            shop: None,
            subscribed: subscribed::Subscribed::default(),
            locale: String::new(),
            platform: Platform::here(),
        })
    }

    /// Leaves out what the game's developer chose the game not to have of the engine's own
    /// interface. The host does it before the client joins.
    pub fn set_options(&mut self, options: &GameOptions) {
        if !options.chat {
            self.runtime.leave_out_chat();
        }
        if !options.player_list {
            self.runtime.leave_out_player_list();
        }
        self.player_list = options.player_list;
    }

    /// Has all that is heard of the game fall silent where it is, or play on from there, as
    /// while the player is away.
    pub fn pause_sound(&mut self, paused: bool) {
        if let Some(sounds) = &mut self.sounds {
            sounds.pause(paused);
        }
    }

    /// Says what the machine's language and country are set to, as the system names them,
    /// such as `de-AT` or `de_AT.UTF-8`. The host does it before the client joins.
    pub fn set_locale(&mut self, locale: &str) {
        // A name longer than any locale's is none.
        if locale.len() <= 64 {
            self.locale = locale.to_owned();
        }
        self.runtime.set_locale(&self.locale);
    }

    /// Says that the client runs on another platform than the one it was built for, before it
    /// joins. For checks of how players on each may pay.
    pub fn set_platform(&mut self, platform: Platform) {
        self.platform = platform;
    }

    /// Gives the client the store of its device, which its player buys through where the
    /// game's server says so. A client with none sells nothing there. The host does it before
    /// the client joins, and again for the client of each server the player goes on to.
    pub fn set_device_store(&mut self, store: Box<dyn DeviceStore>) {
        self.runtime.set_device_store(store);
    }

    /// Asks the server to let in whoever the coordinator's ticket names. The answer
    /// arrives with a later [`receive`](Self::receive): the place, and then the local
    /// player; or, for a ticket the server refuses, the connection's close.
    pub fn join(&mut self, ticket: &Ticket) -> Result<(), String> {
        self.join_as_build(placewright_roles::build::id(), ticket)
    }

    /// As [`join`](Self::join), saying the client is of the build `build_id`. For
    /// checks of a server that refuses another build.
    pub fn join_as_build(&mut self, build_id: &str, ticket: &Ticket) -> Result<(), String> {
        let message = ToServer::Join {
            build_id: build_id.to_owned(),
            ticket: ticket.0.clone(),
            data: self
                .luggage
                .as_ref()
                .map_or_else(Vec::new, |luggage| luggage.data.clone()),
            locale: self.locale.clone(),
            platform: self.platform.code(),
        };
        self.join_sent = Some((self.clock)());
        self.connection
            .send_message(Channel::Reliable, &message)
            .map_err(|error| format!("cannot join the game server: {error}"))
    }

    /// Whether the connection to the game server is open.
    pub fn connected(&self) -> bool {
        matches!(self.connection.state(), ConnectionState::Open)
    }

    /// The client's own `Player`, once the server has said which it is.
    pub fn local_player(&self) -> Option<InstanceId> {
        self.player
    }

    /// The name the player is shown by, once the server has said it.
    pub fn player_name(&self) -> Option<String> {
        let model = self.runtime.model().borrow();
        match model.get(self.player?, "DisplayName") {
            Ok(Value::String(name)) => Some(name.to_string()),
            _ => None,
        }
    }

    /// The name on the wire of an instance the server told of.
    pub fn net_name(&self, id: InstanceId) -> Option<NetId> {
        self.mirror.name(id)
    }

    /// The instance that has this name on the wire.
    pub fn named(&self, name: NetId) -> Option<InstanceId> {
        self.mirror.instance(name)
    }

    /// How many instances the server has told of.
    pub fn replicated(&self) -> usize {
        self.mirror.len()
    }

    /// One frame of the client, the same in every host: takes what the server sent,
    /// runs `steps` simulation steps (none while it [holds them](Self::holds_steps)),
    /// tells the server where they put the client's own character, runs the render
    /// step for `passed` seconds of real time, then [plays the videos](Self::play_videos)
    /// and [the sounds](Self::play_sounds).
    /// The host draws after it, from the tree as the render step left it. Fails once
    /// the connection has closed.
    pub fn frame(&mut self, steps: u32, passed: f64) -> Result<(), String> {
        let held = self.holds_steps();
        let steps = if held { 0 } else { steps };
        self.settle();
        self.past_steps = if held {
            0.0
        } else {
            (f64::from(steps) + self.into_next - 1.0) * Pace::step_length()
        };
        let talked = self.receive();
        if steps > 0 {
            self.run_steps(steps);
            self.take_step();
        }
        self.tell_look();
        talked.and_then(|()| self.send())?;
        self.show_between();
        self.load_fonts();
        self.load_content();
        let began = (self.clock)();
        let more = || (self.clock)() - began < limits::ANIMATIONS_A_FRAME;
        self.animations.run(&self.runtime, began, &more);
        self.details.run(&self.runtime, (self.clock)());
        self.runtime.render_step(passed);
        self.tell_of_pause();
        self.reach(passed);
        self.chat(passed);
        self.look();
        self.show_shop();
        self.show_subscribed();
        let sent = self.send_remotes();
        self.unless_closed(sent)?;
        self.play_videos(passed);
        self.play_sounds();
        self.dead_for = match (self.is_dead(), self.dead_for) {
            (true, Some(seconds)) => Some(seconds + passed),
            (true, None) => Some(0.0),
            (false, _) => None,
        };
        self.leave_if_kicked()
    }

    /// Runs the steps one frame owes, and records what moves in them.
    fn run_steps(&mut self, steps: u32) {
        let first = self.runtime.step_count();
        self.last_steps = steps;
        self.runtime.model().borrow_mut().record_places();
        let mut step = simulation::open(&self.runtime, steps);
        for ran in 0..steps {
            if ran > 0 {
                let mut model = self.runtime.model().borrow_mut();
                let turns = &mut self.smooth.turns;
                turns.advance(&mut model, &self.mirror, first + u64::from(ran));
            }
            self.runtime.simulate(&mut step);
        }
        // An explosion the server told of has gone off there.
        let mirror = &self.mirror;
        simulation::close(&self.runtime, step, &|id| mirror.name(id).is_none());
    }

    fn warn(&self, text: &str) {
        self.sink
            .output(OutputLevel::Warn, &format!("client: {text}"));
    }

    /// Puts this build's copy of the wanted default scripts into the place and into
    /// the player and its characters, copies the interface of `StarterGui` for the
    /// player's characters, and starts the player's client scripts. The
    /// server must have said which player is the client's. Everything else the
    /// starter containers give a player was copied by the server, and arrived.
    pub fn start_scripts(&mut self, mut wanted: Wanted) -> Result<(), String> {
        wanted.player_list &= self.player_list;
        let fail = |error: &dyn std::fmt::Display| format!("cannot start the client: {error}");
        let player = self
            .player
            .ok_or_else(|| fail(&"the game server has named no player"))?;
        self.unpack();
        let runtime = &self.runtime;
        defaults::install(&mut runtime.model().borrow_mut(), wanted)
            .map_err(|error| fail(&error))?;
        starter::attach_defaults(runtime.model(), player).map_err(|error| fail(&error))?;
        attach_interface(runtime.model(), player).map_err(|error| fail(&error))?;
        // Where the engine's own interface is.
        let core = runtime.model().borrow_mut().create_service("CoreGui");
        core.map_err(|error| fail(&error))?;
        // The server tells the language of no player.
        runtime.set_player_locale(player, &self.locale);
        runtime.start_client_scripts(player);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use placewright_transport::{Connector, Listener, LoopbackNetwork};

    use super::*;

    #[test]
    fn the_join_index_is_shared_by_every_pack_loader() {
        use placewright_pack::{Loader, Location, MemoryFetch, PackBuilder, Side, Sides};
        let mut source = MemoryFetch::new();
        let pack = PackBuilder::new().build("join", Sides::CLIENT).unwrap();
        source.insert_folder("pack", pack.folder());
        let fetches = Fetches::default();
        let at = Location::Folder("pack".into());
        let mut first = Loader::new(Box::new(source), at.clone()).report_to(&fetches);
        first.poll(0.0);
        assert_eq!(first.index(), Some(&pack.index));
        drop(first);
        let network = LoopbackNetwork::new();
        let _listener = network.listen("game").unwrap();
        let connection = network.connector().connect("game").unwrap();
        let client =
            Client::with_fetches(connection, |_: OutputLevel, _: &str| {}, || 0., fetches).unwrap();
        // An empty fetcher cannot read any index. All eight loads must hit the
        // shared index and still enforce the expected build and side.
        for _ in 0..8 {
            let mut loader = Loader::new(Box::new(MemoryFetch::new()), at.clone())
                .report_to(client.fetches())
                .expect_build("join")
                .expect_side(Side::Client);
            loader.poll(0.);
            assert_eq!(loader.index(), Some(&pack.index));
        }
        let mut wrong = Loader::new(Box::new(MemoryFetch::new()), at)
            .report_to(client.fetches())
            .expect_side(Side::Server);
        wrong.poll(0.);
        assert!(wrong.index().is_none() && wrong.failure().is_some());
    }

    #[test]
    fn a_server_that_never_lets_the_player_in_is_given_up_on() {
        let network = LoopbackNetwork::new();
        let mut listener = network.listen("game").unwrap();
        let connection = network.connector().connect("game").unwrap();
        // The far end is held open and never speaks.
        let _far = listener.accept();
        let now = Rc::new(Cell::new(0.0));
        let clock = Rc::clone(&now);
        let mut client = Client::new(
            connection,
            |_: OutputLevel, _: &str| {},
            move || clock.get(),
        )
        .unwrap();
        client.join(&Ticket(b"ticket".to_vec())).unwrap();
        assert_eq!(client.receive(), Ok(()));
        now.set(limits::LET_IN_LIMIT.as_secs_f64() - 1.0);
        assert_eq!(client.receive(), Ok(()));
        now.set(limits::LET_IN_LIMIT.as_secs_f64() + 1.0);
        assert_eq!(client.receive(), Err(limits::NOT_LET_IN.to_owned()));
    }
}
