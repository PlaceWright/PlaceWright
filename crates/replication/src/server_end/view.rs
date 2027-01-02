//! What one client has been told, and what it is still to be told.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID};
use placewright_core::streaming::StreamRequest;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::messages::made::ViewMade;
use crate::messages::message::{Change, ToClient};
use crate::messages::terrain::ViewTerrain;
use crate::messages::wire::NetId;
use crate::server_end::bodies::Motions;
use crate::server_end::distant;
use crate::server_end::foci::Foci;
use crate::server_end::ownership::Owned;
use crate::server_end::pushes::Pushes;
use crate::server_end::remote::ViewStreams;
use crate::server_end::streaming::ViewUnits;

/// The properties that refer to an instance.
pub(super) type Holders = HashSet<(InstanceId, Rc<str>)>;

/// What one client was told of one instance.
#[derive(Debug)]
pub(super) struct Told {
    pub(super) net: NetId,
    /// The parent it was last put under; none for a service.
    pub(super) parent: Option<InstanceId>,
}

/// What one client has been told, what it is still to be told, and which player is
/// its own.
#[derive(Debug, Default)]
pub struct ClientView {
    pub(super) told: HashMap<InstanceId, Told>,
    /// Whether the client has been given the tree.
    pub(super) joined: bool,
    /// The instances that moved since the client was last told, oldest first.
    pub(super) moved: Vec<InstanceId>,
    pub(super) moved_seen: HashSet<InstanceId>,
    /// The properties set since the client was last told, oldest first.
    pub(super) sets: Vec<(InstanceId, Rc<str>)>,
    pub(super) sets_seen: HashSet<(InstanceId, Rc<str>)>,
    /// The characters whose [shared script](crate::server_end::shared) was taken out of them
    /// while the client had its own.
    pub(super) taken: Vec<InstanceId>,
    /// For an instance the client does not have: the properties it was told as a
    /// reference to none because they refer to it.
    pub(super) unresolved: HashMap<InstanceId, Holders>,
    /// The tree's `moves` when those destroyed were last let go of there: with nothing
    /// moved since, none more is.
    pub(super) unresolved_as_of: Option<u64>,
    /// The same of those it has, in a place that streams.
    pub(super) referring: HashMap<InstanceId, Holders>,
    /// What it had and has streamed out, which it may still keep aside.
    pub(super) out: HashMap<InstanceId, Told>,
    /// What it has of a place that streams, the points it is streamed around, and how far
    /// from them, if it is short of memory.
    pub(super) units: ViewUnits,
    pub(super) foci: Foci,
    /// What it was told stands for the models it does not have.
    pub(super) distant: distant::Told,
    pub(super) limit: Option<f32>,
    /// What the client itself said a property is, which it is not told back.
    pub(super) echo: HashMap<(InstanceId, Rc<str>), Value>,
    pub(super) player: Option<InstanceId>,
    /// The sequence number of the last movement the client said that was not
    /// dropped.
    pub(super) last_sequence: Option<u32>,
    /// When the last movement was taken, by the server's clock.
    pub(super) last_taken: Option<f64>,
    /// How many times the client has been put back.
    pub(super) correction: u32,
    /// The root part of the client's character and where the client last agreed it
    /// is. The server moved it if it is anywhere else.
    pub(super) placed: Option<(InstanceId, CFrame)>,
    /// Whether a movement was refused since the client was last put back.
    pub(super) refused: bool,
    /// What it was told of the characters it does not own.
    pub(crate) streams: ViewStreams,
    /// The loose parts it simulates.
    pub(crate) owned: Owned,
    /// What it holds of the terrain while the place streams.
    pub(super) terrain: ViewTerrain,
    /// What it was told of how the bodies move that it does not simulate.
    pub(super) motions: Motions,
    /// What it was told of how hard the movers push those bodies.
    pub(super) pushes: Pushes,
    made: ViewMade,
    /// Whether this view is of the whole tree, as the server itself holds it: every
    /// service, every instance and every property. No client is given one; the
    /// packager writes a baked place with it, and a tool beside a running game tells of
    /// that game with it.
    pub(super) whole: bool,
}

impl ClientView {
    /// The meshes the running game made that `changes` are the first to name, to be sent
    /// before them, and those the client is to forget.
    pub fn made_before(&mut self, model: &DataModel, changes: &[Change]) -> Vec<ToClient> {
        self.made.before(model, changes)
    }

    /// The same for a use of a remote.
    pub fn made_before_remote(
        &mut self,
        model: &DataModel,
        message: &placewright_core::remote::RemoteMessage,
    ) -> Vec<ToClient> {
        self.made.before_remote(model, message)
    }

    /// A client that has been told nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// A view of the whole tree, told nothing yet: given the tree, it is told every
    /// service, instance and property, server scripts' sources among them. It is for
    /// writing a place down whole, or for a tool, and never for a client.
    pub fn whole() -> Self {
        ClientView {
            whole: true,
            ..Self::default()
        }
    }

    /// Says which `Player` is this client's. The client owns that player's character:
    /// it simulates it, and its word moves it. It is also the one client told of
    /// that player's `PlayerGui`, `PlayerScripts` and `Backpack`, so this is said
    /// before the client is given the tree.
    pub fn set_player(&mut self, player: InstanceId) {
        self.player = Some(player);
    }

    /// The client's player, if it has joined.
    pub fn player(&self) -> Option<InstanceId> {
        self.player
    }

    /// Asks that the terrain around a point be streamed to the client until a time
    /// by the server's clock, as well as the terrain around its focus, as
    /// `Player:RequestStreamAroundAsync` does. It does nothing while the place does
    /// not stream, since the client then holds all of the terrain.
    pub fn request_stream_around(&mut self, position: [f32; 3], until: f64) {
        self.foci.request_until(position, until);
    }

    /// A script of the server asked with `Player:RequestStreamAroundAsync` for what is
    /// round a point to be streamed. It is told once the client has it.
    pub fn stream_around(&mut self, asked: StreamRequest) {
        self.foci.request(asked);
    }

    /// The same, asked by the client under a number of its own, which
    /// [`streamed`](crate::Replicator::streamed) answers with.
    pub fn stream_around_for_client(&mut self, position: [f32; 3], number: u32) {
        self.foci.request_for_client(position, number);
    }

    /// Takes the client's word for whether its game stands still, as
    /// `Player.GameplayPaused`.
    pub fn accept_paused(&mut self, model: &mut DataModel, paused: bool) {
        let Some(player) = self.player else {
            return;
        };
        let (name, value) = ("GameplayPaused", Value::Bool(paused));
        if model.set_unchecked(player, name, value.clone()).is_ok() {
            self.echo.insert((player, Rc::from(name)), value);
        }
    }

    /// Notes an instance to be looked at anew when the client is next told.
    pub(super) fn note_moved(&mut self, id: InstanceId) {
        if self.moved_seen.insert(id) {
            self.moved.push(id);
        }
    }

    /// How many chunks of the terrain the client holds while the place streams.
    pub fn terrain_chunks(&self) -> usize {
        self.terrain.held()
    }

    /// How many instances the client has been told of and still has.
    pub fn len(&self) -> usize {
        self.told.len()
    }

    /// Whether the client has been told of nothing.
    pub fn is_empty(&self) -> bool {
        self.told.is_empty()
    }

    /// Whether the client has been told of that instance and still has it.
    pub fn knows(&self, id: InstanceId) -> bool {
        self.told.contains_key(&id)
    }

    pub(super) fn knows_all(&self, ids: &[InstanceId]) -> bool {
        ids.iter().all(|id| self.knows(*id))
    }

    /// The wire name the client knows an instance by, if it has it.
    pub fn name(&self, id: InstanceId) -> Option<NetId> {
        self.told.get(&id).map(|told| told.net)
    }

    /// Notes that a property of an instance the client has was set.
    pub(crate) fn note_set(&mut self, id: InstanceId, property: &Rc<str>) {
        if self.told.contains_key(&id) && self.sets_seen.insert((id, property.clone())) {
            self.sets.push((id, property.clone()));
        }
    }

    /// The character the client owns, if its player has one.
    pub(super) fn character(&self, model: &DataModel) -> Option<InstanceId> {
        let character = model.read(self.player?).instance("Character");
        character.filter(|character| model.contains(*character))
    }

    /// The character of the client's player, if it has one whose `Humanoid` is not
    /// dead. Its owner simulates it.
    pub(super) fn alive_character(&self, model: &DataModel) -> Option<InstanceId> {
        let character = self.character(model)?;
        match model.find_first_child_of_class(character, HUMANOID) {
            Ok(Some(found)) if humanoid::state(model, found) == HumanoidState::Dead => None,
            _ => Some(character),
        }
    }
}
