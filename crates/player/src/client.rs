//! A client: its own runtime over its own tree, which starts with its camera alone
//! and is filled from what the game server sends. This is the one place that decides its runtime
//! has a local player.
//!
//! It shares nothing with the game server. It is handed a connection, and from then
//! on everything it knows of the game arrived on it as a message.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_players::remote;
use placewright_replication::{
    Applied, Change, Mirror, Movement, NetId, ToClient, ToServer, TrackReport,
};
use placewright_roles::Ticket;
use placewright_script::{OutputSink, Priority, Runtime, TrackMirror, DEFAULT_SCRIPT_TIMEOUT};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;
use placewright_transport::{Channel, Connection, ConnectionState, MessageConnection};

use crate::simulation;

pub struct Client {
    pub runtime: Runtime,
    connection: Box<dyn Connection>,
    mirror: Mirror,
    /// The changes of a list that has not wholly arrived.
    waiting: Vec<Change>,
    player: Option<InstanceId>,
    /// The states the characters this client moves entered, since they were last
    /// told.
    entered: simulation::Entered,
    /// The sequence number of the last movement told.
    sequence: u32,
    /// The last correction the server sent, which every movement names.
    correction: u32,
    /// The last movement told, and whether it has also gone on the reliable channel,
    /// as it does once the character comes to rest.
    told_movement: Option<(Movement, bool)>,
    /// The `FloorMaterial` last told, with the `Humanoid` it is of.
    told_floor: Option<(NetId, u32)>,
    /// The tracks last told, with the `Animator` they play on.
    told_tracks: Option<(NetId, Vec<TrackReport>)>,
}

/// The number of a priority on the wire: its place among them, lowest first.
fn priority_number(priority: Priority) -> u8 {
    Priority::ALL
        .iter()
        .position(|p| *p == priority)
        .unwrap_or_default() as u8
}

/// What a track is doing, as the server is told it.
fn report(track: &TrackMirror) -> TrackReport {
    TrackReport {
        key: track.key,
        animation: track.animation.clone(),
        playing: track.playing,
        looped: track.looped,
        priority: priority_number(track.priority),
        time: track.time as f32,
        speed: track.speed as f32,
        weight: track.weight as f32,
        target: track.target as f32,
        fade_rate: track.fade_rate as f32,
    }
}

/// Whether two lists of tracks differ in more than time passing: a track started,
/// stopped, changed speed or began a fade. The time and the weight move every step
/// and are told only with such a change.
fn tracks_differ(told: &[TrackReport], now: &[TrackReport]) -> bool {
    told.len() != now.len()
        || told.iter().zip(now).any(|(a, b)| {
            (a.key, &a.animation, a.playing, a.looped, a.priority)
                != (b.key, &b.animation, b.playing, b.looped, b.priority)
                || a.speed != b.speed
                || a.target != b.target
                || a.fade_rate != b.fade_rate
        })
}

/// What the client says of its own character in one frame.
struct Said {
    movement: Option<Movement>,
    humanoid: Option<(NetId, u32)>,
    tracks: Option<(NetId, Vec<TrackReport>)>,
}

fn warn(text: &str) {
    eprintln!("warning: client: {text}");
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
    /// seconds, for the script timeout.
    pub fn new(
        connection: Box<dyn Connection>,
        sink: impl OutputSink + 'static,
        clock: impl Fn() -> f64 + 'static,
    ) -> Result<Client, String> {
        let classes = Rc::new(placewright_classdata::class_db());
        let model = Rc::new(RefCell::new(DataModel::new(classes)));
        let runtime = Runtime::new(model, sink).map_err(|error| error.to_string())?;
        own_camera(&mut runtime.model().borrow_mut()).map_err(|error| error.to_string())?;
        let mut mirror = Mirror::new();
        mirror.set_other_coder(placewright_classdata::wire::decode_other);
        runtime.set_clock(clock);
        runtime.set_script_timeout(DEFAULT_SCRIPT_TIMEOUT);
        // The tree is the server's to decide; this side follows it.
        runtime.follow_server();
        // A client moves its own player's character and no other, and leaves loose
        // parts to the server.
        let entered = simulation::attach_client(&runtime, |model, character| {
            let owner = simulation::player_of(model, character);
            owner.is_some() && owner == simulation::local_player(model)
        });
        Ok(Client {
            runtime,
            connection,
            mirror,
            waiting: Vec::new(),
            player: None,
            entered,
            sequence: 0,
            correction: 0,
            told_movement: None,
            told_floor: None,
            told_tracks: None,
        })
    }

    /// Asks the server to let in whoever the coordinator's ticket names. The answer
    /// arrives with a later [`receive`](Self::receive): the place, and then the local
    /// player; or, for a ticket the server refuses, the connection's close.
    pub fn join(&mut self, ticket: &Ticket) -> Result<(), String> {
        let message = ToServer::Join {
            ticket: ticket.0.clone(),
        };
        self.connection
            .send_message(Channel::Reliable, &message)
            .map_err(|error| format!("cannot join the game server: {error}"))
    }

    /// The client's own `Player`, once the server has said which it is.
    pub fn local_player(&self) -> Option<InstanceId> {
        self.player
    }

    /// How many instances the server has told of.
    #[cfg(test)]
    pub fn replicated(&self) -> usize {
        self.mirror.len()
    }

    /// Takes everything the server has sent and applies it to the tree, then lets
    /// the scripts hear of it. Fails once the connection has closed.
    pub fn receive(&mut self) -> Result<(), String> {
        let mut applied = false;
        while let Some(message) = self.connection.recv_message::<ToClient>(Channel::Reliable) {
            match message {
                Ok(ToClient::Changes { changes, last }) => {
                    self.waiting.extend(changes);
                    if last {
                        self.apply();
                        applied = true;
                    }
                }
                Ok(ToClient::LocalPlayer { player }) => {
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
                Err(error) => warn(&format!("a message was dropped: {error}")),
            }
        }
        if applied {
            self.runtime.deliver();
        }
        match self.connection.state() {
            ConnectionState::Closed(info) if info.code == 0 => {
                Err("the game server closed the connection".to_owned())
            }
            ConnectionState::Closed(info) if self.player.is_none() => Err(format!(
                "the game server refused the join: {} (code {})",
                info.reason, info.code
            )),
            ConnectionState::Closed(info) => Err(format!(
                "the game server closed the connection: {} (code {})",
                info.reason, info.code
            )),
            _ => Ok(()),
        }
    }

    /// Applies a whole list of changes, and fires the signals of players and
    /// characters that the tree itself does not.
    fn apply(&mut self) {
        let mut model = self.runtime.model().borrow_mut();
        for change in std::mem::take(&mut self.waiting) {
            if let Change::Remove { id } = &change {
                if let Some(instance) = self.mirror.instance(*id) {
                    remote::removing(&mut model, instance);
                }
            }
            match self.mirror.apply(&mut model, change) {
                Ok(Applied::Parented { id, parent }) => remote::parented(&mut model, id, parent),
                Ok(Applied::Set { id, property, old }) => {
                    remote::property_set(&mut model, id, &property, &old);
                }
                Ok(Applied::Created(_) | Applied::Removed(_)) => {}
                Err(error) => warn(&error.to_string()),
            }
        }
    }

    /// Puts this build's copy of the wanted default scripts into the place and into
    /// the player and its characters, and starts the player's client scripts. The
    /// server must have said which player is the client's. Everything else the
    /// starter containers give a player was copied by the server, and arrived.
    pub fn start_scripts(&self, wanted: Wanted) -> Result<(), String> {
        let fail = |error: &dyn std::fmt::Display| format!("cannot start the client: {error}");
        let player = self
            .player
            .ok_or_else(|| fail(&"the game server has named no player"))?;
        let runtime = &self.runtime;
        defaults::install(&mut runtime.model().borrow_mut(), wanted)
            .map_err(|error| fail(&error))?;
        starter::attach_defaults(runtime.model(), player).map_err(|error| fail(&error))?;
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
    ///   changes.
    pub fn send(&mut self) -> Result<(), String> {
        let entered = std::mem::take(&mut *self.entered.borrow_mut());
        let said = self.read_own_character();
        let failed = |error| format!("cannot reach the game server: {error}");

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
                let message = message(self.sequence);
                let fits = encode_len(&message) <= self.connection.max_datagram_size();
                let channel = if fits {
                    Channel::Unreliable
                } else {
                    Channel::Reliable
                };
                self.connection
                    .send_message(channel, &message)
                    .map_err(failed)?;
                self.told_movement = Some((now, !fits));
            } else if let Some((told, false)) = self.told_movement {
                // At rest: the last word again, where it cannot be lost. A copy of a
                // datagram that did arrive is dropped by its sequence number.
                self.connection
                    .send_message(Channel::Reliable, &message(self.sequence))
                    .map_err(failed)?;
                self.told_movement = Some((told, true));
            }
        }

        if let Some((humanoid, floor)) = said.humanoid {
            let own = self.mirror.instance(humanoid);
            let states: Vec<u32> = entered
                .iter()
                .filter(|(of, state)| Some(*of) == own && *state != HumanoidState::Dead)
                .map(|(_, state)| state.number())
                .collect();
            if !states.is_empty() || self.told_floor != Some((humanoid, floor)) {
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
                self.told_floor = Some((humanoid, floor));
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
        Ok(())
    }

    /// Reads what there is to say of the client's own living character.
    fn read_own_character(&self) -> Said {
        let mut said = Said {
            movement: None,
            humanoid: None,
            tracks: None,
        };
        let animator = {
            let model = self.runtime.model().borrow();
            let character = self
                .player
                .and_then(|player| match model.get(player, "Character") {
                    Ok(Value::Instance(character)) => character,
                    _ => None,
                });
            let Some(character) = character else {
                return said;
            };
            let found = model.find_first_child_of_class(character, HUMANOID);
            let Some(humanoid) = found.ok().flatten() else {
                return said;
            };
            if humanoid::state(&model, humanoid) == HumanoidState::Dead {
                return said;
            }
            let vector = |id, name| match model.get(id, name) {
                Ok(Value::Vector3(vector)) => vector,
                _ => [0.0; 3],
            };
            let root = model
                .find_first_child(character, ROOT_PART_NAME)
                .ok()
                .flatten();
            said.movement = root.and_then(|root| {
                let Ok(Value::CFrame(cframe)) = model.get(root, "CFrame") else {
                    return None;
                };
                Some(Movement {
                    sequence: 0,
                    correction: 0,
                    root: self.mirror.name(root)?,
                    cframe,
                    velocity: vector(root, humanoid::ROOT_VELOCITY),
                    move_direction: vector(humanoid, "MoveDirection"),
                })
            });
            let floor = match model.get(humanoid, "FloorMaterial") {
                Ok(Value::Enum(item)) => item.value,
                _ => 0,
            };
            said.humanoid = self.mirror.name(humanoid).map(|name| (name, floor));
            let animator = model.find_first_child_of_class(humanoid, "Animator");
            animator.ok().flatten()
        };
        said.tracks = animator.and_then(|animator| {
            let name = self.mirror.name(animator)?;
            let tracks = self.runtime.animator_tracks(animator);
            Some((name, tracks.iter().map(report).collect()))
        });
        said
    }
}

/// The bytes a message takes as a frame.
fn encode_len(message: &ToServer) -> usize {
    placewright_transport::encode(message).map_or(usize::MAX, |frame| frame.len())
}
