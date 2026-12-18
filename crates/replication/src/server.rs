//! The game server's end: what each client is told of the server's tree, and what a
//! client's word may change in it.
//!
//! This is the first, plain version. Nothing listens to the tree: once for each
//! client, whenever the host asks, the replicated part of the tree is walked and
//! compared with what that client was last told, and the differences are the changes.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::message::Change;
use crate::wire::{NetId, WireValue};

/// The services a client is never told of.
const SERVER_ONLY: [&str; 2] = ["ServerScriptService", "ServerStorage"];

/// The number of `RunContext.Client`.
const RUN_CONTEXT_CLIENT: u32 = 2;

/// The wire names of the server's instances. One for the whole server, so every
/// client knows an instance by the same name.
#[derive(Debug, Default)]
pub struct Replicator {
    names: HashMap<InstanceId, NetId>,
    instances: HashMap<NetId, InstanceId>,
    given: u64,
}

/// What one client was last told of one instance.
#[derive(Debug)]
struct Known {
    parent: Option<InstanceId>,
    name: Option<Rc<str>>,
    properties: HashMap<Rc<str>, Value>,
}

/// What one client has been told, and which player is its own.
#[derive(Debug, Default)]
pub struct ClientView {
    known: BTreeMap<InstanceId, Known>,
    player: Option<InstanceId>,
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

impl Replicator {
    /// A replicator that has named nothing yet.
    pub fn new() -> Self {
        Self::default()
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

    /// The instance a wire name stands for, if it was given out.
    pub fn instance(&self, name: NetId) -> Option<InstanceId> {
        self.instances.get(&name).copied()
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
    /// The first call for a client gives the whole replicated tree.
    pub fn changes(&mut self, model: &DataModel, view: &mut ClientView) -> Vec<Change> {
        let root = model.root();
        let mut order = Vec::new();
        for service in model.children(root).unwrap_or_default() {
            if replicates(model, service) {
                order.push(service);
                order.extend(model.descendants(service).unwrap_or_default());
            }
        }
        let present: BTreeSet<InstanceId> = order.iter().copied().collect();
        let owned = view.character(model);

        let mut made = Vec::new();
        let mut new_sets = Vec::new();
        let mut assembled = Vec::new();
        let mut attached = Vec::new();
        let mut old_sets = Vec::new();
        let mut fresh = BTreeSet::new();

        for &id in &order {
            let net = self.name(id);
            let parent = model.parent(id).ok().flatten();
            let class = model.class_name(id).unwrap_or_else(|_| Rc::from(""));
            let is_new = !view.known.contains_key(&id);
            if is_new {
                fresh.insert(id);
                let class = class.to_string();
                if parent == Some(root) {
                    made.push(Change::Service { id: net, class });
                } else {
                    made.push(Change::Create { id: net, class });
                }
            }
            let moved = is_new || view.known.get(&id).is_some_and(|k| k.parent != parent);
            if let (true, Some(parent)) = (moved, parent.filter(|parent| *parent != root)) {
                let change = Change::Parent {
                    id: net,
                    parent: self.name(parent),
                };
                if fresh.contains(&parent) {
                    assembled.push(change);
                } else {
                    attached.push(change);
                }
            }
            let known = view.known.entry(id).or_insert_with(|| Known {
                parent,
                name: None,
                properties: HashMap::new(),
            });
            known.parent = parent;
            let sets = if is_new { &mut new_sets } else { &mut old_sets };

            let name = model.name(id).ok();
            if known.name != name {
                if let Some(name) = &name {
                    sets.push(Change::Set {
                        id: net,
                        property: "Name".to_owned(),
                        value: WireValue::Plain(Value::String(name.clone())),
                    });
                }
                known.name = name;
            }

            let Ok(properties) = model.properties(id) else {
                continue;
            };
            // The client moves the parts of its own character, so it is told where
            // they are only when they are made.
            let simulated_by_client = !is_new
                && owned.is_some_and(|character| {
                    model.is_descendant_of(id, character).unwrap_or(false)
                });
            for (property, value) in properties {
                if known.properties.get(property) == Some(value) {
                    continue;
                }
                known.properties.insert(property.into(), value.clone());
                if (simulated_by_client && property == "CFrame")
                    || is_server_source(model, id, property)
                {
                    continue;
                }
                let wire = WireValue::from_value(value, |target| {
                    present.contains(&target).then(|| self.name(target))
                });
                if let Some(value) = wire {
                    sets.push(Change::Set {
                        id: net,
                        property: property.to_owned(),
                        value,
                    });
                }
            }
        }

        let gone: Vec<InstanceId> = view
            .known
            .keys()
            .copied()
            .filter(|id| !present.contains(id))
            .collect();
        let mut removed = Vec::new();
        for id in gone {
            view.known.remove(&id);
            removed.push(Change::Remove { id: self.name(id) });
            // An instance that no longer exists needs no name.
            if !model.contains(id) {
                if let Some(name) = self.names.remove(&id) {
                    self.instances.remove(&name);
                }
            }
        }

        let mut changes = made;
        changes.extend(new_sets);
        changes.extend(assembled);
        changes.extend(attached);
        changes.extend(old_sets);
        changes.extend(removed);
        changes
    }
}

impl ClientView {
    /// A client that has been told nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Says which `Player` is this client's. The client owns that player's character:
    /// it simulates it, and its word moves it.
    pub fn set_player(&mut self, player: InstanceId) {
        self.player = Some(player);
    }

    /// The client's player, if it has joined.
    pub fn player(&self) -> Option<InstanceId> {
        self.player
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
        if !is_owned
            || state == HumanoidState::Dead
            || humanoid::state(model, id) == HumanoidState::Dead
        {
            return false;
        }
        humanoid::set_state(model, id, state);
        if let Some(known) = self.known.get_mut(&id) {
            known
                .properties
                .insert(humanoid::STATE.into(), state.value());
        }
        true
    }
}
