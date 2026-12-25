//! The instance tree and its signals.
//!
//! The tree never calls a listener. A change queues [`PendingCall`]s; the host takes
//! them out and runs them while holding no borrow of the [`DataModel`], so a listener
//! can read and change the tree.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::rc::Rc;

use crate::classes::value_objects;
use crate::tree::classdb::ClassDb;
use crate::tree::placed::{Marks, Places};
use crate::tree::tags::{self, TagIndex};
use crate::value::{Value, ValueType};

/// The class name of the root instance.
pub const ROOT_CLASS: &str = "DataModel";

/// How many rounds [`flush`] runs before it gives up.
pub const FLUSH_DEPTH_LIMIT: usize = 80;

/// The signal a parent fires when a child takes another name. Argument: the child. It is
/// for the host: no event of a script's has a space in its name.
pub const CHILD_RENAMED: &str = "Child renamed";

/// The signal the root fires when an instance goes from one parent in the tree to another,
/// for which the root sees nothing added or removed. Argument: the instance, with all that
/// is under it. It is for the host too.
pub const MOVED_WITHIN: &str = "Moved within";

/// The signals of the root for a service that comes and one that is about to go.
/// Argument: the service.
const SERVICE_ADDED: &str = "ServiceAdded";
const SERVICE_REMOVING: &str = "ServiceRemoving";

/// Marks a connection that is still connected; see `Connection::cutoff`.
const CONNECTED: u64 = u64::MAX;

/// Names one instance of one [`DataModel`]. An id whose instance has been released is
/// stale: it is rejected and never names a later instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceId {
    index: u32,
    generation: u32,
}

/// Names one connection of a listener to a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnectionId(u64);

/// A signal of an instance.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Signal {
    /// Any property changed. Argument: the property name.
    Changed,
    /// The named property changed. No arguments.
    PropertyChanged(Rc<str>),
    /// A child was added. Argument: the child.
    ChildAdded,
    /// A child was removed. Argument: the child.
    ChildRemoved,
    /// A descendant was added. Argument: the descendant.
    DescendantAdded,
    /// A descendant is being removed. Argument: the descendant.
    DescendantRemoving,
    /// The parent of the instance or of an ancestor changed. Arguments: the instance
    /// whose parent changed, and its new parent.
    AncestryChanged,
    /// The instance is being destroyed. No arguments.
    Destroying,
    /// A signal the tree does not fire itself, such as a service's per-step signal.
    Named(Rc<str>),
}

impl Signal {
    /// The signal for a change of the named property.
    pub fn property_changed(name: impl Into<Rc<str>>) -> Signal {
        Signal::PropertyChanged(name.into())
    }

    /// A signal a service fires itself.
    pub fn named(name: impl Into<Rc<str>>) -> Signal {
        Signal::Named(name.into())
    }
}

/// One change to the tree, as the journal records it; see
/// [`DataModel::record_changes`]. It says what changed and not what to: whoever reads
/// the journal reads the tree as it is by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeChange {
    /// A stored property took another value, under exactly this name: the name
    /// [`DataModel::properties`] lists it by. `Name` is recorded too.
    Property {
        /// The instance.
        id: InstanceId,
        /// The stored property.
        property: Rc<str>,
    },
    /// An instance went under another parent, or under none. A destroyed instance
    /// and each of its descendants is recorded as going under none.
    Parent {
        /// The instance.
        id: InstanceId,
        /// The parent it had before.
        from: Option<InstanceId>,
    },
}

/// What a connection calls.
pub type Listener = Rc<dyn Fn(&[Value])>;

/// One queued call of one listener.
#[derive(Clone)]
pub struct PendingCall {
    connection: ConnectionId,
    listener: Listener,
    args: Rc<[Value]>,
    seq: u64,
    cutoff: Rc<Cell<u64>>,
}

impl PendingCall {
    /// The connection the call is for.
    pub fn connection(&self) -> ConnectionId {
        self.connection
    }

    /// The listener to call.
    pub fn listener(&self) -> &Listener {
        &self.listener
    }

    /// The arguments to call it with.
    pub fn args(&self) -> &[Value] {
        &self.args
    }

    /// Whether the call should still be made. It is false once the connection has been
    /// disconnected, with one exception: a connection that ended because its instance
    /// was destroyed still receives the events queued by that destruction.
    pub fn is_live(&self) -> bool {
        self.seq < self.cutoff.get()
    }

    /// Calls the listener if the call is still live. Returns whether it was called.
    pub fn invoke(&self) -> bool {
        let live = self.is_live();
        if live {
            (self.listener)(&self.args);
        }
        live
    }
}

impl fmt::Debug for PendingCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingCall")
            .field("connection", &self.connection)
            .field("args", &self.args)
            .finish_non_exhaustive()
    }
}

/// Why an operation on the tree failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The instance has no such property.
    NotAMember {
        /// The name that was looked up.
        member: String,
        /// The instance's class.
        class: String,
        /// The instance's full name.
        name: String,
    },
    /// The instance's parent can no longer change: it was destroyed, or it is the root.
    ParentLocked {
        /// The instance's name.
        name: String,
        /// The name of the parent that was asked for, if any.
        new_parent: Option<String>,
    },
    /// The new parent is the instance itself.
    OwnParent {
        /// The instance's full name.
        name: String,
    },
    /// The new parent is one of the instance's descendants.
    CircularParent {
        /// The instance's name.
        name: String,
        /// The full name of the parent that was asked for.
        target: String,
    },
    /// The class is unknown or cannot be created.
    UnableToCreate {
        /// The class that was asked for.
        class: String,
    },
    /// The class is unknown or is not a service.
    NotAService {
        /// The class that was asked for.
        class: String,
    },
    /// The property cannot be set.
    ReadOnly {
        /// The property.
        property: String,
    },
    /// The value is of the wrong type for the property.
    WrongType {
        /// The property.
        property: String,
        /// The type name the property wants.
        expected: String,
        /// The type name of the value given.
        got: String,
    },
    /// The id names an instance that has been released, or one of another `DataModel`.
    StaleInstance,
    /// Only a destroyed instance with no children can be released.
    NotReleasable,
    /// Listeners kept firing signals for more rounds than the limit.
    FlushDepthExceeded {
        /// The limit that was reached.
        limit: usize,
    },
    /// The `DataModel` was already borrowed when `flush` needed it.
    Busy,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotAMember {
                member,
                class,
                name,
            } => write!(f, "{member} is not a valid member of {class} \"{name}\""),
            Error::ParentLocked { name, new_parent } => write!(
                f,
                "The Parent property of {name} is locked, current parent: NULL, new parent {}",
                new_parent.as_deref().unwrap_or("NULL")
            ),
            Error::OwnParent { name } => write!(f, "Attempt to set {name} as its own parent"),
            Error::CircularParent { name, target } => write!(
                f,
                "Attempt to set parent of {name} to {target} would result in circular reference"
            ),
            Error::UnableToCreate { class } => {
                write!(f, "Unable to create an Instance of type \"{class}\"")
            }
            Error::NotAService { class } => write!(f, "'{class}' is not a valid Service name"),
            Error::ReadOnly { property } => {
                write!(
                    f,
                    "Unable to assign property {property}. Property is read only"
                )
            }
            Error::WrongType {
                property,
                expected,
                got,
            } => write!(
                f,
                "Unable to assign property {property}. {expected} expected, got {got}"
            ),
            Error::StaleInstance => write!(f, "The instance no longer exists"),
            Error::NotReleasable => write!(
                f,
                "Only a destroyed instance with no children can be released"
            ),
            Error::FlushDepthExceeded { limit } => {
                write!(f, "Maximum event re-entrancy depth exceeded ({limit})")
            }
            Error::Busy => write!(f, "The DataModel is in use"),
        }
    }
}

impl std::error::Error for Error {}

struct Connection {
    id: ConnectionId,
    signal: Signal,
    listener: Listener,
    /// Queued calls numbered below this are delivered. `CONNECTED` while connected,
    /// zero after a disconnect, and the queue position at the end of a destruction.
    cutoff: Rc<Cell<u64>>,
}

/// Names the journal of one that [follows](DataModel::follow) the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follower(usize);

/// The most changes kept for a follower that does not read them.
const MOST_FOLLOWED: usize = 1 << 20;

/// The properties a simulation writes at every step.
const MOTION: [&str; 3] = [
    "CFrame",
    "AssemblyLinearVelocity",
    "AssemblyAngularVelocity",
];

/// Whether a property is one a simulation writes at every step.
pub fn is_motion(property: &str) -> bool {
    MOTION.contains(&property)
}

pub(super) struct Instance {
    pub(super) class: Rc<str>,
    /// How many instances were made before it.
    serial: u64,
    name: Rc<str>,
    parent: Option<InstanceId>,
    children: Vec<InstanceId>,
    properties: BTreeMap<Rc<str>, Value>,
    /// How many times a property other than those of [`MOTION`] changed.
    settings: u64,
    connections: Vec<Connection>,
    pub(super) destroyed: bool,
    parent_locked: bool,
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

/// Owns every instance of one tree.
pub struct DataModel {
    classes: Rc<ClassDb>,
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// How many instances have been made, and those there are of each class, in the
    /// order they were made.
    made: u64,
    of_class: HashMap<Rc<str>, BTreeMap<u64, InstanceId>>,
    root: InstanceId,
    connections: HashMap<ConnectionId, InstanceId>,
    next_connection: u64,
    pending: Vec<PendingCall>,
    next_seq: u64,
    /// How many times an instance has been moved in the tree.
    moves: u64,
    /// The tagged instances in the tree.
    pub(crate) tag_index: TagIndex,
    /// The changes made since the journal was last taken, if it is kept.
    journal: Option<Vec<TreeChange>>,
    /// The changes each follower has not read yet; none for one that fell too far behind.
    followed: RefCell<Vec<Option<Vec<TreeChange>>>>,
    /// Told of what is about to leave the tree, while it is still where it was.
    leaving: Option<Leaving>,
    /// Where what moves was, while that is recorded.
    pub(super) places: Places,
    /// What other crates keep with an instance, one thing of each type.
    attached: RefCell<HashMap<(InstanceId, TypeId), Rc<dyn Any>>>,
}

impl fmt::Debug for DataModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataModel")
            .field("instances", &(self.slots.len() - self.free.len()))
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
            of_class: HashMap::new(),
            root: InstanceId {
                index: 0,
                generation: 0,
            },
            connections: HashMap::new(),
            next_connection: 0,
            pending: Vec::new(),
            next_seq: 0,
            moves: 0,
            tag_index: TagIndex::default(),
            journal: None,
            followed: RefCell::new(Vec::new()),
            leaving: None,
            places: Places::default(),
            attached: RefCell::new(HashMap::new()),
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
            class: class.clone(),
            serial,
            name,
            parent: None,
            children: Vec::new(),
            properties: BTreeMap::new(),
            settings: 0,
            connections: Vec::new(),
            destroyed: false,
            parent_locked: false,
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

    /// Every instance there is, as [`instances_of`](Self::instances_of) finds them, class
    /// by class.
    pub fn instances(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.of_class
            .values()
            .flat_map(|made| made.values().copied())
    }

    pub(super) fn inst(&self, id: InstanceId) -> Result<&Instance, Error> {
        self.slots
            .get(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.instance.as_ref())
            .ok_or(Error::StaleInstance)
    }

    pub(super) fn inst_mut(&mut self, id: InstanceId) -> Result<&mut Instance, Error> {
        self.slots
            .get_mut(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.instance.as_mut())
            .ok_or(Error::StaleInstance)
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
        let root = self.inst(self.root).ok()?;
        root.children
            .iter()
            .copied()
            .find(|&child| self.inst(child).is_ok_and(|c| &*c.class == class))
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
                Ok(instance) if !instance.destroyed => instance.destroyed = true,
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
        let cutoff = self.next_seq;
        for current in done {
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

    /// Frees a destroyed instance. The host calls this when nothing refers to the
    /// instance any more; from then on its id is stale. Fails unless the instance is
    /// destroyed and has no children.
    pub fn release(&mut self, id: InstanceId) -> Result<(), Error> {
        let instance = self.inst(id)?;
        if !instance.destroyed || !instance.children.is_empty() {
            return Err(Error::NotReleasable);
        }
        let slot = self
            .slots
            .get_mut(id.index as usize)
            .ok_or(Error::StaleInstance)?;
        if let Some(instance) = slot.instance.take() {
            if let Some(made) = self.of_class.get_mut(&instance.class) {
                made.remove(&instance.serial);
            }
            for connection in instance.connections {
                connection.cutoff.set(0);
                self.connections.remove(&connection.id);
            }
        }
        self.attached.borrow_mut().retain(|key, _| key.0 != id);
        // A slot whose generation would wrap is retired, so no id is ever reused.
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(id.index);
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
        let kept = attached
            .entry((id, TypeId::of::<T>()))
            .or_insert_with(|| Rc::new(T::default()));
        Rc::clone(kept)
            .downcast::<T>()
            .map_err(|_| Error::StaleInstance)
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
        if self.classes.property(&instance.class, property).is_none() {
            return Err(self.not_a_member(id, property));
        }
        Ok(self.current(instance, property))
    }

    /// The property's value: for a view, read from the property it is a view of.
    fn current(&self, instance: &Instance, property: &str) -> Value {
        if let Some(link) = self.classes.link(&instance.class, property) {
            if let Some(view) = link.view(property) {
                return (view.get)(&self.stored(instance, &link.stored));
            }
        }
        if let Some(spread) = self.classes.spread(&instance.class, property) {
            if let Some(first) = spread.over.first() {
                return self.stored(instance, first);
            }
        }
        self.stored(instance, property)
    }

    /// A number that is another each time a property of the instance changes, other than
    /// where it is and how it moves. Whoever reads many properties at every step keeps
    /// what it read for as long as this stays the same.
    pub fn settings_revision(&self, id: InstanceId) -> Result<u64, Error> {
        Ok(self.inst(id)?.settings)
    }

    /// The stored value, else the class default, else nil.
    pub(super) fn stored(&self, instance: &Instance, property: &str) -> Value {
        instance
            .properties
            .get(property)
            .or_else(|| self.classes.default(&instance.class, property))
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
    /// property the link names, in its order.
    pub fn set(&mut self, id: InstanceId, property: &str, value: Value) -> Result<(), Error> {
        let instance = self.inst(id)?;
        match property {
            "Name" => {
                let Value::String(name) = coerce(property, &ValueType::String, value)? else {
                    return Ok(());
                };
                if instance.name != name {
                    let parent = instance.parent;
                    self.inst_mut(id)?.name = name;
                    self.note(|| TreeChange::Property {
                        id,
                        property: "Name".into(),
                    });
                    self.queue_changed(id, property);
                    if let Some(parent) = parent {
                        self.fire_named(parent, CHILD_RENAMED, &[Value::Instance(Some(id))]);
                    }
                }
                Ok(())
            }
            "Parent" => match value {
                Value::Nil => self.set_parent(id, None),
                Value::Instance(parent) => self.set_parent(id, parent),
                other => Err(wrong_type(property, &ValueType::Instance, &other)),
            },
            "ClassName" => Err(Error::ReadOnly {
                property: property.to_owned(),
            }),
            _ => {
                let Some(info) = self.classes.property(&instance.class, property) else {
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

    /// Sets a property as [`set`](Self::set) does, but queues no events. For the
    /// simulation, whose moves of a part are not announced through `Changed`.
    pub fn set_quietly(
        &mut self,
        id: InstanceId,
        property: &str,
        value: Value,
    ) -> Result<(), Error> {
        let queued = self.pending.len();
        let result = self.set(id, property, value);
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
            _ => self.assign(id, property.into(), value, true),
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
        let queued = self.pending.len();
        let result = self.set_unchecked(id, property, value);
        self.pending.truncate(queued);
        result
    }

    /// Stores a value that has passed the checks, through the property's link if it
    /// has one. `lenient` keeps a value the link turns down, as it was given.
    fn assign(
        &mut self,
        id: InstanceId,
        property: Rc<str>,
        value: Value,
        lenient: bool,
    ) -> Result<(), Error> {
        let classes = self.classes.clone();
        let instance = self.inst(id)?;
        let Some(link) = classes.link(&instance.class, &property) else {
            if let Some(spread) = classes.spread(&instance.class, &property) {
                for name in &spread.over {
                    self.assign(id, name.clone(), value.clone(), lenient)?;
                }
                return Ok(());
            }
            return match classes.spread_reading(&instance.class, &property) {
                Some(spread) => {
                    let fires = [property.clone(), spread.name.clone()];
                    self.store(id, property, value, &fires)
                }
                None => self.store(id, property.clone(), value, &[property]),
            };
        };
        let converted = match link.view(&property) {
            Some(view) => {
                let now = self.stored(instance, &link.stored);
                if (view.get)(&now) == value {
                    return Ok(());
                }
                (view.set)(&now, value.clone())
            }
            None => match link.normalize {
                Some(normalize) => normalize(value.clone()),
                None => Some(value.clone()),
            },
        };
        match converted {
            Some(converted) => self.store(id, link.stored.clone(), converted, &link.fires),
            None if lenient => self.store(id, property.clone(), value, &[property]),
            None => Ok(()),
        }
    }

    /// Stores the value under exactly that name and, if that changed it, queues the
    /// change signals of each property in `fires`.
    fn store(
        &mut self,
        id: InstanceId,
        property: Rc<str>,
        value: Value,
        fires: &[Rc<str>],
    ) -> Result<(), Error> {
        let instance = self.inst(id)?;
        let unchanged = match instance.properties.get(&property) {
            Some(stored) => *stored == value,
            None => self.classes.default(&instance.class, &property) == Some(&value),
        };
        if !unchanged {
            self.note(|| TreeChange::Property {
                id,
                property: property.clone(),
            });
            self.note_place(id, &property);
            let is_setting = !is_motion(&property);
            let instance = self.inst_mut(id)?;
            instance.settings += u64::from(is_setting);
            instance.edits = instance.edits.wrapping_add(1);
            if *property == *tags::PROPERTY {
                // Tags are told of through their own signals, never as a property.
                let before = instance.properties.insert(property, value.clone());
                self.retag(id, before.as_ref(), &value);
                return Ok(());
            }
            instance.properties.insert(property, value);
            for name in fires {
                self.queue_changed(id, name);
            }
        }
        Ok(())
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
        let name: Rc<str> = property.into();
        let Ok(instance) = self.inst(id) else { return };
        if !instance.connections.is_empty() {
            if !self.classes.is_a(&instance.class, value_objects::CLASS) {
                // Attributes have signals of their own.
                if !matches!(property, "Attributes" | "AttributesMore") {
                    self.queue(id, &Signal::Changed, &[Value::String(name.clone())]);
                }
            } else if property == value_objects::VALUE {
                let value = self.current(instance, property);
                self.queue(id, &Signal::Changed, &[value]);
            }
        }
        self.queue(id, &Signal::PropertyChanged(name.clone()), &[]);
        let root = self.root;
        let heard = self
            .inst(root)
            .is_ok_and(|root| !root.connections.is_empty());
        if heard && self.is_descendant_of(id, root) == Ok(true) {
            let args = [Value::Instance(Some(id)), Value::String(name)];
            self.fire_named(root, "ItemChanged", &args);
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

    /// Has `leaving` called with each instance that is about to leave the tree, and those
    /// under it, while they are still where they were. Its signals tell of them only
    /// after. One is told at a time.
    pub fn watch_leaving(&mut self, leaving: Leaving) {
        self.leaving = Some(leaving);
    }

    /// `start` and then each of its ancestors, nearest first.
    fn chain_from(&self, start: Option<InstanceId>) -> impl Iterator<Item = InstanceId> + '_ {
        let mut next = start;
        std::iter::from_fn(move || {
            let current = next?;
            next = self.inst(current).ok().and_then(|i| i.parent);
            Some(current)
        })
    }

    /// `id` and its descendants, parents before children. With `reverse_children`,
    /// each instance's children come last to first, so that reversing the whole list
    /// gives children before parents in insertion order.
    fn subtree(&self, id: InstanceId, reverse_children: bool) -> Vec<InstanceId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            out.push(current);
            if let Ok(instance) = self.inst(current) {
                if reverse_children {
                    stack.extend(instance.children.iter());
                } else {
                    stack.extend(instance.children.iter().rev());
                }
            }
        }
        out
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
                parent.children.retain(|&child| child != id);
            }
            self.queue(old, &Signal::ChildRemoved, &me);
        }

        if let Ok(instance) = self.inst_mut(id) {
            instance.parent = new_parent;
        }
        self.moves += 1;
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

    /// The instance's children, in the order they were added.
    pub fn children(&self, id: InstanceId) -> Result<Vec<InstanceId>, Error> {
        Ok(self.inst(id)?.children.clone())
    }

    /// Every instance under this one, parents before their children.
    pub fn descendants(&self, id: InstanceId) -> Result<Vec<InstanceId>, Error> {
        self.inst(id)?;
        let mut all = self.subtree(id, false);
        all.remove(0);
        Ok(all)
    }

    /// The first child with that name.
    pub fn find_first_child(
        &self,
        id: InstanceId,
        name: &str,
    ) -> Result<Option<InstanceId>, Error> {
        let instance = self.inst(id)?;
        Ok(instance
            .children
            .iter()
            .copied()
            .find(|&child| self.inst(child).is_ok_and(|c| &*c.name == name)))
    }

    /// The first child of exactly that class.
    pub fn find_first_child_of_class(
        &self,
        id: InstanceId,
        class: &str,
    ) -> Result<Option<InstanceId>, Error> {
        let instance = self.inst(id)?;
        Ok(instance
            .children
            .iter()
            .copied()
            .find(|&child| self.inst(child).is_ok_and(|c| &*c.class == class)))
    }

    /// The names from the topmost ancestor down to the instance, joined by dots. The
    /// root is left out, except when it is the instance asked about.
    pub fn full_name(&self, id: InstanceId) -> Result<String, Error> {
        self.inst(id)?;
        let mut names: Vec<&str> = self
            .chain_from(Some(id))
            .filter(|&a| a != self.root || a == id)
            .filter_map(|a| self.inst(a).ok().map(|i| &*i.name))
            .collect();
        names.reverse();
        Ok(names.join("."))
    }

    /// Whether the instance's class is `class` or inherits from it.
    pub fn is_a(&self, id: InstanceId, class: &str) -> Result<bool, Error> {
        Ok(self.classes.is_a(&self.inst(id)?.class, class))
    }

    /// Whether `ancestor` is the instance's parent, or its parent's parent, and so on.
    pub fn is_descendant_of(&self, id: InstanceId, ancestor: InstanceId) -> Result<bool, Error> {
        let parent = self.inst(id)?.parent;
        Ok(self.chain_from(parent).any(|a| a == ancestor))
    }

    // ----- Signals -----

    /// Connects a listener to a signal of an instance.
    pub fn connect(
        &mut self,
        id: InstanceId,
        signal: Signal,
        listener: Listener,
    ) -> Result<ConnectionId, Error> {
        let connection = ConnectionId(self.next_connection);
        self.inst_mut(id)?.connections.push(Connection {
            id: connection,
            signal,
            listener,
            cutoff: Rc::new(Cell::new(CONNECTED)),
        });
        self.next_connection += 1;
        self.connections.insert(connection, id);
        Ok(connection)
    }

    /// Ends a connection. Calls already queued for it are no longer live. Does nothing
    /// for a connection that has already ended.
    pub fn disconnect(&mut self, connection: ConnectionId) {
        let Some(id) = self.connections.remove(&connection) else {
            return;
        };
        if let Ok(instance) = self.inst_mut(id) {
            if let Some(at) = instance.connections.iter().position(|c| c.id == connection) {
                instance.connections.remove(at).cutoff.set(0);
            }
        }
    }

    /// Whether the connection is still connected.
    pub fn is_connected(&self, connection: ConnectionId) -> bool {
        self.connections.contains_key(&connection)
    }

    /// How many connections there are to the signals of an instance.
    pub fn connection_count(&self, id: InstanceId) -> usize {
        self.inst(id)
            .map_or(0, |instance| instance.connections.len())
    }

    /// Whether anything is connected to a signal of an instance.
    pub fn is_listened(&self, id: InstanceId, signal: &Signal) -> bool {
        self.inst(id).is_ok_and(|instance| {
            let mut all = instance.connections.iter();
            all.any(|connection| connection.signal == *signal)
        })
    }

    /// Ends every connection to a signal of an instance.
    pub fn disconnect_all(&mut self, id: InstanceId, signal: &Signal) {
        let connected: Vec<ConnectionId> = self.inst(id).map_or_else(
            |_| Vec::new(),
            |instance| {
                let all = instance.connections.iter();
                all.filter(|connection| connection.signal == *signal)
                    .map(|connection| connection.id)
                    .collect()
            },
        );
        for connection in connected {
            self.disconnect(connection);
        }
    }

    /// Queues one call for each listener connected to the signal at this moment, in
    /// connection order.
    pub fn fire(&mut self, id: InstanceId, signal: &Signal, args: &[Value]) -> Result<(), Error> {
        self.inst(id)?;
        self.queue(id, signal, args);
        Ok(())
    }

    /// Fires the signal of that name. Nothing happens for an instance that is gone, which
    /// has nobody listening.
    pub fn fire_named(&mut self, id: InstanceId, signal: &str, args: &[Value]) {
        self.queue(id, &Signal::named(signal), args);
    }

    fn queue(&mut self, id: InstanceId, signal: &Signal, args: &[Value]) {
        let Some(instance) = self
            .slots
            .get(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.instance.as_ref())
        else {
            return;
        };
        let mut shared: Option<Rc<[Value]>> = None;
        for connection in &instance.connections {
            if connection.signal == *signal {
                let args = shared.get_or_insert_with(|| Rc::from(args)).clone();
                self.pending.push(PendingCall {
                    connection: connection.id,
                    listener: connection.listener.clone(),
                    args,
                    seq: self.next_seq,
                    cutoff: connection.cutoff.clone(),
                });
                self.next_seq += 1;
            }
        }
    }

    // ----- The journal -----

    /// Starts keeping a journal of every change to the tree: each stored property
    /// that takes another value and each instance that moves, in the order they
    /// happen. A change is recorded however it was made, with its events or
    /// [quietly](Self::set_quietly). Whoever asked for the journal empties it with
    /// [`take_changes`](Self::take_changes); it grows until then.
    pub fn record_changes(&mut self) {
        self.journal.get_or_insert_with(Vec::new);
    }

    /// Whether a journal is kept.
    pub fn records_changes(&self) -> bool {
        self.journal.is_some()
    }

    /// Empties the journal: the changes since it was last taken, oldest first.
    /// Empty if no journal is kept.
    pub fn take_changes(&mut self) -> Vec<TreeChange> {
        self.journal
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    fn note(&mut self, change: impl FnOnce() -> TreeChange) {
        let followed = self.followed.get_mut();
        if self.journal.is_none() && followed.is_empty() {
            return;
        }
        let change = change();
        for changes in followed {
            if changes
                .as_ref()
                .is_some_and(|all| all.len() >= MOST_FOLLOWED)
            {
                *changes = None;
            }
            if let Some(changes) = changes {
                changes.push(change.clone());
            }
        }
        if let Some(journal) = &mut self.journal {
            journal.push(change);
        }
    }

    /// Starts a journal of its own for one that keeps something made from the tree,
    /// beside the [one journal](Self::record_changes) of the host: every change from
    /// now on, for [`changes_for`](Self::changes_for).
    pub fn follow(&self) -> Follower {
        let mut followed = self.followed.borrow_mut();
        followed.push(Some(Vec::new()));
        Follower(followed.len() - 1)
    }

    /// Keeps no more changes for a follower.
    pub fn unfollow(&self, follower: Follower) {
        if let Some(changes) = self.followed.borrow_mut().get_mut(follower.0) {
            *changes = None;
        }
    }

    /// Empties a follower's journal, oldest first. `None` if it fell so far behind
    /// that its journal was dropped: it is to read the tree anew.
    pub fn changes_for(&self, follower: Follower) -> Option<Vec<TreeChange>> {
        let mut followed = self.followed.borrow_mut();
        followed
            .get_mut(follower.0)
            .and_then(|changes| changes.replace(Vec::new()))
    }

    /// Whether anything changed since a follower last read its journal.
    pub fn has_changes_for(&self, follower: Follower) -> bool {
        let followed = self.followed.borrow();
        let changes = followed.get(follower.0).and_then(Option::as_ref);
        changes.is_none_or(|changes| !changes.is_empty())
    }

    /// Whether any call is queued.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Empties the queue. The host runs each call that [`is_live`](PendingCall::is_live),
    /// or simply calls [`invoke`](PendingCall::invoke), while holding no borrow of the
    /// tree.
    pub fn take_pending(&mut self) -> Vec<PendingCall> {
        std::mem::take(&mut self.pending)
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

/// Runs queued calls until the queue is empty, holding no borrow while a listener
/// runs. Stops after [`FLUSH_DEPTH_LIMIT`] rounds.
pub fn flush(model: &Rc<RefCell<DataModel>>) -> Result<(), Error> {
    flush_with_limit(model, FLUSH_DEPTH_LIMIT)
}

/// As [`flush`], with a chosen limit. One round runs everything queued when it starts;
/// what those listeners queue waits for the next round. When the limit is reached the
/// calls still queued are dropped and an error is returned.
pub fn flush_with_limit(model: &Rc<RefCell<DataModel>>, limit: usize) -> Result<(), Error> {
    let mut rounds = 0;
    loop {
        let calls = model
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?
            .take_pending();
        if calls.is_empty() {
            return Ok(());
        }
        if rounds >= limit {
            return Err(Error::FlushDepthExceeded { limit });
        }
        rounds += 1;
        for call in &calls {
            call.invoke();
        }
    }
}
