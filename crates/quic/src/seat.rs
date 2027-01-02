//! A listener's places: each connection has one, from its first packet until it has gone.
//! One over which nobody has joined yet gives way when they are all held; see
//! [`placewright_transport::places`].

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};

use placewright_transport::close::UNREACHABLE;
use placewright_transport::lock;
use placewright_transport::places::{network, Places};
use quinn::VarInt;
use tokio::sync::Notify;

/// What a client is told whose connection gave way.
pub const GAVE_WAY: &str = "too many are joining this server at once: try again";

/// Where a connection comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum From {
    /// An address that may be made up: whoever has it is not held to what comes from it.
    Unproven,
    Network(IpAddr),
}

/// How many connections that gave up their place may still be open before no more browsers
/// are taken. `wtransport` keeps a connection open for as long as its client grants it no
/// stream, which no browser does, and gives nobody a way to close it.
const MOST_STUCK: usize = 64;

/// All the places of a listener.
#[derive(Clone)]
pub(crate) struct Seats(Arc<Mutex<Inner>>);

struct Inner {
    places: Places<From, Arc<Notify>>,
    /// How many browsers' connections were given up before there was a way to close them,
    /// and may be open still.
    stuck: usize,
}

impl Seats {
    pub(crate) fn new(most: usize) -> Seats {
        Seats(Arc::new(Mutex::new(Inner {
            places: Places::new(most),
            stuck: 0,
        })))
    }

    pub(crate) fn are_taken(&self) -> bool {
        lock(&self.0).places.is_full()
    }

    /// Whether another browser may be taken, when the endpoint has so many connections
    /// open, those that gave up their place among them.
    pub(crate) fn take_browsers(&self, open: usize) -> bool {
        let mut inner = lock(&self.0);
        let without_a_place = open.saturating_sub(inner.places.held());
        inner.stuck = inner.stuck.min(without_a_place);
        inner.stuck < MOST_STUCK
    }

    /// A browser's connection was given up before there was a way to close it.
    pub(crate) fn gave_up_a_browser(&self) {
        lock(&self.0).stuck += 1;
    }

    /// A place for a connection from `address`, which has shown that it is there or has
    /// not. `None` if there is none to be had.
    pub(crate) fn take(&self, address: SocketAddr, proven: bool) -> Option<Seat> {
        let from = match proven {
            true => From::Network(network(address.ip())),
            false => From::Unproven,
        };
        let wanted = Arc::new(Notify::new());
        let given = lock(&self.0).places.take(from, wanted.clone())?;
        if let Some(other) = given.gave_way {
            other.notify_one();
        }
        Some(Seat {
            seats: self.clone(),
            number: given.number,
            wanted,
            connection: OnceLock::new(),
        })
    }
}

/// One connection's place, given back when it is dropped.
pub(crate) struct Seat {
    pub(crate) seats: Seats,
    number: u64,
    /// Told once another has the place.
    wanted: Arc<Notify>,
    connection: OnceLock<quinn::Connection>,
}

impl Seat {
    /// The handshake is done, so the address is the client's own.
    pub(crate) fn connected(&self, connection: &quinn::Connection) {
        let from = From::Network(network(connection.remote_address().ip()));
        lock(&self.seats.0).places.comes_from(self.number, from);
        let _ = self.connection.set(connection.clone());
    }

    /// Whether the handshake is done.
    pub(crate) fn is_connected(&self) -> bool {
        self.connection.get().is_some()
    }

    /// Waits until another has been given the place.
    pub(crate) async fn is_wanted(&self) {
        self.wanted.notified().await;
    }

    /// Ends the connection at once, so that it costs nothing more.
    pub(crate) fn give_way(&self) {
        if let Some(connection) = self.connection.get() {
            connection.close(VarInt::from_u32(UNREACHABLE), GAVE_WAY.as_bytes());
        }
    }

    /// What the game server says it with that somebody has joined.
    pub(crate) fn settler(&self) -> Settler {
        Settler {
            seats: self.seats.clone(),
            number: self.number,
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        lock(&self.seats.0).places.leave(self.number);
    }
}

/// Says of a connection that it stays.
pub(crate) struct Settler {
    seats: Seats,
    number: u64,
}

impl Settler {
    pub(crate) fn settle(&self) {
        lock(&self.seats.0).places.settle(self.number);
    }
}
