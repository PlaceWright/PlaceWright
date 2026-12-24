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
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use placewright_character::Follower;
use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::made::Made;
use placewright_core::ownership::Ownership;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_players::remote;
use placewright_replication::close;
use placewright_replication::{
    tracks_differ, Applied, Change, Interpolator, Mirror, Movement, NetId, ToClient, ToServer,
    TrackReport,
};
use placewright_roles::{GameId, PlaceId, Ticket};
use placewright_script::{
    Here, OutputLevel, OutputSink, Runtime, TrackMirror, DEFAULT_SCRIPT_TIMEOUT,
};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::interface::attach_interface;
use placewright_starter::starter;
use placewright_transport::{Channel, Connection, ConnectionState, MessageConnection};

use placewright_simulation as simulation;
pub use placewright_simulation::animations::AnimationFeed;
use placewright_simulation::tracks;
use placewright_transport::close as transport_close;

mod fonts;
pub mod limits;
mod parts;
mod remotes;
mod smooth;
pub mod sound;
mod teleports;

pub use fonts::FontFeed;
pub use placewright_simulation::MeshFeed;
pub use sound::Sounds;
pub use teleports::Departure;

pub struct Client {
    pub runtime: Runtime,
    /// Where the runtime's output goes, which the client's own warnings share.
    sink: Rc<dyn OutputSink>,
    connection: Box<dyn Connection>,
    mirror: Mirror,
    /// The changes of a list that has not wholly arrived.
    waiting: Vec<Change>,
    player: Option<InstanceId>,
    /// The states the characters this client moves entered, since they were last
    /// told.
    entered: simulation::Entered,
    /// The physics world its steps run.
    world: simulation::World,
    /// Who builds the terrain's body, and whether it has been built whole yet.
    ground: Ground,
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
    /// The root part of the client's own character and where it was before the last
    /// step ran.
    before_step: Option<(InstanceId, [f32; 3])>,
    /// The parts of the client's own character that are shown between two steps:
    /// each with where the simulation has it and where it is shown.
    shown_between: Vec<(InstanceId, CFrame, CFrame)>,
    /// What brings the interface's fonts, if the host gave it anything.
    fonts: Option<FontFeed>,
    /// What brings the game's own animations.
    animations: AnimationFeed,
    /// What brings the meshes parts collide as, if the host gave it anything.
    meshes: Option<MeshFeed>,
    /// What the client's sounds are heard through, if the host gave it anything.
    sounds: Option<Sounds>,
    /// What the player brought from the server it was teleported from, until the scripts
    /// are given it.
    luggage: Option<teleports::Luggage>,
    /// Where the server has said the player goes next.
    departure: Option<Departure>,
}

/// A character that moved further than this in one step, in studs, was put somewhere
/// and did not travel: it is shown where it is.
const FURTHEST_STEP: f32 = 20.0;

/// How many seconds the flash at the death of the client's own character takes to
/// come, and then to go.
const FLASH_IN_SECONDS: f64 = 0.1;
const FLASH_OUT_SECONDS: f64 = 0.5;

/// What the client says of its own character in one frame, and of the `Humanoid`s of
/// the others it simulates.
struct Said {
    movement: Option<Movement>,
    humanoids: Vec<(NetId, u32)>,
    tracks: Option<(NetId, Vec<TrackReport>)>,
}

/// Who builds the body of the client's terrain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    /// The steps, as a game server's do: the host has not asked to.
    Steps,
    /// The host, and it has not yet been built whole.
    Building,
    /// The host, and it has been built whole once.
    Built,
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
        let clock: Rc<dyn Fn() -> f64> = Rc::new(clock);
        {
            let clock = Rc::clone(&clock);
            runtime.set_clock(move || clock());
        }
        runtime.set_script_timeout(DEFAULT_SCRIPT_TIMEOUT);
        // The tree is the server's to decide; this side follows it.
        runtime.follow_server();
        runtime.feed_animations();
        runtime.carry_remotes();
        runtime.carry_teleports();
        // A client moves its own player's character, and those the server gives it
        // that are no player's.
        let (entered, world) = simulation::attach_client(&runtime, |model, character| {
            let owner = simulation::player_of(model, character);
            match owner {
                Some(owner) => Some(owner) == simulation::local_player(model),
                None => Ownership::of(model).is_some_and(|owners| owners.is_given(character)),
            }
        });
        Ok(Client {
            runtime,
            sink,
            connection,
            mirror,
            waiting: Vec::new(),
            player: None,
            entered,
            world,
            ground: Ground::Steps,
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
            before_step: None,
            shown_between: Vec::new(),
            fonts: None,
            animations: AnimationFeed::default(),
            meshes: None,
            sounds: None,
            luggage: None,
            departure: None,
        })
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

    /// How many instances the server has told of.
    pub fn replicated(&self) -> usize {
        self.mirror.len()
    }

    /// One frame of the client, the same in every host: takes what the server sent,
    /// runs `steps` simulation steps (none while it [holds them](Self::holds_steps)),
    /// tells the server where they put the client's own character, runs the render
    /// step for `passed` seconds of real time, then [plays the sounds](Self::play_sounds)
    /// that changed.
    /// The host draws after it, from the tree as the render step left it. Fails once
    /// the connection has closed.
    pub fn frame(&mut self, steps: u32, passed: f64) -> Result<(), String> {
        let steps = if self.holds_steps() { 0 } else { steps };
        self.settle();
        let talked = self.receive();
        for _ in 0..steps {
            self.before_step = self.own_root();
            // An explosion the server told of has gone off there.
            let mirror = &self.mirror;
            simulation::step(&self.runtime, &|id| mirror.name(id).is_none());
        }
        talked.and_then(|()| self.send())?;
        self.show_between();
        self.load_fonts();
        self.animations.run(&self.runtime, (self.clock)());
        self.runtime.render_step(passed);
        self.send_remotes()?;
        self.play_sounds();
        self.dead_for = match (self.is_dead(), self.dead_for) {
            (true, Some(seconds)) => Some(seconds + passed),
            (true, None) => Some(0.0),
            (false, _) => None,
        };
        self.leave_if_kicked()
    }

    /// Builds the body of the terrain the server has sent so far, which the steps
    /// stand characters on and cast rays through, for as long as `more` says so,
    /// asked before each chunk. Returns how many chunks still wait; one that waits
    /// has no ground yet.
    ///
    /// A large terrain takes seconds to build, so a host spreads it over its frames
    /// under a budget of its own clock, calling this before each
    /// [`frame`](Self::frame). From its first call the building is the host's, and
    /// until the terrain has first been built whole a frame runs no steps: the world
    /// stands still, under the loading screen, rather than a character falling
    /// through ground that is not there yet. A host that never calls it has the steps
    /// build the terrain, as a game server's do.
    pub fn build_terrain(&mut self, more: &mut dyn FnMut() -> bool) -> usize {
        let waiting = {
            let model = self.runtime.model().borrow();
            let mut world = self.world.borrow_mut();
            if self.ground == Ground::Steps {
                world.leave_terrain_to_host();
                self.ground = Ground::Building;
            }
            world.build_terrain(&model, more)
        };
        if self.ground == Ground::Building
            && waiting == 0
            && self.world.borrow().terrain_chunk_builds() > 0
        {
            self.ground = Ground::Built;
        }
        waiting
    }

    /// How many chunks of the terrain's body wait to be built, as of the last
    /// [`build_terrain`](Self::build_terrain) or step.
    pub fn terrain_waiting(&self) -> usize {
        self.world.borrow().terrain_chunks_waiting()
    }

    /// Whether frames run no steps because the terrain's body has not yet been
    /// built whole; see [`build_terrain`](Self::build_terrain).
    pub fn holds_steps(&self) -> bool {
        self.ground == Ground::Building && self.terrain_waiting() > 0
    }

    /// Gives the client the pack its interface's fonts come from. The host does it at
    /// startup. A client given nothing lays words out and has no letters to draw.
    pub fn set_fonts(&mut self, fonts: FontFeed) {
        self.fonts = Some(fonts);
    }

    /// Gives the client the pack the meshes its parts collide as come from. The host does
    /// it at startup. A client given nothing has them collide as their boxes.
    pub fn set_meshes(&mut self, meshes: MeshFeed) {
        self.meshes = Some(meshes);
    }

    /// Asks for the meshes parts collide as and takes one that has come.
    /// [`receive`](Self::receive) does it, before the frame's steps.
    fn load_meshes(&mut self) {
        let warning = self.meshes.as_mut().and_then(|meshes| {
            let model = self.runtime.model().borrow();
            meshes.run(&model, &self.world, (self.clock)())
        });
        if let Some(warning) = warning {
            self.warn(&warning);
        }
    }

    /// Asks for the fonts the interface needs and takes those that have come.
    /// [`frame`](Self::frame) does it before the render step, which lays out the words
    /// that waited for them.
    pub fn load_fonts(&mut self) {
        let Some(fonts) = self.fonts.as_mut() else {
            return;
        };
        let warnings = fonts.run(&mut self.runtime.gui(), (self.clock)());
        for warning in warnings {
            self.warn(&warning);
        }
    }

    /// Gives the client the pack the game's own animations come from. The host does it at
    /// startup, before the client's scripts start. A client given nothing has the
    /// engine's own alone.
    pub fn set_animations(&mut self, animations: AnimationFeed) {
        self.animations = animations;
    }

    /// Whether the game has the default loading screen taken away before the world is
    /// ready: a script called `ReplicatedFirst:RemoveDefaultLoadingScreen`, the player
    /// brought an interface to show on the way from another place, or there is
    /// something in `ReplicatedFirst` and the player was let in more than
    /// [`limits::OWN_SCREEN_AFTER`] ago, `waited` being how long.
    pub fn removes_loading_screen(&self, waited: f64) -> bool {
        self.runtime.loading_screen_removed()
            || self.runtime.shows_arriving_gui()
            || waited > limits::OWN_SCREEN_AFTER && {
                let model = self.runtime.model().borrow();
                let first = model.service("ReplicatedFirst");
                first.is_some_and(|first| model.children(first).is_ok_and(|c| !c.is_empty()))
            }
    }

    /// Whether a font the interface needs has not come yet.
    pub fn waits_for_fonts(&self) -> bool {
        self.fonts.as_ref().is_some_and(|fonts| fonts.pending() > 0)
    }

    /// Gives the client what its sounds are heard through: the clips come from the
    /// game's pack and play on the host's output. The host does it at startup, before
    /// the client's scripts start. A client given nothing keeps its sounds' state and
    /// plays none.
    pub fn set_sounds(&mut self, sounds: Sounds) {
        self.runtime.hear_sounds();
        self.sounds = Some(sounds);
    }

    /// What scripts asked of effects since the last time, for whatever shows them.
    pub fn take_effect_commands(&self) -> Vec<placewright_core::effects::EffectCommand> {
        self.runtime.take_effect_commands()
    }

    /// Hands what the runtime asked of its sounds since the last frame to the output,
    /// and tells the runtime of each clip that has come. [`frame`](Self::frame) does
    /// it last; a host that runs a frame's parts itself calls it after the render
    /// step.
    pub fn play_sounds(&mut self) {
        let Some(sounds) = self.sounds.as_mut() else {
            return;
        };
        let commands = self.runtime.take_sound_commands();
        let turn = sounds.run(commands, (self.clock)());
        for (content, seconds) in turn.loaded {
            self.runtime.sound_loaded(&content, seconds);
        }
        for warning in turn.warnings {
            self.warn(&warning);
        }
    }

    /// The flash at the death of the client's own character, from 0, none, to 1: it
    /// comes as the character's `Humanoid` dies and is gone again a moment later. The
    /// host lays its red over the picture by it.
    pub fn dying(&self) -> f32 {
        let Some(seconds) = self.dead_for else {
            return 0.0;
        };
        let coming = seconds / FLASH_IN_SECONDS;
        let going = 1.0 - (seconds - FLASH_IN_SECONDS) / FLASH_OUT_SECONDS;
        coming.min(going).clamp(0.0, 1.0) as f32
    }

    /// Says how far the coming frame is into the step that is not yet due, from 0,
    /// the last step has only just run, to 1, the next is due. The frame then shows
    /// the client's own character that far from where it was before its last step
    /// to where that step put it, so that a display faster than the steps shows it
    /// moving evenly. Until it is said, a frame shows the character where it is.
    pub fn set_into_next(&mut self, into_next: f64) {
        self.into_next = into_next.clamp(0.0, 1.0);
    }

    /// The client's own character and its `Humanoid`, dead or alive.
    fn own_humanoid(&self, model: &DataModel) -> Option<(InstanceId, InstanceId)> {
        let character = model.read(self.player?).instance("Character")?;
        let humanoid = model
            .find_first_child_of_class(character, HUMANOID)
            .ok()??;
        Some((character, humanoid))
    }

    /// As [`own_humanoid`](Self::own_humanoid), if it lives.
    fn own_living(&self, model: &DataModel) -> Option<(InstanceId, InstanceId)> {
        self.own_humanoid(model)
            .filter(|(_, humanoid)| humanoid::state(model, *humanoid) != HumanoidState::Dead)
    }

    /// The client's own character, if it lives: the model and its root part.
    fn own_character(&self) -> Option<(InstanceId, InstanceId)> {
        let model = self.runtime.model().borrow();
        let (character, _) = self.own_living(&model)?;
        let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
        Some((character, root))
    }

    /// The root part of the client's own character and where it is.
    fn own_root(&self) -> Option<(InstanceId, [f32; 3])> {
        let (_, root) = self.own_character()?;
        let at = self.runtime.model().borrow().read(root).cframe("CFrame")?;
        Some((root, at.position))
    }

    /// The client's own character, and how far back towards where it was before the last
    /// step it is shown: by the share of the step that has not passed yet.
    fn shown_back(&self) -> Option<(InstanceId, [f32; 3])> {
        if self.into_next >= 1.0 {
            return None;
        }
        let (character, root) = self.own_character()?;
        let (before, was) = self.before_step?;
        if root != before {
            return None;
        }
        let model = self.runtime.model().borrow();
        let now = model.read(root).cframe("CFrame")?;
        let back = 1.0 - self.into_next as f32;
        let offset = [0, 1, 2].map(|axis| (was[axis] - now.position[axis]) * back);
        let far = offset.iter().map(|n| n * n).sum::<f32>().sqrt();
        (far > 0.0 && far <= FURTHEST_STEP).then_some((character, offset))
    }

    /// Moves the parts of the client's own character back towards where they were
    /// before the last step, and puts what is welded to any character where it is held
    /// now: the server's word of a welded part outside its character comes between
    /// steps, from where the server has them. The render step and the picture see them
    /// there; [`settle`](Self::settle) puts them back before anything else does.
    fn show_between(&mut self) {
        let mut shown: BTreeMap<InstanceId, CFrame> = BTreeMap::new();
        let back = self.shown_back();
        let mut model = self.runtime.model().borrow_mut();
        if let Some((character, offset)) = back {
            for part in model.descendants(character).unwrap_or_default() {
                if !model.read(part).is("BasePart") {
                    continue;
                }
                if let Some(at) = model.read(part).cframe("CFrame") {
                    let p = at.position;
                    let place = [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]];
                    shown.insert(part, at.with_position(place));
                }
            }
        }
        for (from, part, offset) in self.world.borrow().hanging() {
            if shown.contains_key(part) {
                continue;
            }
            let led = shown.get(from).copied();
            if let Some(from) = led.or_else(|| model.read(*from).cframe("CFrame")) {
                shown.insert(*part, from.times(offset));
            }
        }
        for (part, place) in shown {
            let Some(at) = model.read(part).cframe("CFrame") else {
                continue;
            };
            if at != place
                && model
                    .set_quietly(part, "CFrame", Value::CFrame(place))
                    .is_ok()
            {
                self.shown_between.push((part, at, place));
            }
        }
    }

    /// Puts the parts [`show_between`](Self::show_between) moved back where the
    /// simulation has them. One that a script moved meanwhile keeps the move.
    fn settle(&mut self) {
        if self.shown_between.is_empty() {
            return;
        }
        let mut model = self.runtime.model().borrow_mut();
        for (part, at, shown) in self.shown_between.drain(..) {
            let Some(now) = model.read(part).cframe("CFrame") else {
                continue;
            };
            let settled = if now == shown {
                at
            } else {
                // Moved or turned in the render step: the same change, from where
                // the simulation had the part.
                let moved = [0, 1, 2].map(|axis| now.position[axis] - shown.position[axis]);
                let p = at.position;
                now.with_position([p[0] + moved[0], p[1] + moved[1], p[2] + moved[2]])
            };
            let _ = model.set_quietly(part, "CFrame", Value::CFrame(settled));
        }
    }

    /// Whether the client's own player has a character whose `Humanoid` is dead.
    fn is_dead(&self) -> bool {
        let model = self.runtime.model().borrow();
        self.own_humanoid(&model).is_some_and(|(_, humanoid)| {
            let health = model.read(humanoid).any_number("Health");
            humanoid::state(&model, humanoid) == HumanoidState::Dead
                || health.is_some_and(|health| health <= 0.0)
        })
    }

    fn warn(&self, text: &str) {
        self.sink
            .output(OutputLevel::Warn, &format!("client: {text}"));
    }

    /// Takes everything the server has sent and applies it to the tree, then lets
    /// the scripts hear of it. Fails once the connection has closed.
    pub fn receive(&mut self) -> Result<(), String> {
        let mut applied = false;
        let now = self.runtime.time();
        while let Some(message) = self
            .connection
            .recv_message::<ToClient>(Channel::Reliable)
            .or_else(|| {
                self.connection
                    .recv_message::<ToClient>(Channel::Unreliable)
            })
        {
            match message {
                Ok(ToClient::Changes { changes, last }) => {
                    self.waiting.extend(changes);
                    if last {
                        let later = self.apply(now);
                        if !later.is_empty() {
                            // The scripts hear of the new players before their
                            // characters, as on Roblox, where a character is added
                            // after its player: a `CharacterAdded` connected in
                            // `PlayerAdded` hears the first.
                            self.runtime.deliver();
                            let mut model = self.runtime.model().borrow_mut();
                            for (player, old) in later {
                                remote::property_set(&mut model, player, "Character", &old);
                            }
                        }
                        applied = true;
                    }
                }
                Ok(ToClient::Teleport(word)) => {
                    self.teleport_told(word);
                    applied = true;
                }
                Ok(ToClient::LocalPlayer { player, server }) => {
                    self.runtime.set_here(&Here {
                        job: server.job,
                        game: GameId(server.game),
                        place: PlaceId(server.place),
                        private_server: server.private_server,
                    });
                    if !server.arrived {
                        self.luggage = None;
                    }
                    let Some(player) = self.mirror.instance(player) else {
                        return Err("the game server named a player it never sent".to_owned());
                    };
                    remote::set_local_player(&mut self.runtime.model().borrow_mut(), player)
                        .map_err(|error| error.to_string())?;
                    self.player = Some(player);
                    applied = true;
                }
                Ok(ToClient::Correct {
                    correction,
                    root,
                    cframe,
                }) => {
                    // The server moved the character, or would not have it where this
                    // side said: it goes where the server has it, as if a script had
                    // moved it, and what was said before is stale.
                    self.correction = correction;
                    self.told_movement = None;
                    if let Some(root) = self.mirror.instance(root) {
                        let mut model = self.runtime.model().borrow_mut();
                        let _ = model.set(root, "CFrame", Value::CFrame(cframe));
                    }
                    applied = true;
                }
                Ok(ToClient::Moved(movement)) => {
                    let remote = self.remotes.entry(movement.root).or_default();
                    remote.push(&movement, now);
                }
                Ok(ToClient::States { humanoid, states }) => {
                    if let Some(humanoid) = self.mirror.instance(humanoid) {
                        self.follow_states(humanoid, &states);
                    }
                    applied = true;
                }
                Ok(ToClient::Animation { animator, tracks }) => {
                    if let Some(animator) = self.mirror.instance(animator) {
                        let tracks: Vec<TrackMirror> = tracks.iter().map(tracks::mirror).collect();
                        self.runtime.mirror_tracks(animator, &tracks);
                    }
                    applied = true;
                }
                Ok(ToClient::Terrain { terrain, chunks }) => {
                    let model = self.runtime.model().borrow();
                    if !self.mirror.apply_terrain(&model, terrain, &chunks) {
                        drop(model);
                        self.warn("terrain from the server was dropped");
                    }
                }
                Ok(ToClient::Remote(call)) => {
                    self.remote_arrived(call);
                    applied = true;
                }
                Ok(ToClient::Own {
                    group,
                    epoch,
                    parts,
                }) => self.own(group, epoch, parts),
                Ok(ToClient::Disown { group }) => self.disown(group),
                Ok(ToClient::Made { name, bytes }) => {
                    let model = self.runtime.model().borrow();
                    Made::of(&model).told(&model, &name, bytes);
                }
                Ok(ToClient::Clock { time }) => self.smooth.set_time(time),
                Ok(ToClient::Ping { seconds, time }) => {
                    // It was half the way there and back on its way here.
                    let on_its_way = f64::from(seconds) / 2.0;
                    self.runtime.hear_server_time(time + on_its_way);
                    if let Some(player) = self.player {
                        self.runtime.set_ping(player, f64::from(seconds));
                    }
                }
                Err(error) => self.warn(&format!("a message was dropped: {error}")),
            }
        }
        applied |= self.pose_remotes(now);
        {
            let mut model = self.runtime.model().borrow_mut();
            applied |= self.smooth.pose(&mut model, &self.mirror, now);
        }
        if applied {
            self.runtime.deliver();
        }
        self.load_meshes();
        if self.player.is_some() {
            self.join_sent = None;
        }
        match self.connection.state() {
            // Its reason says it all, in the same words the coordinator uses.
            ConnectionState::Closed(info)
                if matches!(
                    info.code,
                    close::BUILD_MISMATCH
                        | close::SHUT_DOWN
                        | close::JOINED_ELSEWHERE
                        | close::KICKED
                        | close::FULL
                ) =>
            {
                Err(info.reason.clone())
            }
            ConnectionState::Closed(info)
                if self.player.is_none()
                    && matches!(
                        info.code,
                        transport_close::UNREACHABLE
                            | transport_close::HANDSHAKE_FAILED
                            | transport_close::TIMED_OUT
                    ) =>
            {
                Err(limits::cannot_connect(&info.reason))
            }
            ConnectionState::Closed(info) if self.player.is_none() && info.code == 0 => Err(
                "The game server closed the connection before letting you in. Try joining again."
                    .to_owned(),
            ),
            ConnectionState::Closed(info) if self.player.is_none() => Err(format!(
                "the game server refused the join: {} (code {}). Try joining again.",
                info.reason, info.code
            )),
            ConnectionState::Closed(info) if info.code == 0 => {
                Err(limits::lost("the game server closed the connection"))
            }
            ConnectionState::Closed(info) => Err(limits::lost(&format!(
                "{} (code {})",
                info.reason, info.code
            ))),
            _ => match self.join_sent {
                Some(sent) if (self.clock)() - sent > limits::LET_IN_LIMIT.as_secs_f64() => {
                    Err(limits::NOT_LET_IN.to_owned())
                }
                _ => Ok(()),
            },
        }
    }

    /// Puts the `Humanoid` of another player's character through the states the
    /// server said it entered, in order, firing what its controller would. Death is
    /// this side's to see from the health it is told.
    fn follow_states(&mut self, humanoid: InstanceId, states: &[u32]) {
        let mut model = self.runtime.model().borrow_mut();
        for state in states.iter().filter_map(|n| HumanoidState::from_number(*n)) {
            let old = humanoid::state(&model, humanoid);
            if old == HumanoidState::Dead {
                break;
            }
            if state == HumanoidState::Dead || state == old {
                continue;
            }
            humanoid::set_state(&mut model, humanoid, state);
            self.followers.entered(&mut model, humanoid, old, state);
        }
    }

    /// Puts the root part of each other player's living character where its
    /// movements say it was a moment ago, by the server's clock, at the client's
    /// clock `now`; the rest of it follows from its joints and the tracks that play.
    /// Forgets the characters that are gone or dead. Returns whether any was put.
    fn pose_remotes(&mut self, now: f64) -> bool {
        if self.remotes.is_empty() {
            return false;
        }
        let mut model = self.runtime.model().borrow_mut();
        let (mirror, followers) = (&self.mirror, &mut self.followers);
        self.remotes.retain(|root, remote| {
            let Some(root) = mirror.instance(*root) else {
                return false;
            };
            let Ok(Some(character)) = model.parent(root) else {
                return false;
            };
            let humanoid = model
                .find_first_child_of_class(character, HUMANOID)
                .ok()
                .flatten();
            if humanoid.is_some_and(|h| humanoid::state(&model, h) == HumanoidState::Dead) {
                return false;
            }
            // One in a seat is where this side has the seat.
            let seated = humanoid.and_then(|h| humanoid::seated_frame(&model, h, root));
            if let Some((cframe, velocity)) = remote.at(now).filter(|_| seated.is_none()) {
                // As the simulation moves a part: no event.
                let _ = model.set_quietly(root, "CFrame", Value::CFrame(cframe));
                let velocity_value = Value::Vector3(velocity);
                let _ = model.set_quietly(root, humanoid::ROOT_VELOCITY, velocity_value);
                if let Some(humanoid) = humanoid {
                    followers.moved(&mut model, humanoid, velocity);
                }
            }
            true
        });
        followers.forget_gone(&model);
        !self.remotes.is_empty()
    }

    /// Applies a whole list of changes, and fires the signals of players and
    /// characters that the tree itself does not. The character of a player made in
    /// this list is not announced: it is returned, with what `Character` read before,
    /// for the caller to announce once `PlayerAdded` has been heard.
    fn apply(&mut self, now: f64) -> Vec<(InstanceId, Value)> {
        let mut model = self.runtime.model().borrow_mut();
        let mut made = std::collections::HashSet::new();
        let mut later = Vec::new();
        for change in std::mem::take(&mut self.waiting) {
            if let Change::Remove { id } = &change {
                if let Some(instance) = self.mirror.instance(*id) {
                    remote::removing(&mut model, instance);
                }
            }
            let owned = |part| self.parts.owns(part);
            let kept = (self.smooth).keep(&mut model, &self.mirror, &made, owned, change);
            let Some(change) = kept else {
                continue;
            };
            match self.mirror.apply(&mut model, change) {
                Ok(Applied::Parented { id, parent }) => remote::parented(&mut model, id, parent),
                Ok(Applied::Set { id, property, old }) => {
                    if property == "Character" && made.contains(&id) {
                        later.push((id, old));
                    } else {
                        remote::property_set(&mut model, id, &property, &old);
                    }
                }
                Ok(Applied::Created(id)) => {
                    made.insert(id);
                }
                Ok(Applied::Removed(_)) => {}
                Err(error) => self.warn(&error.to_string()),
            }
        }
        self.smooth.finish(&mut model, &self.mirror, now);
        later
    }

    /// Puts this build's copy of the wanted default scripts into the place and into
    /// the player and its characters, copies the interface of `StarterGui` for the
    /// player's characters, and starts the player's client scripts. The
    /// server must have said which player is the client's. Everything else the
    /// starter containers give a player was copied by the server, and arrived.
    pub fn start_scripts(&mut self, wanted: Wanted) -> Result<(), String> {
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
        runtime.start_client_scripts(player);
        Ok(())
    }

    /// Tells the server what the client's simulation did to its own character since
    /// it was last told, once a frame after its steps:
    ///
    /// - where the root part is, how fast it moves and the `MoveDirection`, as a
    ///   datagram each frame it changed, and once on the reliable channel when it has
    ///   come to rest, so that the last word cannot be lost;
    /// - the states the `Humanoid` entered, its `FloorMaterial` and whether it
    ///   jumped, reliably, when there is something to say;
    /// - the tracks playing on its `Animator`, reliably, when one starts, stops or
    ///   changes;
    /// - what the player asks for its character, such as a tool in its hand, reliably.
    ///
    /// Where the loose parts it simulates are goes after it, and then what its scripts used
    /// of remotes.
    pub fn send(&mut self) -> Result<(), String> {
        let entered = std::mem::take(&mut *self.entered.borrow_mut());
        let said = self.read_own_character();
        let failed = |error| format!("cannot reach the game server: {error}");

        for request in self.runtime.take_requests() {
            let (what, about, numbers) = request.parts();
            let named = about.map(|about| self.mirror.name(about));
            // What the server has not made it knows nothing of.
            if named == Some(None) {
                continue;
            }
            let message = ToServer::Ask {
                what,
                about: named.flatten(),
                numbers,
            };
            self.connection
                .send_message(Channel::Reliable, &message)
                .map_err(failed)?;
        }

        if let Some(now) = said.movement {
            let unchanged = self.told_movement.is_some_and(|(told, _)| {
                (told.root, told.cframe, told.velocity, told.move_direction)
                    == (now.root, now.cframe, now.velocity, now.move_direction)
            });
            let correction = self.correction;
            let message = |sequence| {
                ToServer::Moved(Movement {
                    sequence,
                    correction,
                    ..now
                })
            };
            if !unchanged {
                self.sequence = self.sequence.wrapping_add(1);
                let channel = self
                    .connection
                    .send_datagram_message(&message(self.sequence))
                    .map_err(failed)?;
                self.told_movement = Some((now, channel == Channel::Reliable));
            } else if let Some((told, false)) = self.told_movement {
                // At rest: the last word again, where it cannot be lost. A copy of a
                // datagram that did arrive is dropped by its sequence number.
                self.connection
                    .send_message(Channel::Reliable, &message(self.sequence))
                    .map_err(failed)?;
                self.told_movement = Some((told, true));
            }
        }

        self.told_floors
            .retain(|told, _| said.humanoids.iter().any(|(humanoid, _)| humanoid == told));
        for (humanoid, floor) in said.humanoids {
            let own = self.mirror.instance(humanoid);
            let states: Vec<u32> = entered
                .iter()
                .filter(|(of, state)| Some(*of) == own && *state != HumanoidState::Dead)
                .map(|(_, state)| state.number())
                .collect();
            if !states.is_empty() || self.told_floors.get(&humanoid) != Some(&floor) {
                let jump = states.contains(&HumanoidState::Jumping.number());
                let message = ToServer::Humanoid {
                    humanoid,
                    states,
                    floor_material: floor,
                    jump,
                };
                self.connection
                    .send_message(Channel::Reliable, &message)
                    .map_err(failed)?;
                self.told_floors.insert(humanoid, floor);
            }
        }

        if let Some((animator, tracks)) = said.tracks {
            let differ = match &self.told_tracks {
                Some((told, before)) => *told != animator || tracks_differ(before, &tracks),
                None => true,
            };
            if differ {
                let message = ToServer::Animation {
                    animator,
                    tracks: tracks.clone(),
                };
                self.connection
                    .send_message(Channel::Reliable, &message)
                    .map_err(failed)?;
                self.told_tracks = Some((animator, tracks));
            }
        }
        self.send_parts()?;
        self.send_remotes()
    }

    /// Reads what there is to say of the client's own living character, and of the
    /// `Humanoid`s of the others it simulates.
    fn read_own_character(&self) -> Said {
        let mut said = Said {
            movement: None,
            humanoids: Vec::new(),
            tracks: None,
        };
        let animator = {
            let model = self.runtime.model().borrow();
            let own = self.own_living(&model);
            let humanoids = own.map(|(_, humanoid)| humanoid).into_iter();
            for humanoid in humanoids.chain(self.led_humanoids(&model)) {
                let floor = model.read(humanoid).item("FloorMaterial", 0);
                said.humanoids
                    .extend(self.mirror.name(humanoid).map(|name| (name, floor)));
            }
            let Some((character, humanoid)) = own else {
                return said;
            };
            let vector = |id, name| model.read(id).vector(name).unwrap_or_default();
            let root = model
                .find_first_child(character, ROOT_PART_NAME)
                .ok()
                .flatten();
            said.movement = root.and_then(|root| {
                let cframe = model.read(root).cframe("CFrame")?;
                Some(Movement {
                    sequence: 0,
                    correction: 0,
                    root: self.mirror.name(root)?,
                    cframe,
                    velocity: vector(root, humanoid::ROOT_VELOCITY),
                    move_direction: vector(humanoid, "MoveDirection"),
                })
            });
            let animator = model.find_first_child_of_class(humanoid, "Animator");
            animator.ok().flatten()
        };
        said.tracks = animator.and_then(|animator| {
            let name = self.mirror.name(animator)?;
            let playing = self.runtime.own_animator_tracks(animator);
            Some((name, playing.iter().map(tracks::report).collect()))
        });
        said
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use placewright_transport::{Connector, Listener, LoopbackNetwork};

    use super::*;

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
