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
use placewright_core::{DataModel, InstanceId, TreeChange, Value};

use crate::message::Change;
use crate::wire::{EncodeOther, NetId, WireValue};

/// The services a client is never told of.
const SERVER_ONLY: [&str; 2] = ["ServerScriptService", "ServerStorage"];

/// The children of a `Player` that only that player's client is told of.
const PLAYER_CONTAINERS: [&str; 3] = ["PlayerGui", "PlayerScripts", "Backpack"];

/// The number of `RunContext.Client`.
const RUN_CONTEXT_CLIENT: u32 = 2;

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
        }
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
        if journal.is_empty() {
            return;
        }
        let mut views: Vec<&mut ClientView> =
            views.into_iter().filter(|view| view.joined).collect();
        for change in journal {
            match change {
                TreeChange::Parent { id } => {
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
                if replicates(model, service) {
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
            if self.hidden(model, view, id) {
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
        if is_server_source(model, id, property) {
            return None;
        }
        // Which camera is current is each client's own business.
        if property == "CurrentCamera" && class_is(model, id, "Workspace") {
            return None;
        }
        // The client moves the parts of its own character, so it is told where
        // they are only when they are made.
        if !fresh && property == "CFrame" {
            let owned = view.character(model);
            if owned.is_some_and(|owned| model.is_descendant_of(id, owned).unwrap_or(false)) {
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
    /// A client that has been told nothing.
    pub fn new() -> Self {
        Self::default()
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

    /// Notes that a property of an instance the client has was set.
    fn note_set(&mut self, id: InstanceId, property: &Rc<str>) {
        if self.told.contains_key(&id) && self.sets_seen.insert((id, property.clone())) {
            self.sets.push((id, property.clone()));
        }
    }

    /// The character the client owns, if its player has one.
    fn character(&self, model: &DataModel) -> Option<InstanceId> {
        match model.get(self.player?, "Character") {
            Ok(Value::Instance(Some(character))) if model.contains(character) => Some(character),
            _ => None,
        }
    }

    /// Takes the client's word for where its simulation put a part. Only the root
    /// part of the client's own character is its to move; anything else is refused.
    /// Returns whether the part was moved. No event is queued, as for any part a
    /// simulation moves.
    pub fn accept_move(&mut self, model: &mut DataModel, part: InstanceId, cframe: CFrame) -> bool {
        let finite = cframe.position.iter().all(|n| n.is_finite())
            && cframe.rotation.iter().flatten().all(|n| n.is_finite());
        let Some(character) = self.character(model) else {
            return false;
        };
        let root = model.find_first_child(character, ROOT_PART_NAME);
        if !finite || root != Ok(Some(part)) {
            return false;
        }
        model
            .set_quietly(part, "CFrame", Value::CFrame(cframe))
            .is_ok()
    }

    /// Takes the client's word for the state of the `Humanoid` of its own character.
    /// Death is the server's to decide: `Dead` is refused, and so is any state once
    /// the server's `Humanoid` is dead. The client is not told of the change back.
    /// Returns whether the state was taken.
    pub fn accept_state(&mut self, model: &mut DataModel, id: InstanceId, state: u32) -> bool {
        let Some(character) = self.character(model) else {
            return false;
        };
        let is_owned = model.parent(id) == Ok(Some(character))
            && model.class_name(id).ok().as_deref() == Some(HUMANOID);
        let Some(state) = HumanoidState::from_number(state) else {
            return false;
        };
        let now = humanoid::state(model, id);
        if !is_owned || state == HumanoidState::Dead || now == HumanoidState::Dead {
            return false;
        }
        if now != state {
            humanoid::set_state(model, id, state);
            self.echo
                .insert((id, humanoid::STATE.into()), state.value());
        }
        true
    }
}
