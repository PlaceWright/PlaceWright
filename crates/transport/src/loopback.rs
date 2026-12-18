//! The in-memory transport, for single player and tests.
//!
//! A message crosses as a copy of its bytes, so a sender and receiver share no Rust
//! value: whatever the frame layer encodes is what the other end decodes. Addresses
//! are names within one [`LoopbackNetwork`]. Connections open at once, lose nothing
//! and keep order on both channels; the unreliable channel still enforces its size.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::connection::{Channel, CloseInfo, ConnectError, Connection, ConnectionState};
use crate::connection::{Connector, ListenError, Listener, SendError, Side};
use crate::frame::{FRAME_OVERHEAD, MAX_PAYLOAD};

/// The largest unreliable message the loopback takes: QUIC's smallest packet size. A
/// real transport reports its own, which can be smaller.
pub const LOOPBACK_MAX_DATAGRAM: usize = 1200;

/// Locks a mutex, ignoring poisoning: the queues stay consistent after any panic,
/// because each operation is a single push or pop.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

type Pending = Arc<Mutex<VecDeque<LoopbackConnection>>>;

#[derive(Default)]
struct Registry {
    listeners: HashMap<String, Pending>,
    next_client: u64,
}

/// One in-process network: a set of named listeners. Cloning gives another handle to
/// the same network.
#[derive(Clone, Default)]
pub struct LoopbackNetwork {
    registry: Arc<Mutex<Registry>>,
}

impl LoopbackNetwork {
    pub fn new() -> Self {
        Self::default()
    }

    /// Listens at a name. Fails if the name is empty or taken. Dropping the listener
    /// frees the name and closes connections it has not accepted.
    pub fn listen(&self, name: &str) -> Result<LoopbackListener, ListenError> {
        if name.is_empty() {
            return Err(ListenError::InvalidAddress(name.to_owned()));
        }
        let mut registry = lock(&self.registry);
        if registry.listeners.contains_key(name) {
            return Err(ListenError::AddressInUse(name.to_owned()));
        }
        let pending = Pending::default();
        registry.listeners.insert(name.to_owned(), pending.clone());
        Ok(LoopbackListener {
            name: name.to_owned(),
            pending,
            network: self.clone(),
        })
    }

    /// A connector for clients on this network.
    pub fn connector(&self) -> LoopbackConnector {
        LoopbackConnector {
            network: self.clone(),
        }
    }

    /// Connects to a name, returning the concrete type. [`Connector::connect`] boxes
    /// this.
    pub fn connect(&self, name: &str) -> Result<LoopbackConnection, ConnectError> {
        if name.is_empty() {
            return Err(ConnectError::InvalidAddress(name.to_owned()));
        }
        let mut registry = lock(&self.registry);
        let pending = registry
            .listeners
            .get(name)
            .cloned()
            .ok_or_else(|| ConnectError::Refused(name.to_owned()))?;
        registry.next_client += 1;
        let client_name = format!("client-{}", registry.next_client);
        drop(registry);

        let pipe = Arc::new(Mutex::new(Pipe::default()));
        let server_end = LoopbackConnection {
            pipe: pipe.clone(),
            end: 0,
            remote: client_name,
        };
        let client_end = LoopbackConnection {
            pipe,
            end: 1,
            remote: name.to_owned(),
        };
        lock(&pending).push_back(server_end);
        Ok(client_end)
    }
}

/// A game server's end of the loopback.
pub struct LoopbackListener {
    name: String,
    pending: Pending,
    network: LoopbackNetwork,
}

impl LoopbackListener {
    /// Takes the next connection, as the concrete type.
    pub fn accept_loopback(&mut self) -> Option<LoopbackConnection> {
        lock(&self.pending).pop_front()
    }
}

impl Listener for LoopbackListener {
    fn address(&self) -> &str {
        &self.name
    }

    fn accept(&mut self) -> Option<Box<dyn Connection>> {
        self.accept_loopback()
            .map(|c| Box::new(c) as Box<dyn Connection>)
    }
}

impl Drop for LoopbackListener {
    fn drop(&mut self) {
        lock(&self.network.registry).listeners.remove(&self.name);
        let unaccepted: Vec<_> = lock(&self.pending).drain(..).collect();
        drop(unaccepted);
    }
}

/// A client's end of the loopback.
#[derive(Clone)]
pub struct LoopbackConnector {
    network: LoopbackNetwork,
}

impl Connector for LoopbackConnector {
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        self.network
            .connect(address)
            .map(|c| Box::new(c) as Box<dyn Connection>)
    }
}

#[derive(Default)]
struct Queues {
    reliable: VecDeque<Vec<u8>>,
    unreliable: VecDeque<Vec<u8>>,
}

impl Queues {
    fn of(&mut self, channel: Channel) -> &mut VecDeque<Vec<u8>> {
        match channel {
            Channel::Reliable => &mut self.reliable,
            Channel::Unreliable => &mut self.unreliable,
        }
    }
}

/// Both directions of one connection. `inbox[e]` holds what end `e` has yet to
/// receive.
#[derive(Default)]
struct Pipe {
    inbox: [Queues; 2],
    /// The end that closed, the code and the reason.
    closed: Option<(usize, u32, String)>,
}

/// One end of a loopback connection. It is `Send`, so a game server on another
/// thread can hold it.
pub struct LoopbackConnection {
    pipe: Arc<Mutex<Pipe>>,
    /// 0 for the server's end, 1 for the client's.
    end: usize,
    remote: String,
}

impl Connection for LoopbackConnection {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        let max = match channel {
            Channel::Reliable => MAX_PAYLOAD + FRAME_OVERHEAD,
            Channel::Unreliable => LOOPBACK_MAX_DATAGRAM,
        };
        if bytes.len() > max {
            return Err(SendError::TooLarge {
                size: bytes.len(),
                max,
            });
        }
        let mut pipe = lock(&self.pipe);
        if pipe.closed.is_some() {
            return Err(SendError::Closed);
        }
        pipe.inbox[1 - self.end]
            .of(channel)
            .push_back(bytes.to_vec());
        Ok(())
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        lock(&self.pipe).inbox[self.end].of(channel).pop_front()
    }

    fn state(&self) -> ConnectionState {
        match &lock(&self.pipe).closed {
            None => ConnectionState::Open,
            Some((end, code, reason)) => ConnectionState::Closed(CloseInfo {
                by: if *end == self.end {
                    Side::Local
                } else {
                    Side::Remote
                },
                code: *code,
                reason: reason.clone(),
            }),
        }
    }

    fn close(&mut self, code: u32, reason: &str) {
        let mut pipe = lock(&self.pipe);
        if pipe.closed.is_none() {
            pipe.closed = Some((self.end, code, reason.to_owned()));
        }
    }

    fn max_datagram_size(&self) -> usize {
        LOOPBACK_MAX_DATAGRAM
    }

    fn remote_address(&self) -> &str {
        &self.remote
    }
}

impl Drop for LoopbackConnection {
    fn drop(&mut self) {
        self.close(0, "");
    }
}
