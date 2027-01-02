//! Both channels of a connection over one ordered socket, a WebSocket: what is sent
//! when, and what is thrown away when the other end falls behind.
//!
//! A socket over TCP delivers everything, in order, so what is sent on a slow path
//! waits behind what was sent before it, and a game's updates would arrive later and
//! later. [`Mux`] keeps little under way: the receiver says what has arrived, a proxy in
//! the middle notwithstanding, and the sender holds back what is over its window. While
//! it holds back, unreliable messages grow old and the oldest are dropped; reliable ones
//! wait, up to a limit. The window follows the path: it grows while it is what holds the
//! sender back and answers come promptly, and shrinks when they come late.
//!
//! The same window holds back a sender whose receiver does not keep up: one that has
//! enough waiting [says nothing](Mux::hold) of what arrives, and the sender stops once its
//! window is full. One that sends on all the same breaks the rules.
//!
//! Each socket message is a run of records, a kind byte and its fields, little-endian:
//!
//! | Kind | Fields | Is |
//! |---|---|---|
//! | 1 | `u16` length, bytes | A piece of the reliable stream, laid out as [`crate::stream`] says, with close and hop records and no preamble |
//! | 2 | `u16` length, bytes | One unreliable message |
//! | 3 | `u32` count | How many socket messages with any other record have arrived in all, wrapping round |
//! | 4 | | Nothing: the sender is alive |
//!
//! It does no input or output and reads no clock: whoever holds the socket gives it
//! what arrives and the time in seconds, and sends what [`Mux::take`] gives.

use std::collections::VecDeque;

use crate::close::{PROTOCOL, TIMED_OUT};
use crate::stream::{close_record, hop_record, message_header, Piece, StreamDecoder};
use crate::{CloseInfo, Side, NETWORK_MAX_DATAGRAM};

const PIECE: u8 = 1;
const DATAGRAM: u8 = 2;
const ARRIVED: u8 = 3;
const BEAT: u8 = 4;

/// The largest socket message sent, about: small enough that a datagram never waits
/// long behind a piece of the reliable stream.
pub const SOCKET_MESSAGE: usize = 16 * 1024;

/// The largest socket message taken. A socket is told to refuse a larger one before it
/// has all arrived.
pub const MOST_SOCKET_MESSAGE: usize = 2 * SOCKET_MESSAGE;

/// A piece of the reliable stream smaller than this waits for room for more.
const SCRAP: usize = 512;

/// A datagram that has waited this long, in seconds, is dropped: a newer one says more.
pub const DATAGRAM_AGE: f64 = 0.1;

/// The most bytes of datagrams that wait. The oldest are dropped for a new one.
const DATAGRAMS_WAITING: usize = 64 * 1024;

/// The bytes under way at first, at least and at most.
const FIRST_WINDOW: usize = 64 * 1024;
const LEAST_WINDOW: usize = 4 * 1024;
const MOST_WINDOW: usize = 1024 * 1024;

/// How much later than on an idle path, in seconds, an answer may come before the window
/// shrinks: about what the wait for a slow path is held to.
const LATENESS: f64 = 0.08;

/// How long, in seconds, the promptest answer is remembered, at least; twice that at
/// most. Then the window is held at its least for a moment, so that the path empties and
/// shows what an idle one takes: else the wait on a slow path would pass for its length,
/// and grow.
const PROMPTEST_FOR: f64 = 10.0;

/// The share of what was answered that the window grows by once it has found the path's
/// limit. Before that it grows by all of it.
const CAREFUL: usize = 8;

/// How often, in seconds, an end with nothing to say shows it is alive. Well inside what
/// a proxy closes an idle socket after, and [`SILENCE`].
pub const BEAT_EVERY: f64 = 2.0;

/// A socket nothing has come from for this long, in seconds, is lost: as over QUIC.
pub const SILENCE: f64 = 10.0;

/// How long, in seconds, something sent may stay unanswered while the socket lives.
const STUCK: f64 = 60.0;

/// The most bytes of the reliable stream that wait to be sent.
const MOST_WAITING: usize = 64 * 1024 * 1024;

/// How often, in seconds, [`Mux::check`] and [`Mux::take`] are called when nothing else
/// calls for it.
pub const LOOK_EVERY: f64 = 0.5;

/// How long, in seconds, a socket has to open. The relay reaches the game server before
/// it answers, which it gives up on sooner than this.
pub const CONNECT_TIMEOUT: f64 = 10.0;

/// How long, in seconds, a closing end waits for the other to have read everything.
pub const LINGER: f64 = 1.0;

/// What a socket message brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrived {
    Reliable(Vec<u8>),
    Unreliable(Vec<u8>),
    /// The other end is closing, with this code and reason. Nothing comes after it.
    Close {
        code: u32,
        reason: String,
    },
}

/// A socket message under way.
struct Sent {
    size: usize,
    at: f64,
    /// Whether more would have gone after it but for the window.
    held_back: bool,
}

/// One end of a connection over a socket.
pub struct Mux {
    /// The reliable stream's bytes, each message with its length before it, and how much
    /// of the first has gone.
    stream: VecDeque<Vec<u8>>,
    gone: usize,
    stream_len: usize,
    datagrams: VecDeque<(f64, Vec<u8>)>,
    datagrams_len: usize,
    dropped: u64,
    closing: bool,
    /// Whether the last socket message had no room for the stream, whose turn it is.
    stream_next: bool,

    under_way: VecDeque<Sent>,
    under_way_len: usize,
    answered: u32,
    window: usize,
    /// When the window may shrink again.
    shrink_after: f64,
    /// Whether the window has met the path's limit.
    careful: bool,
    /// While the path is let empty: the window to go back to, and when it is empty.
    emptying: Option<(usize, f64)>,
    /// The promptest answers of this span and of the one before, and when this began.
    promptest: [f64; 2],
    span_began: f64,
    round_trip: Option<f64>,
    /// What the relay at the other end last said its far side takes.
    beyond: f64,
    last_sent: f64,

    decoder: StreamDecoder,
    received: u32,
    /// Whether something has arrived that the other end has not been told of, and the
    /// bytes of it.
    owes: bool,
    owed: usize,
    /// Whether the other end is not to be told for now.
    holds: bool,
    last_heard: f64,
}

impl Mux {
    /// An end of a socket that opened at `now`.
    pub fn new(now: f64) -> Mux {
        Mux {
            stream: VecDeque::new(),
            gone: 0,
            stream_len: 0,
            datagrams: VecDeque::new(),
            datagrams_len: 0,
            dropped: 0,
            closing: false,
            stream_next: false,
            under_way: VecDeque::new(),
            under_way_len: 0,
            answered: 0,
            window: FIRST_WINDOW,
            shrink_after: now,
            careful: false,
            emptying: None,
            promptest: [f64::INFINITY; 2],
            span_began: now,
            round_trip: None,
            beyond: 0.0,
            last_sent: now,
            decoder: StreamDecoder::new(true),
            received: 0,
            owes: false,
            owed: 0,
            holds: false,
            last_heard: now,
        }
    }

    /// Has it take no reliable message larger than `largest` bytes.
    pub fn taking_at_most(mut self, largest: usize) -> Mux {
        self.decoder = self.decoder.taking_at_most(largest);
        self
    }

    /// Says whether enough has arrived for now. While it has, the other end is not told of
    /// what arrives, so it stops at its window; this end still sends, and still takes what
    /// was under way. A socket has one window, so this holds back both channels.
    pub fn hold(&mut self, enough: bool) {
        self.holds = enough;
    }

    /// The bytes of the reliable stream that wait to be sent.
    pub fn waiting(&self) -> usize {
        self.stream_len
    }

    /// Queues a reliable message. After [`close`](Self::close) it does nothing.
    pub fn send_reliable(&mut self, message: &[u8]) {
        if self.closing {
            return;
        }
        let mut bytes = Vec::with_capacity(4 + message.len());
        bytes.extend_from_slice(&message_header(message.len()));
        bytes.extend_from_slice(message);
        self.push_stream(bytes);
    }

    /// Says, from a relay, how long its far side takes there and back, in seconds.
    pub fn send_hop(&mut self, seconds: f64) {
        if !self.closing {
            self.push_stream(hop_record(seconds).to_vec());
        }
    }

    fn push_stream(&mut self, bytes: Vec<u8>) {
        self.stream_len += bytes.len();
        self.stream.push_back(bytes);
    }

    /// Queues an unreliable message, dropping the oldest if too many wait.
    pub fn send_unreliable(&mut self, message: Vec<u8>, now: f64) {
        debug_assert!(message.len() <= NETWORK_MAX_DATAGRAM);
        if self.closing {
            return;
        }
        self.datagrams_len += message.len();
        self.datagrams.push_back((now, message));
        while self.datagrams_len > DATAGRAMS_WAITING {
            self.drop_oldest();
        }
    }

    fn drop_oldest(&mut self) {
        if let Some((_, message)) = self.datagrams.pop_front() {
            self.datagrams_len -= message.len();
            self.dropped += 1;
        }
    }

    /// Queues the close, after every reliable message queued before it.
    pub fn close(&mut self, code: u32, reason: &str) {
        if !self.closing {
            self.push_stream(close_record(code, reason));
            self.closing = true;
        }
    }

    /// Whether this end has closed.
    pub fn is_closing(&self) -> bool {
        self.closing
    }

    /// Whether everything up to the close has arrived at the other end.
    pub fn is_finished(&self) -> bool {
        self.closing && self.stream.is_empty() && self.under_way.is_empty()
    }

    /// The next socket message to send at `now`, if there is one that may go. Call it
    /// until it gives none: after queueing, after something has arrived, and every
    /// [`LOOK_EVERY`].
    pub fn take(&mut self, now: f64) -> Option<Vec<u8>> {
        while (self.datagrams.front()).is_some_and(|(at, _)| now - at > DATAGRAM_AGE) {
            self.drop_oldest();
        }
        let mut out = Vec::new();
        if self.owes && !self.holds {
            self.owes = false;
            self.owed = 0;
            out.push(ARRIVED);
            out.extend_from_slice(&self.received.to_le_bytes());
        }
        let answer = out.len();
        // With nothing under way something may always go.
        let free = self.window.saturating_sub(self.under_way_len);
        let room = match self.under_way.is_empty() {
            true => free.max(LEAST_WINDOW),
            false => free,
        }
        // A small window goes out in several messages, whose answers then come spread
        // out, so that the path is never idle.
        .min((self.window / 4).clamp(LEAST_WINDOW / 2, SOCKET_MESSAGE));
        // Half is for the reliable stream while it has something to say, or every other
        // message where half would hold no datagram: neither channel holds up the other.
        let share = match (self.stream.is_empty(), self.stream_next) {
            (true, _) => room,
            (false, false) => (room / 2).max(3 + NETWORK_MAX_DATAGRAM).min(room),
            (false, true) => 0,
        };
        while let Some((_, message)) = self.datagrams.front() {
            if out.len() + 3 + message.len() > share {
                break;
            }
            out.push(DATAGRAM);
            out.extend_from_slice(&(message.len() as u16).to_le_bytes());
            out.extend_from_slice(message);
            self.datagrams_len -= message.len();
            self.datagrams.pop_front();
        }
        let datagrams = out.len();
        while let Some(front) = self.stream.front() {
            let left = room.saturating_sub(out.len() + 3);
            let size = left.min(front.len() - self.gone);
            // Not a scrap of a long message, for what little the window has left.
            if size == 0 || (size < SCRAP && size < front.len() - self.gone) {
                break;
            }
            out.push(PIECE);
            out.extend_from_slice(&(size as u16).to_le_bytes());
            out.extend_from_slice(&front[self.gone..self.gone + size]);
            self.stream_len -= size;
            self.gone += size;
            if self.gone == front.len() {
                self.stream.pop_front();
                self.gone = 0;
            }
        }
        if out.len() > answer {
            self.stream_next = !self.stream.is_empty() && out.len() == datagrams;
        }
        if out.len() == answer && now - self.last_sent >= BEAT_EVERY {
            out.push(BEAT);
        }
        if out.len() > answer {
            self.last_sent = now;
            self.under_way_len += out.len();
            self.under_way.push_back(Sent {
                size: out.len(),
                at: now,
                held_back: false,
            });
        } else if let Some(last) = self.under_way.back_mut() {
            // Nothing fits: what is under way is all the window lets go.
            last.held_back |= !(self.stream.is_empty() && self.datagrams.is_empty());
        }
        (!out.is_empty()).then_some(out)
    }

    /// Takes a socket message that arrived at `now`. An error is how it breaks the
    /// rules: the connection is then closed with [`PROTOCOL`].
    pub fn receive(&mut self, message: &[u8], now: f64) -> Result<Vec<Arrived>, &'static str> {
        const CUT: &str = "a socket message that ends inside a record";
        self.last_heard = now;
        let mut arrived = Vec::new();
        let mut rest = message;
        let mut counts = false;
        while let Some((&kind, fields)) = rest.split_first() {
            rest = match kind {
                PIECE | DATAGRAM => {
                    let (size, after) = fields.split_first_chunk::<2>().ok_or(CUT)?;
                    let size = usize::from(u16::from_le_bytes(*size));
                    let (bytes, after) = after.split_at_checked(size).ok_or(CUT)?;
                    if kind == DATAGRAM {
                        if size > NETWORK_MAX_DATAGRAM {
                            return Err("an unreliable message over the size limit");
                        }
                        arrived.push(Arrived::Unreliable(bytes.to_vec()));
                    } else {
                        for piece in self.decoder.push(bytes)? {
                            match piece {
                                Piece::Message(message) => arrived.push(Arrived::Reliable(message)),
                                Piece::Hop(seconds) => self.beyond = seconds,
                                Piece::Close { code, reason } => {
                                    arrived.push(Arrived::Close { code, reason });
                                }
                            }
                        }
                    }
                    counts = true;
                    after
                }
                ARRIVED => {
                    let (count, after) = fields.split_first_chunk::<4>().ok_or(CUT)?;
                    self.answer(u32::from_le_bytes(*count), now)?;
                    after
                }
                BEAT => {
                    counts = true;
                    fields
                }
                _ => return Err("an unknown record"),
            };
        }
        if counts {
            self.received = self.received.wrapping_add(1);
            self.owes = true;
            self.owed += message.len();
            if self.owed > MOST_WINDOW + MOST_SOCKET_MESSAGE {
                return Err("more than may be under way");
            }
        }
        Ok(arrived)
    }

    /// Something else of the socket's own arrived at `now`, such as a pong.
    pub fn heard(&mut self, now: f64) {
        self.last_heard = now;
    }

    /// Whoever holds the socket could not look at it until `now`, so that nothing was
    /// heard says nothing of the other end.
    pub fn was_away(&mut self, now: f64) {
        self.last_heard = now;
        for sent in &mut self.under_way {
            sent.at = sent.at.max(now - STUCK / 2.0);
        }
    }

    /// The other end has `count` socket messages in all.
    fn answer(&mut self, count: u32, now: f64) -> Result<(), &'static str> {
        let more = count.wrapping_sub(self.answered) as usize;
        if more > self.under_way.len() {
            return Err("an answer to what was not sent");
        }
        self.answered = count;
        let (mut size, mut newest, mut held_back) = (0, None, false);
        for sent in self.under_way.drain(..more) {
            size += sent.size;
            newest = Some(sent.at);
            held_back |= sent.held_back;
        }
        self.under_way_len -= size;
        if let Some(at) = newest {
            self.fit_window(now - at, size, held_back, now);
        }
        Ok(())
    }

    /// Fits the window to an answer that took `took` seconds to come.
    fn fit_window(&mut self, took: f64, size: usize, held_back: bool, now: f64) {
        let took = took.max(0.0);
        self.round_trip = Some(match self.round_trip {
            Some(before) => before + (took - before) / 8.0,
            None => took,
        });
        if now - self.span_began > PROMPTEST_FOR {
            self.promptest = [f64::INFINITY, self.promptest[0]];
            self.span_began = now;
            if held_back && self.emptying.is_none() {
                self.emptying = Some((self.window, now + took));
                self.window = LEAST_WINDOW;
            }
        }
        self.promptest[0] = self.promptest[0].min(took);
        if let Some((window, empty_at)) = self.emptying {
            if now - took >= empty_at {
                self.window = window;
                self.emptying = None;
            }
            return;
        }
        let promptest = self.promptest[0].min(self.promptest[1]);
        let late = promptest + LATENESS;
        if took > late {
            if now >= self.shrink_after {
                let share = (late / took).max(0.5);
                self.window = ((self.window as f64 * share) as usize).max(LEAST_WINDOW);
                self.careful = true;
                // What is under way was sent before the window shrank.
                self.shrink_after = now + took;
            }
        } else if held_back {
            if took < promptest + LATENESS / 4.0 {
                self.careful = false;
            }
            let more = if self.careful { size / CAREFUL } else { size };
            self.window = (self.window + more).min(MOST_WINDOW);
        }
    }

    /// Why the connection is to be closed at `now`, if it is.
    pub fn check(&self, now: f64) -> Option<CloseInfo> {
        let lost = |reason: &str, code| {
            Some(CloseInfo {
                by: Side::Local,
                code,
                reason: reason.to_owned(),
            })
        };
        if now - self.last_heard > SILENCE {
            return lost("the other end stopped answering", TIMED_OUT);
        }
        if (self.under_way.front()).is_some_and(|sent| now - sent.at > STUCK) {
            return lost("the connection stopped moving", TIMED_OUT);
        }
        if self.stream_len > MOST_WAITING {
            return lost("the connection is too slow for the game", TIMED_OUT);
        }
        None
    }

    /// The close for a socket that broke the rules, as [`receive`](Self::receive) says.
    pub fn broken(why: &str) -> CloseInfo {
        CloseInfo {
            by: Side::Local,
            code: PROTOCOL,
            reason: why.to_owned(),
        }
    }

    /// How long a message takes to the other end of the socket and back, in seconds.
    pub fn round_trip(&self) -> Option<f64> {
        self.round_trip
    }

    /// How long one takes to the far end, past the relay at the other end if it is one.
    pub fn whole_round_trip(&self) -> Option<f64> {
        self.round_trip.map(|here| here + self.beyond)
    }

    /// How many unreliable messages were dropped because the other end was behind.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A path between two ends that carries `rate` bytes a second each way and takes
    /// `delay` seconds, in order and without loss, as TCP through a proxy does.
    struct Path {
        rate: f64,
        delay: f64,
        /// Carries nothing until then.
        stalled_until: f64,
        free_at: f64,
        carried: VecDeque<(f64, Vec<u8>)>,
    }

    impl Path {
        fn new(rate: f64, delay: f64) -> Path {
            Path {
                rate,
                delay,
                stalled_until: 0.0,
                free_at: 0.0,
                carried: VecDeque::new(),
            }
        }

        fn send(&mut self, bytes: Vec<u8>, now: f64) {
            let starts = self.free_at.max(now).max(self.stalled_until);
            self.free_at = starts + bytes.len() as f64 / self.rate;
            self.carried.push_back((self.free_at + self.delay, bytes));
        }

        fn arrived(&mut self, now: f64) -> Option<Vec<u8>> {
            let due = self.carried.front().is_some_and(|(at, _)| *at <= now);
            let due = due && now >= self.stalled_until;
            due.then(|| self.carried.pop_front().unwrap().1)
        }
    }

    /// A server that sends `each` bytes of datagrams 60 times a second, each saying when
    /// it was sent, to a client over a path.
    struct Game {
        now: f64,
        server: Mux,
        client: Mux,
        down: Path,
        up: Path,
        each: usize,
        /// When each datagram arrived, and how old it was.
        ages: Vec<(f64, f64)>,
        reliable: Vec<(f64, Vec<u8>)>,
    }

    impl Game {
        fn new(rate: f64, delay: f64, each: usize) -> Game {
            Game {
                now: 0.0,
                server: Mux::new(0.0),
                client: Mux::new(0.0),
                down: Path::new(rate, delay),
                up: Path::new(rate, delay),
                each,
                ages: Vec::new(),
                reliable: Vec::new(),
            }
        }

        fn run(&mut self, seconds: f64) {
            let until = self.now + seconds;
            let mut tick = 0u32;
            while self.now < until {
                self.now += 0.001;
                tick += 1;
                if tick.is_multiple_of(16) {
                    let mut left = self.each;
                    while left > 0 {
                        let size = left.clamp(8, 1000);
                        let mut bytes = vec![0; size];
                        bytes[..8].copy_from_slice(&self.now.to_le_bytes());
                        self.server.send_unreliable(bytes, self.now);
                        left = left.saturating_sub(size);
                    }
                }
                while let Some(bytes) = self.server.take(self.now) {
                    self.down.send(bytes, self.now);
                }
                while let Some(bytes) = self.down.arrived(self.now) {
                    for arrived in self.client.receive(&bytes, self.now).unwrap() {
                        match arrived {
                            Arrived::Unreliable(bytes) => {
                                let sent = f64::from_le_bytes(bytes[..8].try_into().unwrap());
                                self.ages.push((self.now, self.now - sent));
                            }
                            Arrived::Reliable(bytes) => self.reliable.push((self.now, bytes)),
                            Arrived::Close { .. } => {}
                        }
                    }
                }
                while let Some(bytes) = self.client.take(self.now) {
                    self.up.send(bytes, self.now);
                }
                while let Some(bytes) = self.up.arrived(self.now) {
                    self.server.receive(&bytes, self.now).unwrap();
                }
                assert_eq!(self.server.check(self.now), None, "at {}", self.now);
                assert_eq!(self.client.check(self.now), None, "at {}", self.now);
            }
        }

        /// The oldest datagram that arrived from `from` to now.
        fn oldest(&self, from: f64) -> f64 {
            let since = self.ages.iter().filter(|(at, _)| *at >= from);
            since.map(|(_, age)| *age).fold(0.0, f64::max)
        }
    }

    #[test]
    fn a_path_with_room_loses_nothing_and_waits_for_nothing() {
        let mut game = Game::new(1e6, 0.03, 3000);
        game.run(5.0);
        assert_eq!(game.server.dropped(), 0);
        assert!(game.oldest(0.0) < 0.05, "{}", game.oldest(0.0));
        let trip = game.server.round_trip().unwrap();
        assert!((0.055..0.09).contains(&trip), "{trip}");
    }

    #[test]
    fn a_path_too_slow_for_the_game_drops_old_datagrams_and_its_delay_does_not_grow() {
        // The game sends 180 kB/s down a path that carries 60.
        let mut game = Game::new(60e3, 0.04, 3000);
        game.run(60.0);
        assert!(game.server.dropped() > 1000);
        let (early, late) = (game.oldest(5.0), game.oldest(40.0));
        assert!(early < 0.45 && late < 0.4, "{early} then {late}");
        // What the path can carry, it carries.
        let arrived = game.ages.len() as f64 * 1000.0;
        assert!(arrived > 60e3 * 60.0 * 0.9, "{arrived}");
    }

    #[test]
    fn a_path_that_is_quick_again_has_room_for_all_at_once() {
        // The game sends 100 kB/s, down a path that carries a quarter of it for a while.
        let mut game = Game::new(25e3, 0.03, 1600);
        game.run(7.0);
        game.down.rate = 1e6;
        game.run(0.5);
        let (again, dropped) = (game.now, game.server.dropped());
        game.run(2.0);
        assert!(game.oldest(again) < 0.05, "{}", game.oldest(again));
        assert_eq!(game.server.dropped(), dropped);
    }

    #[test]
    fn a_path_that_stalls_sends_nothing_old_once_it_moves_again() {
        let mut game = Game::new(500e3, 0.03, 3000);
        game.run(5.0);
        game.down.stalled_until = game.now + 4.0;
        game.run(4.0);
        let again = game.now;
        game.run(3.0);
        // What was under way when it stalled is at most the window; then all is fresh.
        assert!(
            game.oldest(again + 0.5) < 0.2,
            "{}",
            game.oldest(again + 0.5)
        );
        assert!(game.server.dropped() > 100);
        let arrived = game.ages.iter().filter(|(at, _)| *at > again + 0.5).count();
        assert!(arrived > 350, "{arrived} came in 2.5 s once it moved again");
    }

    #[test]
    fn a_large_reliable_message_does_not_hold_up_the_datagrams() {
        let mut game = Game::new(1e6, 0.03, 1000);
        game.run(1.0);
        let big: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
        game.server.send_reliable(&big);
        game.server.send_reliable(b"after");
        game.run(8.0);
        assert!(game.reliable[0].1 == big, "it came whole");
        assert_eq!(game.reliable[1].1, b"after");
        let took = game.reliable[0].0 - 1.0;
        assert!(took < 7.0, "4 MB at 1 MB/s took {took} s");
        assert!(game.oldest(2.0) < 0.35, "{}", game.oldest(2.0));
    }

    #[test]
    fn a_reliable_message_gets_through_a_path_full_of_datagrams() {
        let mut game = Game::new(25e3, 0.03, 3000);
        game.run(3.0);
        game.server.send_reliable(&[9; 5000]);
        game.run(1.5);
        assert_eq!(game.reliable.len(), 1);
        assert!(game.oldest(3.0) < 0.6, "{}", game.oldest(3.0));
    }

    #[test]
    fn a_fast_far_path_is_filled() {
        let mut game = Game::new(5e6, 0.075, 100);
        game.server.send_reliable(&vec![7; 16_000_000]);
        game.run(9.0);
        assert_eq!(game.reliable.len(), 1, "16 MB at 5 MB/s within 9 s");
    }

    #[test]
    fn an_idle_socket_beats_and_a_silent_one_is_lost() {
        let (mut near, mut far) = (Mux::new(0.0), Mux::new(0.0));
        let mut now = 0.0;
        while now < 60.0 {
            now += LOOK_EVERY;
            while let Some(bytes) = near.take(now) {
                assert_eq!(far.receive(&bytes, now), Ok(vec![]));
            }
            while let Some(bytes) = far.take(now) {
                assert_eq!(near.receive(&bytes, now), Ok(vec![]));
            }
            assert_eq!((near.check(now), far.check(now)), (None, None));
        }
        assert_eq!(near.check(now + SILENCE / 2.0), None);
        let lost = near.check(now + SILENCE + 0.1).unwrap();
        assert_eq!((lost.by, lost.code), (Side::Local, TIMED_OUT));
        near.was_away(now + SILENCE + 0.1);
        assert_eq!(near.check(now + SILENCE + 0.2), None);
    }

    #[test]
    fn reliable_messages_that_only_pile_up_close_the_connection() {
        let mut mux = Mux::new(0.0);
        let message = vec![0; 16 * 1024 * 1024];
        for _ in 0..4 {
            assert_eq!(mux.check(0.0), None);
            mux.send_reliable(&message);
        }
        assert_eq!(mux.check(0.0).unwrap().code, TIMED_OUT);
        // A socket that lives, and answers nothing.
        let mut mux = Mux::new(0.0);
        mux.send_reliable(b"x");
        mux.take(0.0).unwrap();
        mux.heard(STUCK);
        assert_eq!(mux.check(STUCK - 1.0), None);
        assert_eq!(mux.check(STUCK + 1.0).unwrap().code, TIMED_OUT);
    }

    #[test]
    fn a_receiver_that_has_enough_stops_the_sender_at_its_window_and_loses_nothing() {
        let (mut near, mut far) = (Mux::new(0.0), Mux::new(0.0));
        let sent: Vec<Vec<u8>> = (0..400u32).map(|n| n.to_le_bytes().repeat(5000)).collect();
        for message in &sent {
            near.send_reliable(message);
        }
        far.hold(true);
        let (mut came, mut bytes, mut now) = (Vec::new(), 0, 0.0);
        let mut turn = |near: &mut Mux, far: &mut Mux, now: f64| {
            while let Some(message) = near.take(now) {
                bytes += message.len();
                for arrived in far.receive(&message, now).unwrap() {
                    match arrived {
                        Arrived::Reliable(message) => came.push(message),
                        other => panic!("{other:?}"),
                    }
                }
            }
            // The one that holds the other back is heard all the while.
            while let Some(message) = far.take(now) {
                near.receive(&message, now).unwrap();
            }
            assert_eq!((near.check(now), far.check(now)), (None, None));
            (bytes, came.len())
        };
        while now < 30.0 {
            now += LOOK_EVERY;
            let (bytes, _) = turn(&mut near, &mut far, now);
            assert!(bytes <= FIRST_WINDOW + SOCKET_MESSAGE, "{bytes}");
        }
        far.hold(false);
        while turn(&mut near, &mut far, now).1 < sent.len() {
            now += 0.01;
            assert!(now < 60.0);
        }
        assert!(came == sent, "all of it, in order");
    }

    #[test]
    fn a_sender_that_heeds_no_window_is_refused() {
        let mut mux = Mux::new(0.0);
        mux.hold(true);
        let message = vec![BEAT; SOCKET_MESSAGE];
        let most = (MOST_WINDOW + MOST_SOCKET_MESSAGE) / SOCKET_MESSAGE;
        for _ in 0..most {
            mux.receive(&message, 0.0).unwrap();
        }
        assert!(mux.receive(&message, 0.0).is_err());
    }

    #[test]
    fn a_close_comes_after_all_that_was_sent_and_is_known_to_have_arrived() {
        let (mut near, mut far) = (Mux::new(0.0), Mux::new(0.0));
        near.send_reliable(b"last");
        near.close(7, "bye");
        near.send_reliable(b"too late");
        let bytes = near.take(0.0).unwrap();
        assert!(!near.is_finished());
        assert_eq!(
            far.receive(&bytes, 0.1).unwrap(),
            [
                Arrived::Reliable(b"last".to_vec()),
                Arrived::Close {
                    code: 7,
                    reason: "bye".to_owned()
                }
            ]
        );
        near.receive(&far.take(0.1).unwrap(), 0.2).unwrap();
        assert!(near.is_finished());
    }

    #[test]
    fn what_breaks_the_rules_is_an_error() {
        let refused = |bytes: &[u8]| Mux::new(0.0).receive(bytes, 0.0).is_err();
        assert!(refused(&[9]), "an unknown record");
        assert!(refused(&[PIECE, 5, 0, 1]), "a piece cut short");
        assert!(refused(&[ARRIVED, 1]), "a count cut short");
        assert!(refused(&[ARRIVED, 1, 0, 0, 0]), "an answer to nothing");
        let size = NETWORK_MAX_DATAGRAM + 1;
        let mut large = vec![DATAGRAM, size as u8, (size >> 8) as u8];
        large.resize(3 + size, 0);
        assert!(refused(&large), "a datagram over the limit");
        assert!(
            refused(&[PIECE, 4, 0, 0, 0, 0, 2]),
            "a message over the limit"
        );
        assert!(!refused(&[]));
    }
}
