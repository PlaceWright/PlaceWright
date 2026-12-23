//! Connections that vanish, lose what they are sent, or count it.

use std::cell::Cell;

use placewright_transport::{CloseInfo, Listener, Side};

use super::*;

/// A listener whose connections can each be made to vanish, as a transport reports a
/// peer that stopped answering: closed, by this end.
pub(super) struct Vanishing {
    pub(super) inner: Box<dyn Listener>,
    pub(super) flags: Rc<RefCell<Vec<Rc<Cell<bool>>>>>,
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

pub(super) struct Vanished {
    pub(super) inner: Box<dyn Connection>,
    pub(super) gone: Rc<Cell<bool>>,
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

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
}

/// A connection that loses, repeats and reorders the datagrams it receives, as
/// [`Lossy`] does those it sends.
pub(super) struct LossyIn {
    pub(super) inner: Box<dyn Connection>,
    pub(super) seed: u32,
    /// What has arrived and is still to be taken, in the order it will be.
    pub(super) queue: std::collections::VecDeque<Vec<u8>>,
    pub(super) held: Option<Vec<u8>>,
}

impl LossyIn {
    pub(super) fn new(inner: Box<dyn Connection>) -> LossyIn {
        LossyIn {
            inner,
            seed: 777,
            queue: std::collections::VecDeque::new(),
            held: None,
        }
    }
}

impl Connection for LossyIn {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        if channel == Channel::Reliable {
            return self.inner.recv(channel);
        }
        while let Some(bytes) = self.inner.recv(channel) {
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            match (self.seed >> 16) % 10 {
                // Three in ten are lost.
                0..=2 => {}
                // Two in ten come twice.
                3 | 4 => {
                    self.queue.push_back(bytes.clone());
                    self.queue.push_back(bytes);
                }
                // Two in ten come after the next.
                5 | 6 if self.held.is_none() => self.held = Some(bytes),
                _ => {
                    self.queue.push_back(bytes);
                    if let Some(late) = self.held.take() {
                        self.queue.push_back(late);
                    }
                }
            }
        }
        self.queue.pop_front()
    }

    fn state(&self) -> ConnectionState {
        self.inner.state()
    }

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
}

/// Counts what a connection receives: datagrams, their bytes, and reliable bytes.
pub(super) struct Received<C: Connection> {
    pub(super) inner: C,
    pub(super) counts: Rc<RefCell<(u64, u64, u64)>>,
}

impl<C: Connection> Connection for Received<C> {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        let bytes = self.inner.recv(channel)?;
        let mut counts = self.counts.borrow_mut();
        match channel {
            Channel::Unreliable => {
                counts.0 += 1;
                counts.1 += bytes.len() as u64;
            }
            Channel::Reliable => counts.2 += bytes.len() as u64,
        }
        Some(bytes)
    }

    fn state(&self) -> ConnectionState {
        self.inner.state()
    }

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
}
