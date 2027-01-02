//! The client's end: the copy of the server's tree, built from the changes that
//! arrive and from nothing else.

use std::collections::{HashMap, HashSet};
use std::fmt;

use placewright_core::word;
use placewright_core::{DataModel, InstanceId, Value};

use crate::messages::message::Change;
use crate::messages::told;
use crate::messages::wire::{DecodeOther, NetId};

/// A change could not be applied. The copy is left as it was for that change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyError(String);

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a change from the server could not be applied: {}",
            self.0
        )
    }
}

impl std::error::Error for ApplyError {}

/// What applying a change did to the tree, for whoever has more to do about it.
#[derive(Clone, Debug, PartialEq)]
pub enum Applied {
    /// An instance was made, or a service found.
    Created(InstanceId),
    /// A property was set. `old` is what it read before.
    Set {
        id: InstanceId,
        property: String,
        old: Value,
    },
    /// An instance went under a parent.
    Parented { id: InstanceId, parent: InstanceId },
    /// An instance was destroyed, and everything under it.
    Removed(InstanceId),
    /// An instance went out of the tree, and everything under it, and may come back.
    StreamedOut(InstanceId),
    /// The server said something that is no change to the tree; it waits with the tree
    /// for whoever it is for.
    Heard,
}

/// Puts what the client has from its own build under an instance, if that is its to have and
/// was not put there before, and gives it. The host gives one.
pub type PutOwn = fn(&mut DataModel, InstanceId, &str) -> Option<InstanceId>;

/// Which instance of the client's tree stands for each instance of the server's.
#[derive(Debug, Default)]
pub struct Mirror {
    instances: HashMap<NetId, InstanceId>,
    names: HashMap<InstanceId, NetId>,
    decode_other: Option<DecodeOther>,
    put_own: Option<PutOwn>,
    /// Those that streamed out and are kept aside.
    out: HashSet<InstanceId>,
    /// Those of them that are coming back, until they are in the tree: the properties
    /// each was told since.
    back: HashMap<InstanceId, HashSet<String>>,
}

impl Mirror {
    /// A mirror of nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives the coder for values the core does not decode. Without one, a property
    /// that arrives holding such a value is not set.
    pub fn set_other_coder(&mut self, decode: DecodeOther) {
        self.decode_other = Some(decode);
    }

    /// Gives what puts the client's own copies where [`Change::Own`] speaks of them.
    pub fn set_put_own(&mut self, put: PutOwn) {
        self.put_own = Some(put);
    }

    /// The client's instance for a wire name.
    pub fn instance(&self, name: NetId) -> Option<InstanceId> {
        self.instances.get(&name).copied()
    }

    /// The wire name of one of the client's instances, if the server has it too.
    pub fn name(&self, id: InstanceId) -> Option<NetId> {
        self.names.get(&id).copied()
    }

    /// How many instances the server has told of.
    pub fn len(&self) -> usize {
        self.instances.len()
    }

    /// Whether the server has told of nothing.
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    fn known(&self, name: NetId) -> Result<InstanceId, ApplyError> {
        self.instance(name)
            .ok_or_else(|| ApplyError(format!("instance {} is not known", name.0)))
    }

    /// The server goes on speaking of the instance, whatever a script here does with it.
    fn remember(&mut self, model: &mut DataModel, name: NetId, id: InstanceId) {
        model.hold(id);
        self.instances.insert(name, id);
        self.names.insert(id, name);
    }

    /// Takes an instance that is here already for the one the server has by this name, as where
    /// it was made here first.
    pub fn know(&mut self, model: &mut DataModel, name: NetId, id: InstanceId) {
        self.remember(model, name, id);
    }

    /// The client has let go of an instance.
    pub fn forget(&mut self, id: InstanceId) {
        self.out.remove(&id);
        self.back.remove(&id);
        if let Some(name) = self.names.remove(&id) {
            self.instances.remove(&name);
        }
    }

    /// Queues what is to be heard before a change is applied, where events are heard at
    /// once: that something leaves its parent, or is destroyed. It is ended by
    /// [`DataModel::foretold`].
    pub fn foretell(&self, model: &mut DataModel, change: &Change) {
        let of = |id: &NetId| self.instance(*id);
        match change {
            Change::Parent { id, parent } => {
                if let (Some(id), Some(parent)) = (of(id), of(parent)) {
                    return model.foretell_move(id, Some(parent));
                }
            }
            Change::Remove { id } => {
                if let Some(id) = of(id) {
                    return model.foretell_destroy(id);
                }
            }
            Change::StreamOut { id } => {
                if let Some(id) = of(id) {
                    return model.foretell_move(id, None);
                }
            }
            _ => {}
        }
        model.foretell();
    }

    /// Has an instance that comes back be as the server has it: what the client did to its
    /// properties is undone, and what it had under it that is still out is taken from it.
    fn bring_back(&mut self, model: &mut DataModel, id: InstanceId) {
        let Some(told) = self.back.remove(&id) else {
            return;
        };
        let stored: Vec<String> = match model.properties(id) {
            Ok(stored) => stored.map(|(name, _)| name.to_owned()).collect(),
            Err(_) => Vec::new(),
        };
        for name in stored.iter().filter(|name| !told.contains(*name)) {
            // One that cannot be is left as it is.
            let _ = model.reset(id, name);
        }
        for child in model.children(id).unwrap_or_default() {
            if self.out.contains(&child) {
                let _ = model.set_parent(child, None);
            }
        }
    }

    /// Puts the chunks of a [`ToClient::Terrain`](crate::ToClient::Terrain) into the
    /// grid of the terrain it names. Returns whether it did: a terrain the client was
    /// never told of, or bytes that do not read, change nothing.
    pub fn apply_terrain(&self, model: &DataModel, terrain: NetId, chunks: &[u8]) -> bool {
        self.instance(terrain)
            .is_some_and(|terrain| crate::messages::terrain::apply(model, terrain, chunks))
    }

    /// Applies one change to the tree. The tree's own events are queued as for any
    /// change; the caller delivers them.
    pub fn apply(&mut self, model: &mut DataModel, change: Change) -> Result<Applied, ApplyError> {
        let tree = |error: placewright_core::Error| ApplyError(error.to_string());
        match change {
            Change::Service { id, class } => {
                let service = model.create_service(&class).map_err(tree)?;
                self.remember(model, id, service);
                Ok(Applied::Created(service))
            }
            Change::Create { id, class } => {
                if let Some(kept) = self.instances.get(&id).copied() {
                    // One that streamed out and is back; or was let go of meanwhile.
                    if model.is_destroyed(kept) == Ok(false) {
                        if !self.out.remove(&kept) {
                            return Err(ApplyError(format!("instance {} was made twice", id.0)));
                        }
                        self.back.insert(kept, HashSet::new());
                        return Ok(Applied::Created(kept));
                    }
                    self.forget(kept);
                }
                let instance = model.create_unchecked(&class).map_err(tree)?;
                self.remember(model, id, instance);
                Ok(Applied::Created(instance))
            }
            Change::Set {
                id,
                property,
                value,
            } => {
                if told::is_told(&property) {
                    let word = told::read(&value, |name| self.instance(name))
                        .ok_or_else(|| ApplyError("a word cannot be read".to_owned()))?;
                    word::hear(model, None, word);
                    return Ok(Applied::Heard);
                }
                let id = self.known(id)?;
                if let Some(told) = self.back.get_mut(&id) {
                    told.insert(property.clone());
                }
                let old = model.get(id, &property).unwrap_or(Value::Nil);
                let value = value
                    .into_value(|target| self.instance(target), self.decode_other)
                    .ok_or_else(|| ApplyError(format!("the value of {property} cannot be read")))?;
                model.set_unchecked(id, &property, value).map_err(tree)?;
                Ok(Applied::Set { id, property, old })
            }
            Change::Parent { id, parent } => {
                let (id, parent) = (self.known(id)?, self.known(parent)?);
                self.bring_back(model, id);
                model.set_parent(id, Some(parent)).map_err(tree)?;
                Ok(Applied::Parented { id, parent })
            }
            Change::Remove { id } => {
                let instance = self.known(id)?;
                if model.is_destroyed(instance) != Ok(false) {
                    // Let go of while it was out.
                    self.forget(instance);
                    return Ok(Applied::Removed(instance));
                }
                let mut gone = vec![instance];
                gone.extend(model.descendants(instance).unwrap_or_default());
                for instance in gone {
                    self.forget(instance);
                }
                // Already destroyed if something above it went first.
                model.destroy(instance).map_err(tree)?;
                Ok(Applied::Removed(instance))
            }
            Change::Own {
                id,
                parent,
                class,
                name,
            } => {
                if let Some(kept) = self.instances.get(&id).copied() {
                    // It streamed out with what it is under, and is back.
                    if self.out.remove(&kept) {
                        return Ok(Applied::Created(kept));
                    }
                    self.forget(kept);
                }
                let parent = self.known(parent)?;
                let children = model.children(parent).unwrap_or_default();
                let found = children.into_iter().find(|child| {
                    !self.names.contains_key(child)
                        && model.name(*child).is_ok_and(|own| *own == *name)
                        && model.class_name(*child).is_ok_and(|own| *own == *class)
                });
                let found = found.or_else(|| (self.put_own?)(model, parent, &name));
                let instance = match found {
                    Some(found) => found,
                    // A script here did away with it. What is said of it changes nothing.
                    None => model.create_unchecked(&class).map_err(tree)?,
                };
                self.remember(model, id, instance);
                Ok(Applied::Created(instance))
            }
            Change::StreamOut { id } => {
                let instance = self.known(id)?;
                let under = model.descendants(instance).unwrap_or_default();
                let known = under.into_iter().filter(|id| self.names.contains_key(id));
                self.out.extend(known.chain([instance]));
                model.set_parent(instance, None).map_err(tree)?;
                Ok(Applied::StreamedOut(instance))
            }
        }
    }
}
