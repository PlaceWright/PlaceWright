//! The game server's end of remotes: what its scripts fired goes to the clients it is
//! for, and what clients fired goes to its scripts, as fast as one client may.
//!
//! A client's word is another machine's: how much it may say at once, how fast, and
//! which instances it may name are all decided here.

use std::collections::VecDeque;

use placewright_core::remote::{RemoteMessage, RemoteTarget};
use placewright_core::InstanceId;
use placewright_replication::{
    too_large_for_a_datagram, ToClient, WireRemote, MOST_FROM_CLIENT, MOST_FROM_SERVER,
    MOST_UNRELIABLE,
};
use placewright_script::OutputLevel;

use super::lines::Caused;
use super::server::GameServer;

/// How many requests a second each kind of remote takes from one client, as Roblox
/// documents: more of the reliable ones wait their turn, more of the unreliable ones are
/// dropped.
const A_SECOND: f64 = 500.0;

/// How many calls of one client may wait their turn, and how many bytes of them. With so
/// many, no more is read of what it sends in order; an unreliable event, which cannot be
/// held back, is dropped. **Proposed:** the limits are our own.
const MOST_WAITING: usize = 4096;
const MOST_WAITING_BYTES: usize = 8 * 1024 * 1024;

/// How many bytes may wait to be sent to a client before no more of what it invokes is run:
/// its answers wait behind them, and one that reads none of them would have the server keep
/// as many as it asks for. **Proposed:** what a connection may be behind by before it is one
/// too slow for the game.
const MOST_UNREAD: usize = placewright_quic::MOST_UNSENT;

/// What a kind of remote may still take from a client: it fills at [`A_SECOND`], up to
/// one second's worth.
struct Allowance {
    left: f64,
    since: f64,
}

impl Allowance {
    fn take(&mut self, now: f64) -> bool {
        self.left = (self.left + (now - self.since).max(0.0) * A_SECOND).min(A_SECOND);
        self.since = now;
        let may = self.left >= 1.0;
        if may {
            self.left -= 1.0;
        }
        may
    }
}

impl Default for Allowance {
    fn default() -> Self {
        Allowance {
            left: A_SECOND,
            since: 0.0,
        }
    }
}

/// What one client called that the scripts have not been given yet.
#[derive(Default)]
pub(super) struct Calls {
    waiting: VecDeque<WireRemote>,
    bytes: usize,
    events: Allowance,
    unreliable: Allowance,
    functions: Allowance,
    /// Whether the scripts' output has been told that calls of this client are dropped.
    told: bool,
}

/// What becomes of a call as it arrives.
#[derive(Debug, PartialEq, Eq)]
enum Arrival {
    Kept,
    /// Dropped as the rate limit says.
    Dropped,
    /// Dropped because the client says too much.
    Refused(&'static str),
}

impl Calls {
    fn arrived(&mut self, call: WireRemote, now: f64) -> Arrival {
        let size = call.size();
        if size > MOST_FROM_CLIENT {
            return Arrival::Refused("a call was too large");
        }
        if matches!(
            call,
            WireRemote::Event {
                reliable: false,
                ..
            }
        ) && (size > MOST_UNRELIABLE || !self.unreliable.take(now))
        {
            return Arrival::Dropped;
        }
        if self.waiting.len() >= MOST_WAITING || self.bytes + size > MOST_WAITING_BYTES {
            return Arrival::Refused("too many calls wait");
        }
        self.bytes += size;
        self.waiting.push_back(call);
        Arrival::Kept
    }

    /// Whether so many wait that the next may not fit.
    pub(super) fn are_many(&self) -> bool {
        self.waiting.len() >= MOST_WAITING || self.bytes + MOST_FROM_CLIENT > MOST_WAITING_BYTES
    }

    /// The next call, if its kind may be taken now. They are taken in the order they
    /// came, so one that must wait holds back those behind it. `reads` is whether the
    /// client takes what it is sent, as the answer to a call will be.
    fn next(&mut self, now: f64, reads: bool) -> Option<WireRemote> {
        let may = match self.waiting.front()? {
            WireRemote::Event { reliable: true, .. } => self.events.take(now),
            WireRemote::Invoke { .. } => reads && self.functions.take(now),
            // Counted as it arrived, or an answer to a call of the server's own.
            WireRemote::Event { .. } | WireRemote::Return { .. } => true,
        };
        if !may {
            return None;
        }
        let call = self.waiting.pop_front()?;
        self.bytes -= call.size();
        Some(call)
    }
}

impl GameServer {
    /// A client used a remote.
    pub(super) fn remote_arrived(&mut self, index: usize, call: WireRemote) {
        if self.clients[index].here().is_none() {
            return;
        }
        let asked = match &call {
            WireRemote::Invoke { call, .. } => Some(*call),
            _ => None,
        };
        let now = self.runtime.time();
        let calls = &mut self.clients[index].calls;
        let Arrival::Refused(why) = calls.arrived(call, now) else {
            return;
        };
        if !std::mem::replace(&mut calls.told, true) {
            let user = self.clients[index].user.map(|user| user.0);
            let text = format!(
                "remote calls from the client of user {} are dropped: {why}",
                user.unwrap_or_default()
            );
            self.runtime.output(OutputLevel::Warn, &text);
        }
        if let Some(call) = asked {
            self.answer(index, call, why);
        }
    }

    /// Answers a client's call with an error of the server's own.
    fn answer(&mut self, index: usize, call: u32, why: &str) {
        let result = Err(why.to_owned());
        self.send_to(
            index,
            &ToClient::Remote(WireRemote::Return { call, result }),
        );
    }

    /// Hands the scripts the calls of a client that are due.
    pub(super) fn run_remotes(&mut self, index: usize) {
        let now = self.runtime.time();
        // The player may leave at the hand of a script that heard a call.
        while let Some(player) = self.clients[index].here() {
            let client = &mut self.clients[index];
            let reads = client.connection.unsent() <= MOST_UNREAD;
            let Some(call) = client.calls.next(now, reads) else {
                return;
            };
            let asked = match &call {
                WireRemote::Invoke { call, .. } => Some(*call),
                _ => None,
            };
            let message = {
                // A client names only what it was told of.
                let view = &self.clients[index].view;
                let local = |net| {
                    let id = self.replicator.instance(net)?;
                    view.knows(id).then_some(id)
                };
                call.into_message(&local, Some(placewright_classdata::wire::decode_other))
            };
            match message {
                Ok(Some(message)) => self.runtime.receive_remote(message, Some(player)),
                Ok(None) => {
                    if let Some(call) = asked {
                        self.answer(index, call, "the server does not have this RemoteFunction");
                    }
                }
                Err(error) => {
                    if let Some(user) = self.clients[index].user {
                        let what = format!("a remote call of user {user} was dropped: {error}");
                        let now = (self.clock)();
                        (self.lines).warn(Caused::RemoteCall, user, now, &what);
                    }
                    if let Some(call) = asked {
                        self.answer(index, call, "the arguments could not be read");
                    }
                }
            }
        }
    }

    /// Sends what the scripts used of remotes since the last time, in order. Each client
    /// has been told what changed in the tree before then.
    pub(super) fn send_remotes(&mut self) {
        for (target, message) in self.runtime.take_remotes() {
            for index in 0..self.clients.len() {
                let Some(player) = self.clients[index].here() else {
                    continue;
                };
                match target {
                    RemoteTarget::AllPlayers => {}
                    RemoteTarget::Player(to) if to == player => {}
                    RemoteTarget::Player(_) | RemoteTarget::Server => continue,
                }
                self.send_remote(index, player, &message);
            }
        }
    }

    fn send_remote(&mut self, index: usize, player: InstanceId, message: &RemoteMessage) {
        let view = &self.clients[index].view;
        let wire = WireRemote::from_message(
            message,
            &|id| view.name(id),
            Some(placewright_classdata::wire::encode_other),
        );
        let failed = match &wire {
            None => Some("the client does not have this RemoteFunction".to_owned()),
            Some(WireRemote::Event {
                reliable: false,
                args,
                ..
            }) if args.len() > MOST_UNRELIABLE => {
                self.runtime
                    .output(OutputLevel::Warn, &too_large_for_a_datagram(args.len()));
                return;
            }
            Some(wire) if wire.size() > MOST_FROM_SERVER => {
                let text = format!("a remote's arguments take more than {MOST_FROM_SERVER} bytes");
                self.runtime.output(OutputLevel::Error, &text);
                Some(text)
            }
            Some(_) => None,
        };
        match (failed, message, wire) {
            (None, _, Some(wire)) => {
                let made = {
                    let model = self.runtime.model().borrow();
                    (self.clients[index].view).made_before_remote(&model, message)
                };
                for file in &made {
                    self.send_to(index, file);
                }
                self.send_to(index, &ToClient::Remote(wire));
            }
            // The script that waits hears of it at once.
            (Some(why), RemoteMessage::Invoke { call, .. }, _) => {
                let (call, result) = (*call, Err(why));
                let answer = RemoteMessage::Return { call, result };
                self.runtime.receive_remote(answer, Some(player));
            }
            (Some(why), RemoteMessage::Return { call, .. }, _) => self.answer(index, *call, &why),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use placewright_replication::NetId;

    use super::*;

    fn event(reliable: bool, size: usize) -> WireRemote {
        WireRemote::Event {
            remote: NetId(1),
            reliable,
            args: vec![0; size],
        }
    }

    fn taken(calls: &mut Calls, now: f64) -> usize {
        std::iter::from_fn(|| calls.next(now, true)).count()
    }

    #[test]
    fn reliable_calls_past_the_rate_wait_and_unreliable_ones_are_dropped() {
        let mut calls = Calls::default();
        for _ in 0..700 {
            assert_eq!(calls.arrived(event(true, 1), 0.0), Arrival::Kept);
        }
        assert_eq!(taken(&mut calls, 0.0), 500);
        assert_eq!(taken(&mut calls, 0.1), 50);
        assert_eq!(taken(&mut calls, 1.0), 150);

        let mut calls = Calls::default();
        let kept = (0..700)
            .filter(|_| calls.arrived(event(false, 1), 0.0) == Arrival::Kept)
            .count();
        assert_eq!((kept, taken(&mut calls, 0.0)), (500, 500));
    }

    #[test]
    fn a_client_that_says_too_much_is_refused() {
        let mut calls = Calls::default();
        let refused = |arrival| matches!(arrival, Arrival::Refused(_));
        assert!(refused(
            calls.arrived(event(true, MOST_FROM_CLIENT + 1), 0.0)
        ));
        for _ in 0..8 {
            assert_eq!(
                calls.arrived(event(true, MOST_FROM_CLIENT), 0.0),
                Arrival::Kept
            );
        }
        assert!(refused(calls.arrived(event(true, 1), 0.0)));
        assert_eq!(taken(&mut calls, 0.0), 8);
        for _ in 0..MOST_WAITING {
            assert_eq!(calls.arrived(event(true, 0), 0.0), Arrival::Kept);
        }
        assert!(refused(calls.arrived(event(true, 0), 0.0)));
    }

    #[test]
    fn a_client_is_held_before_its_calls_are_dropped_and_one_that_reads_nothing_invokes_no_more() {
        let mut calls = Calls::default();
        for _ in 0..MOST_WAITING {
            assert!(!calls.are_many());
            calls.arrived(event(true, 0), 0.0);
        }
        assert!(calls.are_many());
        let mut calls = Calls::default();
        while !calls.are_many() {
            let arrived = calls.arrived(event(true, MOST_FROM_CLIENT), 0.0);
            assert_eq!(arrived, Arrival::Kept);
        }

        let mut calls = Calls::default();
        let args = Vec::new();
        calls.arrived(event(true, 0), 0.0);
        let remote = NetId(1);
        let invoked = WireRemote::Invoke {
            remote,
            call: 1,
            args,
        };
        calls.arrived(invoked, 0.0);
        assert!(calls.next(0.0, false).is_some());
        assert!(calls.next(0.0, false).is_none());
        assert!(calls.next(0.0, true).is_some());
    }
}
