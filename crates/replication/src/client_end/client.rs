//! The client's end: the copy of the server's tree, built from the changes that
//! arrive and from nothing else.

use std::collections::HashMap;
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
    /// The server said something that is no change to the tree; it waits with the tree
    /// for whoever it is for.
    Heard,
}

/// Which instance of the client's tree stands for each instance of the server's.
#[derive(Debug, Default)]
pub struct Mirror {
    instances: HashMap<NetId, InstanceId>,
    names: HashMap<InstanceId, NetId>,
    decode_other: Option<DecodeOther>,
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

    fn remember(&mut self, name: NetId, id: InstanceId) {
        self.instances.insert(name, id);
        self.names.insert(id, name);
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
                self.remember(id, service);
                Ok(Applied::Created(service))
            }
            Change::Create { id, class } => {
                if self.instances.contains_key(&id) {
                    return Err(ApplyError(format!("instance {} was made twice", id.0)));
                }
                let instance = model.create_unchecked(&class).map_err(tree)?;
                self.remember(id, instance);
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
                let old = model.get(id, &property).unwrap_or(Value::Nil);
                let value = value
                    .into_value(|target| self.instance(target), self.decode_other)
                    .ok_or_else(|| ApplyError(format!("the value of {property} cannot be read")))?;
                model.set_unchecked(id, &property, value).map_err(tree)?;
                Ok(Applied::Set { id, property, old })
            }
            Change::Parent { id, parent } => {
                let (id, parent) = (self.known(id)?, self.known(parent)?);
                model.set_parent(id, Some(parent)).map_err(tree)?;
                Ok(Applied::Parented { id, parent })
            }
            Change::Remove { id } => {
                let instance = self.known(id)?;
                let mut gone = vec![instance];
                gone.extend(model.descendants(instance).unwrap_or_default());
                for instance in gone {
                    if let Some(name) = self.names.remove(&instance) {
                        self.instances.remove(&name);
                    }
                }
                // Already destroyed if something above it went first.
                model.destroy(instance).map_err(tree)?;
                Ok(Applied::Removed(instance))
            }
        }
    }
}
