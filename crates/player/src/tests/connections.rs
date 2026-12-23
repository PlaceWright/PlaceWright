//! Connections that lose what they are given, or count it.

use super::*;

/// A connection that loses, repeats and reorders the datagrams it sends, by a
/// fixed sequence, and passes everything else through.
pub struct Lossy {
    pub inner: Box<dyn Connection>,
    /// Held back, to go after the next one.
    pub held: Option<Vec<u8>>,
    pub seed: u32,
    pub dropped: u32,
    pub repeated: u32,
    pub reordered: u32,
}

impl Lossy {
    pub fn new(inner: LoopbackConnection) -> Lossy {
        Lossy {
            inner: Box::new(inner),
            held: None,
            seed: 12345,
            dropped: 0,
            repeated: 0,
            reordered: 0,
        }
    }

    fn roll(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.seed >> 16) % 10
    }
}

impl Connection for Lossy {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        if channel == Channel::Reliable {
            return self.inner.send(channel, bytes);
        }
        match self.roll() {
            // Three in ten are lost.
            0..=2 => {
                self.dropped += 1;
                Ok(())
            }
            // Two in ten go twice.
            3 | 4 => {
                self.repeated += 1;
                self.inner.send(channel, bytes)?;
                self.inner.send(channel, bytes)
            }
            // Two in ten go after the next one.
            5 | 6 if self.held.is_none() => {
                self.reordered += 1;
                self.held = Some(bytes.to_vec());
                Ok(())
            }
            _ => {
                self.inner.send(channel, bytes)?;
                match self.held.take() {
                    Some(late) => self.inner.send(channel, &late),
                    None => Ok(()),
                }
            }
        }
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        self.inner.recv(channel)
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

/// Counts what a connection sends: datagrams, their bytes, and reliable bytes.
pub struct Counting<C: Connection> {
    pub inner: C,
    pub counts: Rc<RefCell<(u64, u64, u64)>>,
}

impl<C: Connection> Connection for Counting<C> {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        let mut counts = self.counts.borrow_mut();
        match channel {
            Channel::Unreliable => {
                counts.0 += 1;
                counts.1 += bytes.len() as u64;
            }
            Channel::Reliable => counts.2 += bytes.len() as u64,
        }
        drop(counts);
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        self.inner.recv(channel)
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
