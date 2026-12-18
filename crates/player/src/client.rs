//! A client: its own runtime over its own tree, which starts with its camera alone
//! and is filled from what the game server sends. This is the one place that decides its runtime
//! has a local player.
//!
//! It shares nothing with the game server. It is handed a connection, and from then
//! on everything it knows of the game arrived on it as a message.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::humanoid::{self, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_players::remote;
use placewright_replication::{Applied, Change, Mirror, NetId, ToClient, ToServer};
use placewright_roles::Ticket;
use placewright_script::{OutputSink, Runtime, DEFAULT_SCRIPT_TIMEOUT};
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
    /// Where the server was last told the character's root part is.
    told_place: Option<(NetId, CFrame)>,
    /// The state the server was last told the character's `Humanoid` is in.
    told_state: Option<(NetId, u32)>,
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
        // A client moves its own player's character and no other.
        simulation::attach(&runtime, |model, character| {
            let owner = simulation::player_of(model, character);
            owner.is_some() && owner == simulation::local_player(model)
        });
        Ok(Client {
            runtime,
            connection,
            mirror,
            waiting: Vec::new(),
            player: None,
            told_place: None,
            told_state: None,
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
    /// it was last told: where the root part is, and the state of the `Humanoid`.
    pub fn send(&mut self) -> Result<(), String> {
        let (moved, state) = {
            let model = self.runtime.model().borrow();
            let character = self
                .player
                .and_then(|player| match model.get(player, "Character") {
                    Ok(Value::Instance(character)) => character,
                    _ => None,
                });
            let named = |found: Option<InstanceId>| {
                let found = found?;
                Some((found, self.mirror.name(found)?))
            };
            let root = character.and_then(|c| model.find_first_child(c, ROOT_PART_NAME).ok()?);
            let moved = named(root).and_then(|(root, name)| match model.get(root, "CFrame") {
                Ok(Value::CFrame(cframe)) => Some((name, cframe)),
                _ => None,
            });
            let humanoid =
                character.and_then(|c| model.find_first_child_of_class(c, HUMANOID).ok()?);
            let state = named(humanoid)
                .map(|(humanoid, name)| (name, humanoid::state(&model, humanoid).number()));
            (moved, state)
        };
        let failed = |error| format!("cannot reach the game server: {error}");
        if let Some((part, cframe)) = moved.filter(|moved| self.told_place != Some(*moved)) {
            self.connection
                .send_message(Channel::Reliable, &ToServer::Moved { part, cframe })
                .map_err(failed)?;
            self.told_place = moved;
        }
        if let Some((humanoid, number)) = state.filter(|state| self.told_state != Some(*state)) {
            let message = ToServer::HumanoidState {
                humanoid,
                state: number,
            };
            self.connection
                .send_message(Channel::Reliable, &message)
                .map_err(failed)?;
            self.told_state = state;
        }
        Ok(())
    }
}
