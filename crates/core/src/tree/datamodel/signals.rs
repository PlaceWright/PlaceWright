//! Signals of instances: connecting to them, and the calls they queue.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use super::{DataModel, Error, InstanceId};
use crate::value::Value;

/// How many rounds [`flush`] runs before it gives up.
pub const FLUSH_DEPTH_LIMIT: usize = 80;

/// Marks a connection that is still connected; see `Connection::cutoff`.
const CONNECTED: u64 = u64::MAX;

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

pub(super) struct Connection {
    pub(super) id: ConnectionId,
    signal: Signal,
    listener: Listener,
    /// Queued calls numbered below this are delivered. `CONNECTED` while connected,
    /// zero after a disconnect, and the queue position at the end of a destruction.
    pub(super) cutoff: Rc<Cell<u64>>,
}

impl DataModel {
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

    pub(super) fn queue(&mut self, id: InstanceId, signal: &Signal, args: &[Value]) {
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
