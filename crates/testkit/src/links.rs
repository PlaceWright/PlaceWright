//! Connections and listeners round another, which lose, repeat, reorder, count or end
//! what it carries.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use placewright_transport::{
    Channel, CloseInfo, Connection, ConnectionState, Listener, SendError, Side,
};

/// The methods of [`Connection`] a wrapper leaves to the connection in its `inner`.
macro_rules! forward {
    ($($method:ident)*) => { $(forward!(@ $method);)* };
    (@ send) => {
        fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
            self.inner.send(channel, bytes)
        }
    };
    (@ recv) => {
        fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
            self.inner.recv(channel)
        }
    };
    (@ state) => {
        fn state(&self) -> ConnectionState {
            self.inner.state()
        }
    };
    (@ rest) => {
        fn close(&mut self, code: u32, reason: &str) {
            self.inner.close(code, reason);
        }

        fn max_datagram_size(&self) -> usize {
            self.inner.max_datagram_size()
        }

        fn remote_address(&self) -> &str {
            self.inner.remote_address()
        }
    };
}

/// What becomes of each datagram, by a sequence that is fixed by its seed: three in
/// ten are lost, two in ten go twice, and two in ten go after the next one.
struct Losses {
    seed: u32,
    /// Held back, to go after the next one.
    held: Option<Vec<u8>>,
}

impl Losses {
    fn new(seed: u32) -> Losses {
        Losses { seed, held: None }
    }

    /// The datagrams that go on now, in order, when this one comes.
    fn pass(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        match (self.seed >> 16) % 10 {
            0..=2 => Vec::new(),
            3 | 4 => vec![bytes.to_vec(); 2],
            5 | 6 if self.held.is_none() => {
                self.held = Some(bytes.to_vec());
                Vec::new()
            }
            _ => std::iter::once(bytes.to_vec())
                .chain(self.held.take())
                .collect(),
        }
    }
}

/// A connection that loses, repeats and reorders the datagrams it sends, and passes
/// everything else through.
pub struct Lossy<C> {
    inner: C,
    losses: Losses,
}

impl<C: Connection> Lossy<C> {
    pub fn new(inner: C) -> Lossy<C> {
        Lossy {
            inner,
            losses: Losses::new(12_345),
        }
    }
}

impl<C: Connection> Connection for Lossy<C> {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        if channel == Channel::Reliable {
            return self.inner.send(channel, bytes);
        }
        for bytes in self.losses.pass(bytes) {
            self.inner.send(channel, &bytes)?;
        }
        Ok(())
    }

    forward!(recv state rest);
}

/// A connection that loses, repeats and reorders the datagrams it receives, as
/// [`Lossy`] does those it sends.
pub struct LossyIn<C> {
    inner: C,
    losses: Losses,
    /// What has arrived and is still to be taken, in the order it will be.
    queue: VecDeque<Vec<u8>>,
}

impl<C: Connection> LossyIn<C> {
    pub fn new(inner: C) -> LossyIn<C> {
        LossyIn {
            inner,
            losses: Losses::new(777),
            queue: VecDeque::new(),
        }
    }
}

impl<C: Connection> Connection for LossyIn<C> {
    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        if channel == Channel::Reliable {
            return self.inner.recv(channel);
        }
        while let Some(bytes) = self.inner.recv(channel) {
            self.queue.extend(self.losses.pass(&bytes));
        }
        self.queue.pop_front()
    }

    forward!(send state rest);
}

/// Datagrams, their bytes, and reliable bytes.
pub type Counts = Rc<RefCell<(u64, u64, u64)>>;

fn count(counts: &Counts, channel: Channel, bytes: &[u8]) {
    let mut counts = counts.borrow_mut();
    match channel {
        Channel::Unreliable => {
            counts.0 += 1;
            counts.1 += bytes.len() as u64;
        }
        Channel::Reliable => counts.2 += bytes.len() as u64,
    }
}

/// Counts what a connection sends.
pub struct CountSent<C> {
    pub inner: C,
    pub counts: Counts,
}

impl<C: Connection> Connection for CountSent<C> {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        count(&self.counts, channel, bytes);
        self.inner.send(channel, bytes)
    }

    forward!(recv state rest);
}

/// Counts what a connection receives.
pub struct CountReceived<C> {
    pub inner: C,
    pub counts: Counts,
}

impl<C: Connection> Connection for CountReceived<C> {
    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        let bytes = self.inner.recv(channel)?;
        count(&self.counts, channel, &bytes);
        Some(bytes)
    }

    forward!(send state rest);
}

/// A listener whose connections can each be made to vanish, by its flag in `flags`,
/// as a transport reports a peer that stopped answering: closed, by this end.
pub struct Vanishing {
    pub inner: Box<dyn Listener>,
    pub flags: Rc<RefCell<Vec<Rc<Cell<bool>>>>>,
}

impl Listener for Vanishing {
    fn address(&self) -> &str {
        self.inner.address()
    }

    fn accept(&mut self) -> Option<Box<dyn Connection>> {
        let inner = self.inner.accept()?;
        let gone = Rc::new(Cell::new(false));
        self.flags.borrow_mut().push(Rc::clone(&gone));
        Some(Box::new(Vanished { inner, gone }))
    }
}

struct Vanished {
    inner: Box<dyn Connection>,
    gone: Rc<Cell<bool>>,
}

impl Connection for Vanished {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        if self.gone.get() {
            return Err(SendError::Closed);
        }
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        if self.gone.get() {
            return None;
        }
        self.inner.recv(channel)
    }

    fn state(&self) -> ConnectionState {
        if self.gone.get() {
            return ConnectionState::Closed(CloseInfo {
                by: Side::Local,
                code: 0,
                reason: "the peer stopped answering".to_owned(),
            });
        }
        self.inner.state()
    }

    forward!(rest);
}
