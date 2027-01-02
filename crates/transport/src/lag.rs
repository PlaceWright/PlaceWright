//! A connection on which every message takes longer, to play a game here as somebody far from
//! its server would. Each way takes half of what is added to the way there and back.

use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use crate::{Carried, Channel, Connection, ConnectionState, Listener, SendError};

/// The host's clock, in seconds.
pub type Seconds = Rc<dyn Fn() -> f64>;

/// Takes the connections of another listener, each with `lag` more there and back. It is the
/// server's end that has it, which is where the round trip is measured and told from.
pub struct Lagging {
    inner: Box<dyn Listener>,
    lag: f64,
    now: Seconds,
}

impl Lagging {
    /// `inner` itself where there is no lag to add.
    pub fn between(inner: Box<dyn Listener>, lag: Duration, now: Seconds) -> Box<dyn Listener> {
        if lag.is_zero() {
            return inner;
        }
        let lag = lag.as_secs_f64();
        Box::new(Lagging { inner, lag, now })
    }
}

impl Listener for Lagging {
    fn address(&self) -> &str {
        self.inner.address()
    }

    fn accept(&mut self) -> Option<Box<dyn Connection>> {
        Some(Box::new(Lagged {
            inner: self.inner.accept()?,
            lag: self.lag,
            now: Rc::clone(&self.now),
            out: VecDeque::new(),
            reliable: VecDeque::new(),
            unreliable: VecDeque::new(),
        }))
    }
}

/// What is on its way, in order, each with when it is there.
type Under<T> = VecDeque<(f64, T)>;

/// It is moved on each time it is asked anything, as a server does every turn.
struct Lagged {
    inner: Box<dyn Connection>,
    lag: f64,
    now: Seconds,
    out: Under<(Channel, Vec<u8>)>,
    reliable: Under<Vec<u8>>,
    unreliable: Under<Vec<u8>>,
}

fn due<T>(under: &mut Under<T>, now: f64) -> Option<T> {
    let is_due = under.front().is_some_and(|(at, _)| *at <= now);
    is_due
        .then(|| under.pop_front())
        .flatten()
        .map(|(_, what)| what)
}

impl Lagged {
    /// Hands on what was sent and has come half the way, and takes in what has arrived.
    fn turn(&mut self) -> f64 {
        let now = (self.now)();
        while let Some((channel, bytes)) = due(&mut self.out, now) {
            // One that closed meanwhile says so itself.
            let _ = self.inner.send(channel, &bytes);
        }
        let there = now + self.lag / 2.0;
        for (channel, under) in [
            (Channel::Reliable, &mut self.reliable),
            (Channel::Unreliable, &mut self.unreliable),
        ] {
            while let Some(bytes) = self.inner.recv(channel) {
                under.push_back((there, bytes));
            }
        }
        now
    }

    fn send_all(&mut self) {
        for (_, (channel, bytes)) in self.out.drain(..) {
            let _ = self.inner.send(channel, &bytes);
        }
    }
}

impl Connection for Lagged {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        if self.inner.is_closed() {
            return Err(SendError::Closed);
        }
        let max = self.inner.max_datagram_size();
        if channel == Channel::Unreliable && bytes.len() > max {
            let size = bytes.len();
            return Err(SendError::TooLarge { size, max });
        }
        let now = self.turn();
        let sent = (channel, bytes.to_vec());
        self.out.push_back((now + self.lag / 2.0, sent));
        Ok(())
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        let now = self.turn();
        match channel {
            Channel::Reliable => due(&mut self.reliable, now),
            Channel::Unreliable => due(&mut self.unreliable, now),
        }
    }

    fn state(&self) -> ConnectionState {
        self.inner.state()
    }

    /// What was sent before goes at once, and is there before the close is.
    fn close(&mut self, code: u32, reason: &str) {
        self.send_all();
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }

    fn round_trip(&self) -> Option<f64> {
        Some(self.inner.round_trip().unwrap_or(0.0) + self.lag)
    }

    fn relayed(&self) -> bool {
        self.inner.relayed()
    }

    fn carried(&self) -> Option<Carried> {
        self.inner.carried()
    }

    fn settle(&mut self) {
        self.inner.settle();
    }

    fn unsent(&self) -> usize {
        self.inner.unsent()
    }
}

impl Drop for Lagged {
    fn drop(&mut self) {
        self.send_all();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::{Connector, LoopbackNetwork};

    #[test]
    fn a_message_takes_half_the_lag_each_way() {
        let network = LoopbackNetwork::new();
        let time = Rc::new(Cell::new(1.0));
        let clock = Rc::clone(&time);
        let now: Seconds = Rc::new(move || clock.get());
        let inner = Box::new(network.listen("server").unwrap());
        let mut listener = Lagging::between(inner, Duration::from_millis(80), now);
        assert!(listener.accept().is_none());
        let mut client = network.connector().connect("server").unwrap();
        let mut server = listener.accept().unwrap();
        for channel in [Channel::Reliable, Channel::Unreliable] {
            let began = time.get();
            server.send(channel, &[1]).unwrap();
            server.send(channel, &[2]).unwrap();
            time.set(began + 0.039);
            assert_eq!(server.recv(channel), None);
            assert_eq!(client.recv(channel), None);
            time.set(began + 0.041);
            assert_eq!(server.recv(channel), None);
            assert_eq!(client.recv(channel), Some(vec![1]));
            assert_eq!(client.recv(channel), Some(vec![2]));
            client.send(channel, &[3]).unwrap();
            assert_eq!(server.recv(channel), None);
            time.set(began + 0.080);
            assert_eq!(server.recv(channel), None);
            time.set(began + 0.082);
            assert_eq!(server.recv(channel), Some(vec![3]));
            assert_eq!(server.recv(channel), None);
        }
        assert_eq!(server.round_trip(), Some(0.08));
        // What was sent before the end is there before it.
        server.send(Channel::Reliable, &[4]).unwrap();
        server.close(0, "done");
        assert_eq!(client.recv(Channel::Reliable), Some(vec![4]));
        assert!(client.is_closed());
        assert_eq!(server.send(Channel::Reliable, &[5]), Err(SendError::Closed));
    }
}
