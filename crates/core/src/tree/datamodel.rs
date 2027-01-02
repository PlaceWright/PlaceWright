//! The instance tree and its signals.
//!
//! The tree never calls a listener. A change queues [`PendingCall`]s; the host takes
//! them out and runs them while holding no borrow of the [`DataModel`], so a listener
//! can read and change the tree.

mod collect;
mod error;
mod foretold;
mod journal;
mod lookup;
mod properties;
mod signals;

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::classes::value_objects;
use crate::tree::classdb::{ClassDb, ClassInfo, Member, Pull};
use crate::tree::placed::{Marks, Places};
use crate::tree::tags::{self, TagIndex};
use crate::value::{CFrame, Value, ValueType};

pub use collect::{Collector, Loose};
pub use error::Error;
pub use journal::{Follower, TreeChange};
pub use signals::{
    flush, flush_with_limit, ConnectionId, Listener, PendingCall, Signal, FLUSH_DEPTH_LIMIT,
};

use properties::Properties;
use signals::Connection;

/// The class name of the root instance.
pub const ROOT_CLASS: &str = "DataModel";

/// The signal a parent fires when a child takes another name. Argument: the child. It is
/// for the host: no event of a script's has a space in its name.
pub const CHILD_RENAMED: &str = "Child renamed";

/// The signal the root fires when an instance goes from one parent in the tree to another,
/// for which the root sees nothing added or removed. Argument: the instance, with all that
/// is under it. It is for the host too.
pub const MOVED_WITHIN: &str = "Moved within";

/// The signal of an instance that has been destroyed, after every other event of its
/// destruction. It is for the host too.
pub const DESTROYED: &str = "Is destroyed";

/// The signals of the root for a service that comes and one that is about to go.
/// Argument: the service.
const SERVICE_ADDED: &str = "ServiceAdded";
const SERVICE_REMOVING: &str = "ServiceRemoving";

/// The signal of the root for a property of anything in the tree that changed.
/// Arguments: the instance and the property's name.
const ITEM_CHANGED: &str = "ItemChanged";

/// Names one instance of one [`DataModel`]. An id whose instance has been released is
/// stale: it is rejected and never names a later instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceId {
    index: u32,
    generation: u32,
}

impl InstanceId {
    /// A whole number of its own for each instance, from 1. The first in a place of the
    /// tree has a small one, and all of them are exact as a 64-bit float.
    pub fn number(self) -> f64 {
        f64::from(self.generation) * 4_294_967_296.0 + f64::from(self.index) + 1.0
    }

    /// The id that has this [number](Self::number), which may be of no instance there is.
    pub fn of_number(number: f64) -> Option<InstanceId> {
        let is_one = number >= 1.0 && number < 2f64.powi(64) && number.fract() == 0.0;
        let all = is_one.then_some(number as u64 - 1)?;
        Some(InstanceId {
            index: all as u32,
            generation: (all >> 32) as u32,
        })
    }
}

/// The properties a simulation writes at every step.
const MOTION: [&str; 3] = [
    "CFrame",
    "AssemblyLinearVelocity",
    "AssemblyAngularVelocity",
];

/// The properties an animation writes at every step it plays.
const POSING: [&str; 2] = ["Transform", "TimePosition"];

/// The properties that say where an instance is or how it is posed. What they are set to
/// is stored as it is, under their own names.
pub(super) const PLACES: [&str; 2] = ["CFrame", "Transform"];

/// Whether a property is one a simulation writes at every step.
pub fn is_motion(property: &str) -> bool {
    MOTION.contains(&property)
}

pub(super) struct Instance {
    pub(super) class: Rc<str>,
    /// What the class data says of its class; the root's need not be in it.
    info: Option<Rc<ClassInfo>>,
    /// How many instances were made before it.
    serial: u64,
    name: Rc<str>,
    parent: Option<InstanceId>,
    children: Vec<InstanceId>,
    properties: Properties,
    /// How many times a property other than those of [`MOTION`] changed.
    settings: u64,
    /// How many times something below it, or it itself, was told to
    /// [`stir`](DataModel::stir) it.
    below: u64,
    connections: Vec<Connection>,
    pub(super) destroyed: bool,
    parent_locked: bool,
    /// How many properties of other instances name it, and its own that do.
    named: u32,
    /// How far a [`Collector`] is with it.
    stage: collect::Stage,
    /// Whether the host [holds](DataModel::hold) it by its id.
    is_hosts: bool,
    /// How many times a property's value has changed.
    edits: u32,
    pub(super) marks: Marks,
}

struct Slot {
    generation: u32,
    instance: Option<Instance>,
}

/// What is told of the instances that are about to leave the tree.
pub type Leaving = Rc<dyn Fn(&DataModel, &[InstanceId])>;

/// What is kept with one instance, by its type.
type Attached = Vec<(TypeId, Rc<dyn Any>)>;

/// Owns every instance of one tree.
pub struct DataModel {
    classes: Rc<ClassDb>,
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// How many instances have been made, and those there are of each class, in the
    /// order they were made.
    made: u64,
    of_class: FxHashMap<Rc<str>, BTreeMap<u64, InstanceId>>,
    root: InstanceId,
    connections: FxHashMap<ConnectionId, InstanceId>,
    next_connection: u64,
    pending: Vec<PendingCall>,
    /// What was told ahead of the changes under way.
    foretold: foretold::Foretold,
    /// Whether a property is being set that nobody is to be told of.
    quiet: bool,
    next_seq: u64,
    /// How many times an instance has been moved in the tree.
    moves: u64,
    /// Whether anyone has asked for a [`below_revision`](Self::below_revision).
    counts_below: Cell<bool>,
    /// The tagged instances in the tree.
    pub(crate) tag_index: TagIndex,
    /// The changes made since the journal was last taken, if it is kept.
    journal: Option<Vec<TreeChange>>,
    /// The changes each follower has not read yet; none for one that fell too far behind.
    followed: RefCell<Vec<journal::Followed>>,
    /// Told of what is about to leave the tree, while it is still where it was.
    leaving: Option<Leaving>,
    /// Where what moves was, while that is recorded.
    pub(super) places: Places,
    /// What other crates keep with an instance, one thing of each type.
    attached: RefCell<FxHashMap<InstanceId, Attached>>,
    /// What was destroyed and is no longer named, for the one that collects it.
    let_go: Option<collect::LetGo>,
}

impl fmt::Debug for DataModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataModel")
            .field("instances", &self.instance_count())
            .field("pending", &self.pending.len())
            .finish_non_exhaustive()
    }
}

impl DataModel {
    /// A tree holding only the root instance, of class `DataModel` and named `Game`.
    /// The class data need not describe the root's class.
    pub fn new(classes: Rc<ClassDb>) -> Self {
        let mut model = DataModel {
            classes,
            slots: Vec::new(),
            free: Vec::new(),
            made: 0,
            of_class: FxHashMap::default(),
            root: InstanceId {
                index: 0,
                generation: 0,
            },
            connections: FxHashMap::default(),
            next_connection: 0,
            pending: Vec::new(),
            foretold: foretold::Foretold::default(),
            quiet: false,
            next_seq: 0,
            moves: 0,
            counts_below: Cell::new(false),
            tag_index: TagIndex::default(),
            journal: None,
            followed: RefCell::new(Vec::new()),
            leaving: None,
            places: Places::default(),
            attached: RefCell::new(FxHashMap::default()),
            let_go: None,
        };
        model.root = model.allocate(ROOT_CLASS.into(), "Game".into());
        if let Some(root) = model.slots.first_mut().and_then(|s| s.instance.as_mut()) {
            root.parent_locked = true;
        }
        model
    }

    /// The class data this tree uses.
    pub fn class_db(&self) -> &Rc<ClassDb> {
        &self.classes
    }

    /// The root instance (`game`).
    pub fn root(&self) -> InstanceId {
        self.root
    }

    /// Whether the id names an instance of this tree. A destroyed instance still
    /// counts until it is released.
    pub fn contains(&self, id: InstanceId) -> bool {
        self.inst(id).is_ok()
    }

    fn allocate(&mut self, class: Rc<str>, name: Rc<str>) -> InstanceId {
        let serial = self.made;
        self.made += 1;
        let instance = Instance {
            info: self.classes.shared(&class).cloned(),
            class: class.clone(),
            serial,
            name,
            parent: None,
            children: Vec::new(),
            properties: Properties::default(),
            settings: 0,
            below: 0,
            connections: Vec::new(),
            destroyed: false,
            parent_locked: false,
            named: 0,
            stage: collect::Stage::default(),
            is_hosts: false,
            edits: 0,
            marks: Marks::default(),
        };
        let reused = self.free.pop().and_then(|index| {
            let slot = self.slots.get_mut(index as usize)?;
            Some((index, slot))
        });
        let id = match reused {
            Some((index, slot)) => {
                slot.instance = Some(instance);
                InstanceId {
                    index,
                    generation: slot.generation,
                }
            }
            None => {
                let index = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
                self.slots.push(Slot {
                    generation: 0,
                    instance: Some(instance),
                });
                InstanceId {
                    index,
                    generation: 0,
                }
            }
        };
        self.of_class.entry(class).or_default().insert(serial, id);
        id
    }

    /// Every instance of exactly that class, in the order they were made, wherever it
    /// is: in the tree, in none, or destroyed and not yet released. Found without a walk
    /// of the tree.
    pub fn instances_of(&self, class: &str) -> impl Iterator<Item = InstanceId> + '_ {
        let made = self.of_class.get(class);
        made.into_iter().flat_map(|made| made.values().copied())
    }

    /// Every instance under `ancestor` of the class or one derived from it, class by class,
    /// each class in the order they were made. It costs by how many of those classes there
    /// are and not by what is under `ancestor`, so it is what a step or a frame asks with.
    pub fn under(&self, ancestor: InstanceId, class: &str) -> Vec<InstanceId> {
        let mut found = Vec::new();
        for name in self.classes.derived(class).iter() {
            let made = self.instances_of(name);
            found.extend(made.filter(|id| self.is_under(*id, ancestor)));
        }
        found
    }

    fn is_under(&self, id: InstanceId, ancestor: InstanceId) -> bool {
        self.is_descendant_of(id, ancestor) == Ok(true)
    }

    /// Every instance there is, as [`instances_of`](Self::instances_of) finds them, class
    /// by class.
    pub fn instances(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.of_class
            .values()
            .flat_map(|made| made.values().copied())
    }

    // Every read goes through these two. An error made ahead, as `ok_or` takes one, is let
    // go of each time it is not wanted, which costs more than the finding.
    pub(super) fn inst(&self, id: InstanceId) -> Result<&Instance, Error> {
        match self.slots.get(id.index as usize) {
            Some(Slot {
                generation,
                instance: Some(instance),
            }) if *generation == id.generation => Ok(instance),
            _ => Err(Error::StaleInstance),
        }
    }

    pub(super) fn inst_mut(&mut self, id: InstanceId) -> Result<&mut Instance, Error> {
        match self.slots.get_mut(id.index as usize) {
            Some(Slot {
                generation,
                instance: Some(instance),
            }) if *generation == id.generation => Ok(instance),
            _ => Err(Error::StaleInstance),
        }
    }

    // ----- Creating and destroying -----

    /// Creates an instance with no parent, named after its class. Fails for an unknown
    /// class or one that is not creatable.
    pub fn create(&mut self, class: &str) -> Result<InstanceId, Error> {
        match self.classes.class(class) {
            Some(info) if !info.tags().not_creatable => {
                let name = info.name().clone();
                Ok(self.allocate(name.clone(), name))
            }
            _ => Err(Error::UnableToCreate {
                class: class.to_owned(),
            }),
        }
    }

    /// As [`create`](Self::create), but allows a class that is not creatable. For the
    /// place loader. Still fails for an unknown class.
    pub fn create_unchecked(&mut self, class: &str) -> Result<InstanceId, Error> {
        match self.classes.class(class) {
            Some(info) => {
                let name = info.name().clone();
                Ok(self.allocate(name.clone(), name))
            }
            None => Err(Error::UnableToCreate {
                class: class.to_owned(),
            }),
        }
    }

    /// Returns the service of that class, creating it under the root if there is none.
    /// Fails for an unknown class or one that is not a service.
    pub fn create_service(&mut self, class: &str) -> Result<InstanceId, Error> {
        if let Some(existing) = self.service(class) {
            return Ok(existing);
        }
        let name = match self.classes.class(class) {
            Some(info) if info.tags().service => info.name().clone(),
            _ => {
                return Err(Error::NotAService {
                    class: class.to_owned(),
                })
            }
        };
        let id = self.allocate(name.clone(), name);
        self.reparent(id, Some(self.root));
        Ok(id)
    }

    /// The service of exactly that class, if it exists.
    pub fn service(&self, class: &str) -> Option<InstanceId> {
        let is_one = |id: &InstanceId| self.inst(*id).is_ok_and(|c| c.parent == Some(self.root));
        self.of_class.get(class)?.values().copied().find(is_one)
    }

    /// Destroys an instance and then each of its descendants: fires `Destroying`, sets
    /// the parent to nothing and locks it. Once the events of the whole destruction are
    /// queued, the connections of every destroyed instance are disconnected; the calls
    /// already queued are still delivered. Destroying twice does nothing. The root
    /// cannot be destroyed.
    pub fn destroy(&mut self, id: InstanceId) -> Result<(), Error> {
        let instance = self.inst(id)?;
        if instance.destroyed {
            return Ok(());
        }
        if id == self.root {
            return Err(Error::ParentLocked {
                name: instance.name.to_string(),
                new_parent: None,
            });
        }
        let mut done = Vec::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            match self.inst_mut(current) {
                Ok(instance) if !instance.destroyed => {
                    instance.destroyed = true;
                    instance.stage.not_due();
                }
                _ => continue,
            }
            self.queue(current, &Signal::Destroying, &[]);
            // One with no parent does not move, and is recorded all the same.
            if self
                .inst(current)
                .is_ok_and(|instance| instance.parent.is_none())
            {
                self.note(|| TreeChange::Parent {
                    id: current,
                    from: None,
                });
            }
            self.reparent(current, None);
            if let Ok(instance) = self.inst_mut(current) {
                instance.parent_locked = true;
                stack.extend(instance.children.iter().rev());
            }
            done.push(current);
        }
        for current in &done {
            self.fire_named(*current, DESTROYED, &[]);
        }
        let cutoff = self.next_seq;
        for current in done {
            if let Some(let_go) = &mut self.let_go {
                let_go.destroyed.push(current);
            }
            let Ok(instance) = self.inst_mut(current) else {
                continue;
            };
            for connection in std::mem::take(&mut instance.connections) {
                connection.cutoff.set(cutoff);
                self.connections.remove(&connection.id);
            }
        }
        Ok(())
    }

    /// Whether the instance has been destroyed.
    pub fn is_destroyed(&self, id: InstanceId) -> Result<bool, Error> {
        Ok(self.inst(id)?.destroyed)
    }

    /// How many instances there are, in the tree and out of it, with those that were
    /// destroyed and not freed.
    pub fn instance_count(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    /// Frees a destroyed instance. The host calls this when nothing refers to the
    /// instance any more, which a [`Collector`] finds out; from then on its id is stale.
    /// Fails unless the instance is destroyed and has no children.
    pub fn release(&mut self, id: InstanceId) -> Result<(), Error> {
        let instance = self.inst(id)?;
        if !instance.destroyed || !instance.children.is_empty() {
            return Err(Error::NotReleasable);
        }
        let slot = self
            .slots
            .get_mut(id.index as usize)
            .ok_or(Error::StaleInstance)?;
        let freed = slot.instance.take();
        // A slot whose generation would wrap is retired, so no id is ever reused.
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(id.index);
        }
        self.attached.get_mut().remove(&id);
        let Some(instance) = freed else {
            return Ok(());
        };
        if let Some(made) = self.of_class.get_mut(&instance.class) {
            made.remove(&instance.serial);
        }
        for connection in instance.connections {
            connection.cutoff.set(0);
            self.connections.remove(&connection.id);
        }
        for (_, value) in instance.properties.iter() {
            self.no_longer_named(value);
        }
        Ok(())
    }

    /// What a crate keeps with an instance: state made from the instance's properties
    /// that everything reading the tree must share, such as a terrain's voxels. There
    /// is one of each type for an instance, made when first asked for and dropped
    /// when the instance is released. The tree never reads it.
    pub fn attached<T: Default + 'static>(&self, id: InstanceId) -> Result<Rc<T>, Error> {
        self.inst(id)?;
        let mut attached = self.attached.borrow_mut();
        let kept = attached.entry(id).or_default();
        let found = kept.iter().find(|(of, _)| *of == TypeId::of::<T>());
        let found = match found {
            Some((_, found)) => Rc::clone(found),
            None => {
                let made: Rc<dyn Any> = Rc::new(T::default());
                kept.push((TypeId::of::<T>(), Rc::clone(&made)));
                made
            }
        };
        found.downcast::<T>().map_err(|_| Error::StaleInstance)
    }

    // ----- Properties -----

    /// The instance's class name.
    pub fn class_name(&self, id: InstanceId) -> Result<Rc<str>, Error> {
        Ok(self.inst(id)?.class.clone())
    }

    /// The instance's name.
    pub fn name(&self, id: InstanceId) -> Result<Rc<str>, Error> {
        Ok(self.inst(id)?.name.clone())
    }

    /// The instance's parent.
    pub fn parent(&self, id: InstanceId) -> Result<Option<InstanceId>, Error> {
        Ok(self.inst(id)?.parent)
    }

    fn not_a_member(&self, id: InstanceId, member: &str) -> Error {
        Error::NotAMember {
            member: member.to_owned(),
            class: self
                .inst(id)
                .map(|i| i.class.to_string())
                .unwrap_or_default(),
            name: self.full_name(id).unwrap_or_default(),
        }
    }

    /// Reads a property. An unset property reads as the class default, or as nil if the
    /// class data gives none. `Name`, `Parent` and `ClassName` are properties too.
    /// Fails for a property the class does not have.
    pub fn get(&self, id: InstanceId, property: &str) -> Result<Value, Error> {
        let instance = self.inst(id)?;
        match property {
            "Name" => return Ok(Value::String(instance.name.clone())),
            "Parent" => return Ok(Value::Instance(instance.parent)),
            "ClassName" => return Ok(Value::String(instance.class.clone())),
            _ => {}
        }
        match self.member(instance, property) {
            Some(member) if member.info.is_some() => {
                Ok(self.current_of(instance, property, Some(member)))
            }
            _ => Err(self.not_a_member(id, property)),
        }
    }

    /// What the instance's class has under a property's name.
    fn member<'a>(&self, instance: &'a Instance, property: &str) -> Option<&'a Member> {
        self.classes.member(instance.info.as_ref()?, property)
    }

    /// The property's value: for a view, read from the property it is a view of.
    fn current(&self, instance: &Instance, property: &str) -> Value {
        self.current_of(instance, property, self.member(instance, property))
    }

    fn current_of(&self, instance: &Instance, property: &str, member: Option<&Member>) -> Value {
        if let Some(link) = member.and_then(|member| member.link.as_ref()) {
            if let Some(view) = link.view(property) {
                return (view.get)(&self.stored(instance, &link.stored));
            }
        }
        if let Some(spread) = member.and_then(|member| member.spread.as_ref()) {
            if let Some(first) = spread.over.first() {
                return self.stored(instance, first);
            }
        }
        match instance.properties.get(property) {
            Some(value) => value.clone(),
            None => member
                .and_then(|member| member.default.clone())
                .unwrap_or(Value::Nil),
        }
    }

    /// A number that is another each time a property of the instance changes, other than
    /// where it is and how it moves. Whoever reads many properties at every step keeps
    /// what it read for as long as this stays the same.
    pub fn settings_revision(&self, id: InstanceId) -> Result<u64, Error> {
        Ok(self.inst(id)?.settings)
    }

    /// A number that is another each time an instance comes under this one or leaves it,
    /// or one of those under it, or it itself, is renamed or has a property changed. What
    /// a simulation or an animation writes at every step does not count. Whoever goes over
    /// all that is under an instance at every step keeps what it found for as long as this
    /// stays the same.
    pub fn below_revision(&self, id: InstanceId) -> Result<u64, Error> {
        let below = self.inst(id)?.below;
        self.counts_below.set(true);
        Ok(below)
    }

    /// Counts a change at an instance for all it is under.
    fn stir(&mut self, id: Option<InstanceId>) {
        // Nobody has a number that would have to be another.
        if !self.counts_below.get() {
            return;
        }
        let mut next = id;
        while let Some(instance) = next.and_then(|id| self.inst_mut(id).ok()) {
            instance.below += 1;
            next = instance.parent;
        }
    }

    /// The stored value, else the class default, else nil.
    pub(super) fn stored(&self, instance: &Instance, property: &str) -> Value {
        instance
            .properties
            .get(property)
            .or_else(|| self.member(instance, property)?.default.as_ref())
            .cloned()
            .unwrap_or(Value::Nil)
    }

    /// A number that changes whenever one of the instance's properties does, but for
    /// its name and its parent: for what is made from many properties and kept.
    pub fn edits(&self, id: InstanceId) -> Result<u32, Error> {
        Ok(self.inst(id)?.edits)
    }

    /// A number that changes whenever an instance enters the tree, leaves it or moves
    /// in it: for a list of some of its instances that is kept.
    pub fn moves(&self) -> u64 {
        self.moves
    }

    /// How many instances were made before this one.
    pub(crate) fn serial(&self, id: InstanceId) -> Result<u64, Error> {
        Ok(self.inst(id)?.serial)
    }

    /// The properties that were explicitly set, sorted by name. This includes ones the
    /// class data does not know, and excludes `Name` and `Parent`. A view holds no
    /// value, so it is not listed; the property it is a view of is.
    pub fn properties(
        &self,
        id: InstanceId,
    ) -> Result<impl Iterator<Item = (&str, &Value)> + '_, Error> {
        Ok(self
            .inst(id)?
            .properties
            .iter()
            .map(|(name, value)| (&**name, value)))
    }

    /// The value that was explicitly set under exactly this name, as
    /// [`properties`](Self::properties) lists it; `None` if none was.
    pub fn set_value(&self, id: InstanceId, property: &str) -> Result<Option<&Value>, Error> {
        Ok(self.inst(id)?.properties.get(property))
    }

    /// Sets a property and queues `Changed` and its `PropertyChanged`. Setting an equal
    /// value changes nothing and queues nothing. Fails for a property the class does
    /// not have, a read-only one, or a value of the wrong type; see
    /// [`ValueType::coerce`] for the conversions accepted.
    ///
    /// A property the class data links to others (see [`PropertyLink`](crate::tree::classdb::PropertyLink)) changes the
    /// one stored value, whichever of them is set, and queues the two signals for each
    /// property the link names, in its order. Where the link has the new value
    /// [pull](crate::tree::classdb::Pull) another property along, that one is set too.
    pub fn set(&mut self, id: InstanceId, property: &str, value: Value) -> Result<(), Error> {
        let pulled = self.set_first(id, property, value)?;
        self.pull(id, pulled)
    }

    /// Sets a property as [`set`](Self::set) does, but for what it pulls along, which it
    /// returns for [`pull`](Self::pull). For a host that delivers events at once: a
    /// listener of the first change, run between the two, finds the other as it was.
    pub fn set_first(
        &mut self,
        id: InstanceId,
        property: &str,
        value: Value,
    ) -> Result<Option<Pull>, Error> {
        let instance = self.inst(id)?;
        match property {
            "Name" => {
                let Value::String(name) = coerce(property, &ValueType::String, value)? else {
                    return Ok(None);
                };
                if instance.name != name {
                    let parent = instance.parent;
                    self.inst_mut(id)?.name = name;
                    self.stir(Some(id));
                    self.note(|| TreeChange::Property {
                        id,
                        property: "Name".into(),
                    });
                    self.queue_changed(id, property);
                    if let Some(parent) = parent {
                        self.fire_named(parent, CHILD_RENAMED, &[Value::Instance(Some(id))]);
                    }
                }
                Ok(None)
            }
            "Parent" => match value {
                Value::Nil => self.set_parent(id, None).map(|()| None),
                Value::Instance(parent) => self.set_parent(id, parent).map(|()| None),
                other => Err(wrong_type(property, &ValueType::Instance, &other)),
            },
            "ClassName" => Err(Error::ReadOnly {
                property: property.to_owned(),
            }),
            _ => {
                let member = self.member(instance, property);
                let Some(info) = member.and_then(|member| member.info.as_ref()) else {
                    return Err(self.not_a_member(id, property));
                };
                if info.tags.read_only {
                    return Err(Error::ReadOnly {
                        property: property.to_owned(),
                    });
                }
                let name = info.name.clone();
                let value = coerce(property, &info.value_type, value)?;
                if let Value::Instance(Some(target)) = value {
                    self.inst(target)?;
                }
                self.assign(id, name, value, false)
            }
        }
    }

    /// Sets what a property that was set pulls along with it.
    pub fn pull(&mut self, id: InstanceId, pulled: Option<Pull>) -> Result<(), Error> {
        match pulled {
            Some(Pull { name, to, .. }) => self.set_unchecked(id, &name, to),
            None => Ok(()),
        }
    }

    /// Sets a property as [`set`](Self::set) does, but queues no events. For the
    /// simulation, whose moves of a part are not announced through `Changed`.
    pub fn set_quietly(
        &mut self,
        id: InstanceId,
        property: &str,
        value: Value,
    ) -> Result<(), Error> {
        self.quietly(|model| model.set(id, property, value))
    }

    /// Where an instance is, or how it is posed: its `CFrame` or its `Transform`, read as
    /// [`read`](Self::read) reads it. For what looks at a great many at every step.
    pub fn place(&self, id: InstanceId, property: &str) -> Option<CFrame> {
        if PLACES.contains(&property) {
            if let Some(Value::CFrame(at)) = self.inst(id).ok()?.properties.get(property) {
                return Some(*at);
            }
        }
        self.read(id).cframe(property)
    }

    /// Puts an instance somewhere, or poses it: sets its `CFrame` or its `Transform` as
    /// [`set_quietly`](Self::set_quietly) does. For what moves a great many at every step.
    pub fn place_quietly(
        &mut self,
        id: InstanceId,
        property: &str,
        to: CFrame,
    ) -> Result<(), Error> {
        let instance = self.inst_mut(id)?;
        let name = match instance.properties.get_mut(property) {
            Some((name, Value::CFrame(at))) if PLACES.contains(&property) => {
                if *at == to {
                    return Ok(());
                }
                name.clone()
            }
            // One that has never been put anywhere, or has no such property.
            _ => return self.set_quietly(id, property, Value::CFrame(to)),
        };
        self.note_property(id, &name);
        self.note_place(id, &name);
        let instance = self.inst_mut(id)?;
        instance.settings += u64::from(!is_motion(property));
        instance.edits = instance.edits.wrapping_add(1);
        if let Some((_, at)) = instance.properties.get_mut(property) {
            *at = Value::CFrame(to);
        }
        Ok(())
    }

    /// Does something with none of the events it would queue.
    fn quietly<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> R {
        let queued = self.pending.len();
        self.quiet = true;
        let result = act(self);
        self.quiet = false;
        self.pending.truncate(queued);
        result
    }

    /// As [`set`](Self::set), but without the checks: the property need not be known to
    /// the class data, may be read-only, and takes any value. For the place loader.
    /// `Name`, `Parent` and `ClassName` still go through `set`. A view still sets the
    /// property it is a view of; only a value the view cannot take is stored under the
    /// view's own name.
    pub fn set_unchecked(
        &mut self,
        id: InstanceId,
        property: &str,
        value: Value,
    ) -> Result<(), Error> {
        match property {
            "Name" | "Parent" | "ClassName" => self.set(id, property, value),
            _ => {
                let pulled = self.assign(id, property.into(), value, true)?;
                self.pull(id, pulled)
            }
        }
    }

    /// Sets a property as [`set_unchecked`](Self::set_unchecked) does, but queues no
    /// events. For a value scripts see through signals of its own, as attributes are.
    pub fn set_unchecked_quietly(
        &mut self,
        id: InstanceId,
        property: &str,
        value: Value,
    ) -> Result<(), Error> {
        self.quietly(|model| model.set_unchecked(id, property, value))
    }

    /// Stores a value that has passed the checks, through the property's link if it
    /// has one. `lenient` keeps a value the link turns down, as it was given. Returns what
    /// the change pulls along.
    fn assign(
        &mut self,
        id: InstanceId,
        property: Rc<str>,
        value: Value,
        lenient: bool,
    ) -> Result<Option<Pull>, Error> {
        let instance = self.inst(id)?;
        let info = instance.info.clone();
        let member = info
            .as_ref()
            .and_then(|info| self.classes.member(info, &property));
        let Some(link) = member.and_then(|member| member.link.as_ref()) else {
            if let Some(spread) = member.and_then(|member| member.spread.as_ref()) {
                for name in &spread.over {
                    self.assign(id, name.clone(), value.clone(), lenient)?;
                }
                return Ok(None);
            }
            match member.and_then(|member| member.read_by.as_ref()) {
                Some(spread) => {
                    let fires = [property.clone(), spread.name.clone()];
                    self.store(id, property, value, &fires)?;
                }
                None => {
                    self.store(id, property.clone(), value, &[property])?;
                }
            }
            return Ok(None);
        };
        let converted = match link.view(&property) {
            Some(view) => {
                let now = self.stored(instance, &link.stored);
                if (view.get)(&now) == value {
                    return Ok(None);
                }
                (view.set)(&now, value.clone())
            }
            None => match link.normalize {
                Some(normalize) => normalize(value.clone()),
                None => Some(value.clone()),
            },
        };
        match converted {
            Some(converted) => {
                let pull = link.pulls.iter().find(|pull| pull.when == converted);
                let changed = self.store(id, link.stored.clone(), converted, &link.fires)?;
                Ok(pull.filter(|_| changed).cloned())
            }
            None => {
                if lenient {
                    self.store(id, property.clone(), value, &[property])?;
                }
                Ok(None)
            }
        }
    }

    /// Stores the value under exactly that name and, if that changed it, queues the
    /// change signals of each property in `fires`. Returns whether it did.
    fn store(
        &mut self,
        id: InstanceId,
        property: Rc<str>,
        value: Value,
        fires: &[Rc<str>],
    ) -> Result<bool, Error> {
        let instance = self.inst(id)?;
        let unchanged = match instance.properties.get(&property) {
            Some(stored) => *stored == value,
            None => {
                let member = self.member(instance, &property);
                member.and_then(|member| member.default.as_ref()) == Some(&value)
            }
        };
        if !unchanged {
            self.note_property(id, &property);
            self.note_place(id, &property);
            let is_setting = !is_motion(&property);
            if is_setting && !POSING.contains(&&*property) {
                self.stir(Some(id));
            }
            let instance = self.inst_mut(id)?;
            instance.settings += u64::from(is_setting);
            instance.edits = instance.edits.wrapping_add(1);
            if *property == *tags::PROPERTY {
                // Tags are told of through their own signals, never as a property.
                let before = instance.properties.insert(property, value.clone());
                self.retag(id, before.as_ref(), &value);
                return Ok(true);
            }
            let named = matches!(value, Value::Instance(Some(_))).then(|| value.clone());
            let before = instance.properties.insert(property, value);
            // The new one is counted first: it may be the same instance.
            if let Some(Value::Instance(Some(target))) = named {
                self.now_named(target);
            }
            if let Some(before) = before {
                self.no_longer_named(&before);
            }
            for name in fires {
                self.queue_changed(id, name);
            }
        }
        Ok(!unchanged)
    }

    /// Puts a property back to its class's default.
    pub fn reset(&mut self, id: InstanceId, property: &str) -> Result<(), Error> {
        let classes = self.classes.clone();
        let class = self.inst(id)?.class.clone();
        let Some(info) = classes.property(&class, property) else {
            return Err(self.not_a_member(id, property));
        };
        if info.tags.read_only {
            return Err(Error::ReadOnly {
                property: property.to_owned(),
            });
        }
        if let Some(spread) = classes.spread(&class, property) {
            for name in &spread.over {
                self.reset(id, name)?;
            }
            return Ok(());
        }
        let link = classes.link(&class, property);
        let stored = link.map_or(property, |link| &*link.stored);
        let default = match classes.default(&class, stored) {
            Some(default) => default.clone(),
            None if info.value_type == ValueType::Instance => Value::Instance(None),
            None => Value::Nil,
        };
        self.set_unchecked(id, stored, default)
    }

    /// Puts a stored property back as [`set_value`](Self::set_value) gave it: to that
    /// value, or to not being set at all. For an editor, which takes back what was done. The
    /// name is the stored one, and not that of a view of it.
    pub fn put_back(
        &mut self,
        id: InstanceId,
        stored: &str,
        value: Option<Value>,
    ) -> Result<(), Error> {
        let instance = self.inst(id)?;
        let Some(name) = instance.properties.name(stored) else {
            return match value {
                Some(value) => self.set_unchecked(id, stored, value),
                None => Ok(()),
            };
        };
        // Told of as any change is, whatever it is stored as after.
        let member = self.member(instance, stored);
        let default = member.and_then(|member| member.default.clone());
        let fires = match member.and_then(|member| member.link.as_ref()) {
            Some(link) => link.fires.to_vec(),
            None => vec![name.clone()],
        };
        let unset = value.is_none();
        let value = value.or(default).unwrap_or(Value::Nil);
        self.store(id, name, value, &fires)?;
        if unset {
            self.inst_mut(id)?.properties.remove(stored);
        }
        Ok(())
    }

    /// Whether a property was set to something other than its class's default.
    pub fn is_modified(&self, id: InstanceId, property: &str) -> Result<bool, Error> {
        let instance = self.inst(id)?;
        match property {
            "Name" => return Ok(instance.name != instance.class),
            "Parent" => return Ok(instance.parent.is_some()),
            _ => {}
        }
        if self.classes.property(&instance.class, property).is_none() {
            return Err(self.not_a_member(id, property));
        }
        let is_set = |stored: &str| {
            let default = self.classes.default(&instance.class, stored);
            match instance.properties.get(stored) {
                None => false,
                Some(Value::Nil | Value::Instance(None)) => {
                    default.is_some_and(|d| *d != Value::Nil)
                }
                Some(set) => Some(set) != default,
            }
        };
        if let Some(spread) = self.classes.spread(&instance.class, property) {
            return Ok(spread.over.iter().any(|name| is_set(name)));
        }
        let link = self.classes.link(&instance.class, property);
        Ok(is_set(link.map_or(property, |link| &*link.stored)))
    }

    /// Queues the signals of a change of the property. A value object's `Changed` tells
    /// of its `Value` alone, and gives the value and not its name.
    pub(crate) fn queue_changed(&mut self, id: InstanceId, property: &str) {
        if self.quiet {
            return;
        }
        let Ok(instance) = self.inst(id) else { return };
        let told = !instance.connections.is_empty();
        let heard = self.listens(self.root, ITEM_CHANGED);
        if !told && !heard {
            return;
        }
        let name: Rc<str> = property.into();
        if told {
            let instance = self.inst(id).ok();
            let is_value = self.is_a(id, value_objects::CLASS) == Ok(true);
            if !is_value {
                // Attributes have signals of their own.
                if !matches!(property, "Attributes" | "AttributesMore") {
                    self.queue(id, &Signal::Changed, &[Value::String(name.clone())]);
                }
            } else if property == value_objects::VALUE {
                if let Some(value) = instance.map(|instance| self.current(instance, property)) {
                    self.queue(id, &Signal::Changed, &[value]);
                }
            }
            self.queue(id, &Signal::PropertyChanged(name.clone()), &[]);
        }
        let root = self.root;
        if heard && self.is_descendant_of(id, root) == Ok(true) {
            let args = [Value::Instance(Some(id)), Value::String(name)];
            self.fire_named(root, ITEM_CHANGED, &args);
        }
    }

    // ----- The tree -----

    /// Moves an instance under a new parent, or under none, and queues the events in
    /// the observed order. Setting the parent it already has does nothing. Fails if the
    /// parent is locked or the move would make a cycle.
    pub fn set_parent(&mut self, id: InstanceId, parent: Option<InstanceId>) -> Result<(), Error> {
        let instance = self.inst(id)?;
        let new_parent = match parent {
            Some(parent) => Some((parent, self.inst(parent)?)),
            None => None,
        };
        if instance.parent == parent {
            return Ok(());
        }
        if instance.parent_locked {
            return Err(Error::ParentLocked {
                name: instance.name.to_string(),
                new_parent: new_parent.map(|(_, p)| p.name.to_string()),
            });
        }
        if let Some((parent, _)) = new_parent {
            if parent == id {
                return Err(Error::OwnParent {
                    name: self.full_name(id)?,
                });
            }
            if self.chain_from(Some(parent)).any(|a| a == id) {
                return Err(Error::CircularParent {
                    name: instance.name.to_string(),
                    target: self.full_name(parent)?,
                });
            }
        }
        self.reparent(id, parent);
        Ok(())
    }

    /// Which of its parent's children an instance is, from 0. `None` with no parent.
    pub fn place_among(&self, id: InstanceId) -> Result<Option<usize>, Error> {
        let Some(parent) = self.inst(id)?.parent else {
            return Ok(None);
        };
        let children = &self.inst(parent)?.children;
        Ok(children.iter().position(|child| *child == id))
    }

    /// Makes an instance that one of its parent's children, or the last if there are not so
    /// many. Scripts cannot, and are told of nothing: it is for an editor, which puts what it
    /// took away back where it was.
    pub fn put_among(&mut self, id: InstanceId, at: usize) -> Result<(), Error> {
        let Some(parent) = self.inst(id)?.parent else {
            return Ok(());
        };
        let children = &mut self.inst_mut(parent)?.children;
        let Some(now) = children.iter().position(|child| *child == id) else {
            return Ok(());
        };
        children.remove(now);
        let at = at.min(children.len());
        children.insert(at, id);
        if at != now {
            self.moves += 1;
            self.stir(Some(parent));
        }
        Ok(())
    }

    /// Has `leaving` called with each instance that is about to leave the tree, and those
    /// under it, while they are still where they were. Its signals tell of them only
    /// after. One is told at a time.
    pub fn watch_leaving(&mut self, leaving: Leaving) {
        self.leaving = Some(leaving);
    }

    /// Does the move and queues its events. The caller has checked that it is allowed.
    fn reparent(&mut self, id: InstanceId, new_parent: Option<InstanceId>) {
        let Ok(old_parent) = self.inst(id).map(|i| i.parent) else {
            return;
        };
        if old_parent == new_parent {
            return;
        }
        let old_chain: Vec<InstanceId> = self.chain_from(old_parent).collect();
        let new_chain: Vec<InstanceId> = self.chain_from(new_parent).collect();
        let lost: Vec<InstanceId> = old_chain
            .iter()
            .copied()
            .filter(|a| !new_chain.contains(a))
            .collect();
        let gained: Vec<InstanceId> = new_chain
            .iter()
            .copied()
            .filter(|a| !old_chain.contains(a))
            .collect();
        let moved = self.subtree(id, false);
        let me = [Value::Instance(Some(id))];
        let root = self.root;
        let (was_in, is_in) = (old_chain.contains(&root), new_chain.contains(&root));
        if was_in && !is_in {
            if let Some(leaving) = self.leaving.clone() {
                leaving(self, &moved);
            }
        }
        if old_parent == Some(root) {
            self.fire_named(root, SERVICE_REMOVING, &me);
        }

        for &instance in &moved {
            let args = [Value::Instance(Some(instance))];
            for &ancestor in &lost {
                self.queue(ancestor, &Signal::DescendantRemoving, &args);
            }
        }
        if let Some(old) = old_parent {
            if let Ok(parent) = self.inst_mut(old) {
                if let Some(at) = parent.children.iter().position(|child| *child == id) {
                    parent.children.remove(at);
                }
            }
            self.queue(old, &Signal::ChildRemoved, &me);
        }

        if let Ok(instance) = self.inst_mut(id) {
            instance.parent = new_parent;
        }
        self.moves += 1;
        self.stir(old_parent);
        self.stir(new_parent);
        self.note(|| TreeChange::Parent {
            id,
            from: old_parent,
        });
        self.note_coming(&moved, &old_chain);
        if let Some(new) = new_parent {
            if let Ok(parent) = self.inst_mut(new) {
                parent.children.push(id);
            }
        }

        for &instance in &moved {
            let args = [Value::Instance(Some(instance))];
            for &ancestor in &gained {
                self.queue(ancestor, &Signal::DescendantAdded, &args);
            }
        }
        if let Some(new) = new_parent {
            self.queue(new, &Signal::ChildAdded, &me);
        }

        let args = [Value::Instance(Some(id)), Value::Instance(new_parent)];
        let mut deepest_first = self.subtree(id, true);
        deepest_first.reverse();
        for instance in deepest_first {
            self.queue(instance, &Signal::AncestryChanged, &args);
        }
        self.queue_changed(id, "Parent");
        if new_parent == Some(root) {
            self.fire_named(root, SERVICE_ADDED, &me);
        }
        if was_in && is_in {
            self.fire_named(root, MOVED_WITHIN, &me);
        }
        if self.tag_index.used && was_in != is_in {
            self.tagged_moved(&moved, is_in);
        }
    }
}

fn wrong_type(property: &str, expected: &ValueType, got: &Value) -> Error {
    Error::WrongType {
        property: property.to_owned(),
        expected: expected.type_name().to_owned(),
        got: got.type_name().to_owned(),
    }
}

fn coerce(property: &str, expected: &ValueType, value: Value) -> Result<Value, Error> {
    expected
        .coerce(value)
        .map_err(|got| wrong_type(property, expected, &got))
}
