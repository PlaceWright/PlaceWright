//! The game server's end: what each client is told of the server's tree, and what a
//! client's word may change in it.
//!
//! The tree keeps a journal of its changes. Once a turn the [`Replicator`] takes the
//! journal and notes, for each client, which instances moved and which properties
//! were set; a client's changes are then made from its notes and the tree as it is
//! by then. Only a client that has been told nothing is given the tree by walking it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::{sensor, DataModel, InstanceId, TreeChange, Value};

use crate::messages::made::ViewMade;
use crate::messages::message::{Change, Movement, ToClient};
use crate::messages::terrain::{self, Streaming, TerrainSends, Unwritten, ViewTerrain};
use crate::messages::wire::{EncodeOther, NetId, WireValue};
use crate::server_end::ownership::{Owned, MOVED};
use crate::server_end::remote::{Streams, ViewStreams};

/// The services a client is never told of.
const SERVER_ONLY: [&str; 2] = ["ServerScriptService", "ServerStorage"];

/// The children of a `Player` that only that player's client is told of.
const PLAYER_CONTAINERS: [&str; 3] = ["PlayerGui", "PlayerScripts", "Backpack"];

/// The number of `RunContext.Client`.
const RUN_CONTEXT_CLIENT: u32 = 2;

/// The properties of a part of a character that whoever simulates the character
/// writes, and that its owner is therefore not told.
const SIMULATED: [&str; 2] = ["CFrame", humanoid::ROOT_VELOCITY];

/// The property that holds the pose animation gives a joint. Each side poses its
/// own joints from the tracks it plays, so it is never told.
const POSE: &str = "Transform";

/// How far a client may say its own character went since it last said, as limits of
/// speed. A movement past them is refused and the client is put back where the
/// server has the character. They are generous on purpose: they catch the
/// impossible, such as a teleport the server did not make, not a fast player. Every
/// distance is in studs and every speed in studs per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovementLimits {
    /// The speed over the ground allowed is `WalkSpeed` times this, plus
    /// `walk_slack`.
    pub walk_factor: f32,
    pub walk_slack: f32,
    /// The upward speed allowed is the speed of a jump times this, plus
    /// `rise_slack`. A jump's speed is `JumpPower`, or with `UseJumpPower` false the
    /// speed that rises `JumpHeight`.
    pub rise_factor: f32,
    pub rise_slack: f32,
    /// The downward speed allowed is what `Workspace.Gravity` gives after this many
    /// seconds of falling.
    pub fall_seconds: f32,
    /// The time the speeds are allowed for is the time since the client's last
    /// movement was taken, at most `most_elapsed`, plus `time_slack` for the
    /// unevenness of delivery. A client that said nothing for longer gains nothing.
    pub time_slack: f32,
    pub most_elapsed: f32,
    /// Allowed in every direction on top of the rest.
    pub distance_slack: f32,
}

impl Default for MovementLimits {
    fn default() -> Self {
        MovementLimits {
            walk_factor: 2.0,
            walk_slack: 10.0,
            rise_factor: 1.5,
            rise_slack: 10.0,
            fall_seconds: 3.0,
            time_slack: 0.25,
            most_elapsed: 1.0,
            distance_slack: 4.0,
        }
    }
}

/// What the server made of a client's [`Movement`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The character is where the client said. Holds its `Humanoid`, if it has one.
    Taken(Option<InstanceId>),
    /// It was said before a later movement, or before the last correction, or of a
    /// character that is dead: it is dropped.
    Stale,
    /// It is not the root part of the client's own character: it is dropped.
    NotOwned,
    /// It is impossible: numbers that are not finite, or farther than the limits
    /// allow. The client is to be put back where the server has the character.
    Refused,
}

/// Says an instance is never told to any client, nor anything under it. The host
/// gives one for what every client has a copy of from its own build.
pub type Skip = fn(&DataModel, InstanceId) -> bool;

/// The wire names of the server's instances. One for the whole server, so every
/// client knows an instance by the same name.
#[derive(Debug)]
pub struct Replicator {
    names: HashMap<InstanceId, NetId>,
    instances: HashMap<NetId, InstanceId>,
    given: u64,
    skip: Option<Skip>,
    encode_other: Option<EncodeOther>,
    /// The players' characters, which are streamed rather than told as changes.
    pub(crate) streams: Streams,
    /// What has been sent of the terrain's changed chunks.
    terrain: TerrainSends,
    /// Whether the terrain has been written to since its `SmoothGrid` was set.
    unwritten: Unwritten,
}

/// What one client was told of one instance.
#[derive(Debug)]
struct Told {
    net: NetId,
    /// The parent it was last put under; none for a service.
    parent: Option<InstanceId>,
}

/// What one client has been told, what it is still to be told, and which player is
/// its own.
#[derive(Debug, Default)]
pub struct ClientView {
    told: HashMap<InstanceId, Told>,
    /// Whether the client has been given the tree.
    joined: bool,
    /// The instances that moved since the client was last told, oldest first.
    moved: Vec<InstanceId>,
    moved_seen: HashSet<InstanceId>,
    /// The properties set since the client was last told, oldest first.
    sets: Vec<(InstanceId, Rc<str>)>,
    sets_seen: HashSet<(InstanceId, Rc<str>)>,
    /// For an instance the client does not have: the properties it was told as a
    /// reference to none because they refer to it.
    unresolved: HashMap<InstanceId, Vec<(InstanceId, Rc<str>)>>,
    /// What the client itself said a property is, which it is not told back.
    echo: HashMap<(InstanceId, Rc<str>), Value>,
    player: Option<InstanceId>,
    /// The sequence number of the last movement the client said that was not
    /// dropped.
    last_sequence: Option<u32>,
    /// When the last movement was taken, by the server's clock.
    last_taken: Option<f64>,
    /// How many times the client has been put back.
    correction: u32,
    /// The root part of the client's character and where the client last agreed it
    /// is. The server moved it if it is anywhere else.
    placed: Option<(InstanceId, CFrame)>,
    /// Whether a movement was refused since the client was last put back.
    refused: bool,
    /// What it was told of the characters it does not own.
    pub(crate) streams: ViewStreams,
    /// The loose parts it simulates.
    pub(crate) owned: Owned,
    /// What it holds of the terrain while the place streams.
    terrain: ViewTerrain,
    made: ViewMade,
    /// Whether this view is of the whole tree, as the server itself holds it: every
    /// service, every instance and every property. No client is given one; the
    /// packager writes a baked place with it.
    whole: bool,
}

/// The changes of one list, in the groups they are sent in.
#[derive(Default)]
struct Lists {
    made: Vec<Change>,
    new_sets: Vec<Change>,
    assembled: Vec<Change>,
    attached: Vec<Change>,
    old_sets: Vec<Change>,
    removed: Vec<Change>,
    /// The instances made in this list, in the order made.
    fresh: Vec<InstanceId>,
    fresh_seen: HashSet<InstanceId>,
}

/// Whether a child of the root is a service clients are told of.
fn replicates(model: &DataModel, service: InstanceId) -> bool {
    model
        .class_name(service)
        .is_ok_and(|class| !SERVER_ONLY.contains(&&*class))
}

/// Whether the property is the source of a script that runs on the server only,
/// which a client has no use for and is not given.
fn is_server_source(model: &DataModel, id: InstanceId, property: &str) -> bool {
    if property != "Source" || model.class_name(id).ok().as_deref() != Some("Script") {
        return false;
    }
    !matches!(
        model.get(id, "RunContext"),
        Ok(Value::Enum(item)) if item.value == RUN_CONTEXT_CLIENT
    )
}

fn class_is(model: &DataModel, id: InstanceId, class: &str) -> bool {
    model.class_name(id).ok().as_deref() == Some(class)
}

impl Replicator {
    /// A replicator for a tree, which keeps a journal of its changes from now on.
    /// The replicator must be the only one to take that journal.
    pub fn attach(model: &mut DataModel) -> Self {
        model.record_changes();
        Replicator {
            names: HashMap::new(),
            instances: HashMap::new(),
            given: 0,
            skip: None,
            encode_other: None,
            streams: Streams::default(),
            terrain: TerrainSends::default(),
            unwritten: Unwritten::default(),
        }
    }

    /// Reads which chunks of the terrain's grid changed since the last turn; see
    /// [`terrain`](crate::messages::terrain). The host calls it once a turn, after
    /// [`gather`](Self::gather), and then [`terrain_for`](Self::terrain_for) for each
    /// client after its [`changes`](Self::changes). A new value of `SmoothGrid`
    /// crosses as a change instead, with every chunk changed before it.
    pub fn terrain(&mut self, model: &DataModel) {
        let mut sends = std::mem::take(&mut self.terrain);
        sends.turn(model, |terrain| self.name(terrain));
        self.terrain = sends;
    }

    /// The terrain messages for one client this turn, sent after its changes. While
    /// `Workspace.StreamingEnabled` is off, every client is sent the same: this
    /// turn's share of the chunks changed and still waiting. While it is on, the
    /// chunks in this client's range that it lacks or that changed, nearest its focus
    /// first, and under `Opportunistic` the chunks that left its range, as empty.
    /// `now` is the server's clock.
    pub fn terrain_for(
        &mut self,
        model: &DataModel,
        view: &mut ClientView,
        now: f64,
    ) -> Vec<ToClient> {
        if view.whole {
            return Vec::new();
        }
        let mut sends = std::mem::take(&mut self.terrain);
        let messages = sends.for_view(model, &mut view.terrain, view.player, now, |terrain| {
            self.name(terrain)
        });
        self.terrain = sends;
        messages
    }

    /// Gives the test for instances no client is told of.
    pub fn set_skip(&mut self, skip: Skip) {
        self.skip = Some(skip);
    }

    /// Gives the coder for values the core does not decode. Without one, a property
    /// holding such a value is not told.
    pub fn set_other_coder(&mut self, encode: EncodeOther) {
        self.encode_other = Some(encode);
    }

    /// The wire name of an instance, given out on first use and never given twice.
    pub fn name(&mut self, id: InstanceId) -> NetId {
        if let Some(name) = self.names.get(&id) {
            return *name;
        }
        self.given += 1;
        let name = NetId(self.given);
        self.names.insert(id, name);
        self.instances.insert(name, id);
        name
    }

    /// The instance a wire name stands for, if it was given out and the instance
    /// has not been destroyed.
    pub fn instance(&self, name: NetId) -> Option<InstanceId> {
        self.instances.get(&name).copied()
    }

    /// Whether the instance itself is kept from this client, wherever it is: the
    /// place's camera, another player's container, or what the host skips.
    fn hidden(&self, model: &DataModel, view: &ClientView, id: InstanceId) -> bool {
        let Ok(Some(parent)) = model.parent(id) else {
            return true;
        };
        let class = model.class_name(id).unwrap_or_else(|_| Rc::from(""));
        // Each client has a camera of its own.
        if &*class == "Camera"
            && model.parent(parent) == Ok(Some(model.root()))
            && class_is(model, parent, "Workspace")
        {
            return true;
        }
        if PLAYER_CONTAINERS.contains(&&*class)
            && class_is(model, parent, "Player")
            && view.player != Some(parent)
        {
            return true;
        }
        self.skip.is_some_and(|skip| skip(model, id))
    }

    /// Whether this client is told of the instance: it is under a service clients
    /// are told of, and neither it nor anything above it is kept from the client.
    fn visible(&self, model: &DataModel, view: &ClientView, id: InstanceId) -> bool {
        let root = model.root();
        let mut at = id;
        loop {
            if model.is_destroyed(at) != Ok(false) || self.hidden(model, view, at) {
                return false;
            }
            match model.parent(at) {
                Ok(Some(parent)) if parent == root => return replicates(model, at),
                Ok(Some(parent)) => at = parent,
                _ => return false,
            }
        }
    }

    /// Takes the tree's journal and notes for each client what it is still to be
    /// told. The host calls it once a turn with every client's view, and then
    /// [`changes`](Self::changes) for each client. A view that has not been given the
    /// tree notes nothing: it is given the tree as it is when it asks.
    pub fn gather<'a>(
        &mut self,
        model: &mut DataModel,
        views: impl IntoIterator<Item = &'a mut ClientView>,
    ) {
        let journal = model.take_changes();
        self.streams.refresh(model);
        if journal.is_empty() {
            return;
        }
        let mut views: Vec<&mut ClientView> =
            views.into_iter().filter(|view| view.joined).collect();
        for change in journal {
            match change {
                TreeChange::Parent { id, .. } => {
                    // An instance that is gone for good needs no name. Each view
                    // keeps the name it knows the instance by until it is told.
                    if model.is_destroyed(id) != Ok(false) {
                        if let Some(name) = self.names.remove(&id) {
                            self.instances.remove(&name);
                        }
                    }
                    for view in &mut views {
                        if view.moved_seen.insert(id) {
                            view.moved.push(id);
                        }
                    }
                }
                TreeChange::Property { id, property } => {
                    // Where a player's living character is, and its pose, are told
                    // otherwise; see `remote`.
                    let streamed =
                        SIMULATED.contains(&&*property) && self.streams.parts.contains(&id);
                    if streamed || &*property == POSE {
                        continue;
                    }
                    for view in &mut views {
                        view.note_set(id, &property);
                    }
                }
            }
        }
    }

    /// The changes that bring one client's copy up to date with the tree, in the
    /// order the client applies them:
    ///
    /// 1. every new instance is made;
    /// 2. the new instances get their properties;
    /// 3. new instances go under their new parents, so a new subtree is whole before
    ///    it is attached;
    /// 4. new subtrees go under the parents the client already has, and instances
    ///    that moved are moved;
    /// 5. the instances the client already has get their changed properties;
    /// 6. instances that are gone are removed.
    ///
    /// The first call for a client gives everything it is told of the tree; say
    /// which player is its own first, with [`ClientView::set_player`]. A later call
    /// gives what [`gather`](Self::gather) noted for it.
    pub fn changes(&mut self, model: &DataModel, view: &mut ClientView) -> Vec<Change> {
        let mut lists = Lists::default();
        let mut gone: Vec<InstanceId> = Vec::new();
        let mut gone_seen: HashSet<InstanceId> = HashSet::new();
        let root = model.root();

        if view.joined {
            view.moved_seen.clear();
            for id in std::mem::take(&mut view.moved) {
                if self.visible(model, view, id) {
                    // From the topmost instance the client lacks, so that a new
                    // subtree is found whole whichever of its instances moved first.
                    let mut top = id;
                    while let Ok(Some(parent)) = model.parent(top) {
                        if parent == root || view.told.contains_key(&parent) {
                            break;
                        }
                        top = parent;
                    }
                    self.enter(model, view, top, &mut lists);
                } else if view.told.contains_key(&id) {
                    let mut leaving = vec![id];
                    leaving.extend(model.descendants(id).unwrap_or_default());
                    for id in leaving {
                        if view.told.contains_key(&id) && gone_seen.insert(id) {
                            gone.push(id);
                        }
                    }
                }
            }
        } else {
            view.joined = true;
            for service in model.children(root).unwrap_or_default() {
                if view.whole || replicates(model, service) {
                    self.enter(model, view, service, &mut lists);
                }
            }
        }

        // A property that was told as a reference to none, because the client did
        // not have the instance it refers to, is told again now that it has.
        for id in &lists.fresh {
            for (holder, property) in view.unresolved.remove(id).unwrap_or_default() {
                view.note_set(holder, &property);
            }
        }

        for index in 0..lists.fresh.len() {
            let id = lists.fresh[index];
            let net = self.name(id);
            let class = model.class_name(id).unwrap_or_else(|_| Rc::from(""));
            // The client names a new instance after its class, as the tree does.
            if let Some(name) = model.name(id).ok().filter(|name| *name != class) {
                lists.new_sets.push(Change::Set {
                    id: net,
                    property: "Name".to_owned(),
                    value: WireValue::Plain(Value::String(name)),
                });
            }
            let Ok(properties) = model.properties(id) else {
                continue;
            };
            for (property, value) in properties {
                if let Some(value) = self.wire(model, view, id, property, value, true) {
                    lists.new_sets.push(Change::Set {
                        id: net,
                        property: property.to_owned(),
                        value,
                    });
                }
            }
        }

        view.sets_seen.clear();
        for (id, property) in std::mem::take(&mut view.sets) {
            let Some(net) = view.told.get(&id).map(|told| told.net) else {
                continue;
            };
            if lists.fresh_seen.contains(&id) || gone_seen.contains(&id) {
                continue;
            }
            let value = if &*property == "Name" {
                model.name(id).ok().map(Value::String)
            } else {
                model.set_value(id, &property).ok().flatten().cloned()
            };
            let value =
                value.and_then(|value| self.wire(model, view, id, &property, &value, false));
            if let Some(value) = value {
                lists.old_sets.push(Change::Set {
                    id: net,
                    property: property.to_string(),
                    value,
                });
            }
        }

        // Removing an instance removes what the client has under it, so only the
        // top of what left is named.
        for id in &gone {
            let Some(told) = view.told.get(id) else {
                continue;
            };
            if !told
                .parent
                .is_some_and(|parent| gone_seen.contains(&parent))
            {
                lists.removed.push(Change::Remove { id: told.net });
            }
        }
        for id in &gone {
            view.told.remove(id);
        }
        if !view.unresolved.is_empty() {
            view.unresolved
                .retain(|target, _| model.is_destroyed(*target) == Ok(false));
        }

        let mut changes = lists.made;
        changes.extend(lists.new_sets);
        changes.extend(lists.assembled);
        changes.extend(lists.attached);
        changes.extend(lists.old_sets);
        changes.extend(lists.removed);
        changes
    }

    /// Looks at an instance this client is told of and at everything under it:
    /// makes what the client lacks, and moves what it has under another parent.
    fn enter(
        &mut self,
        model: &DataModel,
        view: &mut ClientView,
        top: InstanceId,
        lists: &mut Lists,
    ) {
        let root = model.root();
        let mut stack = vec![top];
        while let Some(id) = stack.pop() {
            let Ok(Some(parent)) = model.parent(id) else {
                continue;
            };
            let parent = Some(parent).filter(|parent| *parent != root);
            if let Some(told) = view.told.get_mut(&id) {
                // What is under an instance the client has did not change by this.
                if told.parent != parent {
                    told.parent = parent;
                    if let Some(parent) = parent {
                        lists.attached.push(Change::Parent {
                            id: told.net,
                            parent: self.name(parent),
                        });
                    }
                }
                continue;
            }
            if !view.whole && self.hidden(model, view, id) {
                continue;
            }
            let net = self.name(id);
            let class = model
                .class_name(id)
                .map(|class| class.to_string())
                .unwrap_or_default();
            match parent {
                None => lists.made.push(Change::Service { id: net, class }),
                Some(parent) => {
                    lists.made.push(Change::Create { id: net, class });
                    let change = Change::Parent {
                        id: net,
                        parent: self.name(parent),
                    };
                    if lists.fresh_seen.contains(&parent) {
                        lists.assembled.push(change);
                    } else {
                        lists.attached.push(change);
                    }
                }
            }
            view.told.insert(id, Told { net, parent });
            lists.fresh.push(id);
            lists.fresh_seen.insert(id);
            let children = model.children(id).unwrap_or_default();
            stack.extend(children.into_iter().rev());
        }
    }

    /// The wire form of a property's value for this client, or `None` if the client
    /// is not told it. `fresh` says the instance is being made for the client.
    fn wire(
        &mut self,
        model: &DataModel,
        view: &mut ClientView,
        id: InstanceId,
        property: &str,
        value: &Value,
        fresh: bool,
    ) -> Option<WireValue> {
        // A running place writes its terrain to the live grid and leaves the property
        // as it was: once it has been written to, the grid as it is now is what
        // crosses.
        let grid;
        let value = match value {
            Value::Bytes(bytes) if property == terrain::GRID => {
                let unwritten = &mut self.unwritten;
                let mut whole = || unwritten.told(model, id, bytes);
                let told = match Streaming::of(model).filter(|_| view.player.is_some()) {
                    // A streaming place tells a player's client the grid near it alone.
                    // A view with no player, as a pack's snapshot, is told all of it.
                    Some(streaming) => self.terrain.told_near(
                        model,
                        id,
                        &mut view.terrain,
                        view.player,
                        streaming,
                        whole,
                    ),
                    None => whole(),
                };
                grid = Value::Bytes(told);
                &grid
            }
            _ => value,
        };
        if view.whole {
            return WireValue::from_value(
                value,
                |target| view.told.get(&target).map(|told| told.net),
                self.encode_other,
            );
        }
        if is_server_source(model, id, property) {
            return None;
        }
        // Which camera is current is each client's own business.
        if property == "CurrentCamera" && class_is(model, id, "Workspace") {
            return None;
        }
        if property == POSE {
            return None;
        }
        // The client moves the parts of its own character while it lives, so it is
        // told where they are only when they are made. A move the server makes of
        // the root part reaches it as a correction.
        if !fresh && SIMULATED.contains(&property) {
            let owned = view.alive_character(model);
            if owned.is_some_and(|owned| model.is_descendant_of(id, owned).unwrap_or(false)) {
                return None;
            }
        }
        // Nor where the loose parts are that it simulates, but for what the server did.
        if !fresh && MOVED.contains(&property) && view.simulates(id) {
            let again = view.owned.again.remove(&(id, Rc::from(property)));
            if !again {
                return None;
            }
        }
        // Nor which way a character walks that it simulates.
        if !fresh && property == "MoveDirection" && view.leads(id) {
            return None;
        }
        // The state of another player's living character crosses with its stream.
        if !fresh && property == humanoid::STATE {
            let owner = self.streams.humanoids.get(&id);
            if owner.is_some_and(|owner| Some(*owner) != view.player) {
                return None;
            }
        }
        if !view.echo.is_empty() {
            let said = view.echo.remove(&(id, Rc::from(property)));
            if said.as_ref() == Some(value) {
                return None;
            }
        }
        if let Value::Instance(Some(target)) = value {
            if !view.told.contains_key(target) {
                let waiting = view.unresolved.entry(*target).or_default();
                if !waiting
                    .iter()
                    .any(|(holder, name)| *holder == id && &**name == property)
                {
                    waiting.push((id, Rc::from(property)));
                }
            }
        }
        WireValue::from_value(
            value,
            |target| view.told.get(&target).map(|told| told.net),
            self.encode_other,
        )
    }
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
    /// writing a place down whole, never for a client.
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
        self.terrain.request(position, until);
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
    fn character(&self, model: &DataModel) -> Option<InstanceId> {
        let character = model.read(self.player?).instance("Character");
        character.filter(|character| model.contains(*character))
    }

    /// The character of the client's player, if it has one whose `Humanoid` is not
    /// dead. Its owner simulates it.
    fn alive_character(&self, model: &DataModel) -> Option<InstanceId> {
        let character = self.character(model)?;
        match model.find_first_child_of_class(character, HUMANOID) {
            Ok(Some(found)) if humanoid::state(model, found) == HumanoidState::Dead => None,
            _ => Some(character),
        }
    }

    /// Whether `id` is the `Humanoid` of a character the client simulates: its own, or
    /// one that is no player's.
    fn own_humanoid(&self, model: &DataModel, id: InstanceId) -> bool {
        if self.leads(id) {
            return true;
        }
        let Some(character) = self.character(model) else {
            return false;
        };
        model.parent(id) == Ok(Some(character))
            && model.class_name(id).ok().as_deref() == Some(HUMANOID)
    }

    /// Sets a property to what the client said, and remembers it so that the client
    /// is not told it back. The change signals fire as for any change.
    fn heard(&mut self, model: &mut DataModel, id: InstanceId, property: &str, value: Value) {
        if model.get(id, property).ok().as_ref() == Some(&value) {
            return;
        }
        if model.set_unchecked(id, property, value.clone()).is_ok() {
            self.echo.insert((id, Rc::from(property)), value);
        }
    }

    /// Takes the client's word for where its simulation put its own character: the
    /// root part's `CFrame` and velocity, and the `Humanoid`'s `MoveDirection`.
    /// `part` is the instance the movement names, and `now` the server's clock in
    /// seconds.
    ///
    /// Only the root part of the client's own living character is its to move. A
    /// movement said before a later one, or before the client took its last
    /// correction, is dropped. One with numbers that are not finite, or that goes
    /// farther than `limits` allow since the last one taken, is refused, and the
    /// client is to be put back. The root part is written quietly, as a simulation's
    /// move is; the server's placing of jointed parts puts the rest round it.
    pub fn accept_movement(
        &mut self,
        model: &mut DataModel,
        part: InstanceId,
        movement: &Movement,
        limits: &MovementLimits,
        now: f64,
    ) -> Verdict {
        let Some(character) = self.character(model) else {
            return Verdict::NotOwned;
        };
        if model.find_first_child(character, ROOT_PART_NAME) != Ok(Some(part)) {
            return Verdict::NotOwned;
        }
        let late = self
            .last_sequence
            .is_some_and(|sequence| movement.sequence <= sequence);
        if late || movement.correction != self.correction {
            return Verdict::Stale;
        }
        let humanoid = model
            .find_first_child_of_class(character, HUMANOID)
            .ok()
            .flatten();
        // The dead lie where they fell, and one in a seat is where the seat is.
        if humanoid.is_some_and(|h| {
            humanoid::state(model, h) == HumanoidState::Dead
                || humanoid::seated_frame(model, h, part).is_some()
        }) {
            return Verdict::Stale;
        }
        let elapsed = self.last_taken.map(|at| (now - at) as f32);
        let Some(from) = model.read(part).cframe("CFrame") else {
            return Verdict::NotOwned;
        };
        if !movement_is_finite(movement)
            || !within(model, humanoid, &from, &movement.cframe, elapsed, limits)
        {
            self.refused = true;
            self.last_sequence = Some(movement.sequence);
            return Verdict::Refused;
        }
        self.last_sequence = Some(movement.sequence);
        self.last_taken = Some(now);
        let _ = model.set_quietly(part, "CFrame", Value::CFrame(movement.cframe));
        let velocity = Value::Vector3(movement.velocity);
        let _ = model.set_quietly(part, humanoid::ROOT_VELOCITY, velocity);
        self.placed = Some((part, movement.cframe));
        if let Some(humanoid) = humanoid {
            let direction = Value::Vector3(movement.move_direction);
            self.heard(model, humanoid, "MoveDirection", direction);
        }
        Verdict::Taken(humanoid)
    }

    /// Takes the client's word for the states the `Humanoid` of its own character
    /// entered, in order, and returns each change made as the state left and the
    /// state entered, for whoever fires their signals. Death is the server's to
    /// decide: `Dead` is skipped, and nothing is taken once the server's `Humanoid` is
    /// dead. A number that is no state is skipped. The client is not told the state
    /// back.
    pub fn accept_states(
        &mut self,
        model: &mut DataModel,
        id: InstanceId,
        states: &[u32],
    ) -> Vec<(HumanoidState, HumanoidState)> {
        let mut changes = Vec::new();
        if !self.own_humanoid(model, id) {
            return changes;
        }
        for state in states.iter().filter_map(|n| HumanoidState::from_number(*n)) {
            let now = humanoid::state(model, id);
            if now == HumanoidState::Dead {
                break;
            }
            if state == HumanoidState::Dead || state == now {
                continue;
            }
            humanoid::set_state(model, id, state);
            changes.push((now, state));
        }
        if let Some((_, last)) = changes.last() {
            self.echo.insert((id, humanoid::STATE.into()), last.value());
        }
        changes
    }

    /// Takes the client's word for what its own `Humanoid` stands on, as the number of
    /// a `Material` item, and whether it jumped. Returns whether the `Humanoid` is the
    /// client's.
    pub fn accept_humanoid(
        &mut self,
        model: &mut DataModel,
        id: InstanceId,
        floor_material: u32,
        jump: bool,
    ) -> bool {
        if !self.own_humanoid(model, id) || humanoid::state(model, id) == HumanoidState::Dead {
            return false;
        }
        let material = Value::enum_item("Material", floor_material);
        self.heard(model, id, "FloorMaterial", material);
        self.heard(model, id, "Jump", Value::Bool(jump));
        true
    }

    /// Whether the client may say what plays on this `Animator`: one in its own
    /// character.
    pub fn owns_animator(&self, model: &DataModel, id: InstanceId) -> bool {
        let Some(character) = self.character(model) else {
            return false;
        };
        model.class_name(id).ok().as_deref() == Some("Animator")
            && model.is_descendant_of(id, character).unwrap_or(false)
    }

    /// Whether the client is to be put back, and where: once a turn, after its
    /// changes. Gives the root part of its own living character, where the server has
    /// it, and the number of the correction, if the server moved it somewhere the
    /// client did not say or refused a movement since the last call. A character
    /// the client has just been told of is where it was told it is.
    pub fn correction(&mut self, model: &DataModel) -> Option<(InstanceId, CFrame, u32)> {
        let character = self.alive_character(model)?;
        let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
        let cframe = model.read(root).cframe("CFrame")?;
        let humanoid = model.find_first_child_of_class(character, HUMANOID).ok()?;
        let seated = humanoid.is_some_and(|h| humanoid::seated_frame(model, h, root).is_some());
        let moved = match self.placed {
            Some((placed, at)) if placed == root && !seated => at != cframe,
            _ => {
                self.placed = Some((root, cframe));
                self.refused = false;
                return None;
            }
        };
        if !moved && !self.refused {
            return None;
        }
        self.refused = false;
        self.correction = self.correction.wrapping_add(1);
        self.placed = Some((root, cframe));
        Some((root, cframe, self.correction))
    }
}

fn movement_is_finite(movement: &Movement) -> bool {
    let cframe = &movement.cframe;
    cframe.position.iter().all(|n| n.is_finite())
        && cframe.rotation.iter().flatten().all(|n| n.is_finite())
        && movement.velocity.iter().all(|n| n.is_finite())
        && movement.move_direction.iter().all(|n| n.is_finite())
}

/// Whether going from `from` to `to` keeps within the limits, for a character with
/// that `Humanoid`, `elapsed` seconds after the last movement taken.
fn within(
    model: &DataModel,
    humanoid: Option<InstanceId>,
    from: &CFrame,
    to: &CFrame,
    elapsed: Option<f32>,
    limits: &MovementLimits,
) -> bool {
    let pull = gravity(model).max(0.0);
    let (walk, jump) = match humanoid {
        Some(h) => {
            let of = model.read(h);
            let walk = of.number("WalkSpeed", 16.0).max(0.0);
            // One moved by a `ControllerManager` goes as fast as that one says.
            let root = placewright_core::humanoid::root_part(model, h);
            let manager = root.and_then(|(_, root)| sensor::manager_of(model, root));
            let walk = manager.map_or(walk, |id| walk.max(sensor::top_speed(model, id)));
            let jump = if !of.flag("UseJumpPower", true) {
                (2.0 * pull * of.number("JumpHeight", 7.2).max(0.0)).sqrt()
            } else {
                of.number("JumpPower", 50.0).max(0.0)
            };
            (walk, jump)
        }
        None => (16.0, 50.0),
    };
    let time = elapsed
        .filter(|elapsed| elapsed.is_finite())
        .unwrap_or(limits.most_elapsed)
        .clamp(0.0, limits.most_elapsed)
        + limits.time_slack;
    let [dx, dy, dz] = [0, 1, 2].map(|axis| to.position[axis] - from.position[axis]);
    let across = (dx * dx + dz * dz).sqrt();
    let slack = limits.distance_slack;
    across <= (walk * limits.walk_factor + limits.walk_slack) * time + slack
        && dy <= (jump * limits.rise_factor + limits.rise_slack) * time + slack
        && -dy <= pull * limits.fall_seconds * time + slack
}
