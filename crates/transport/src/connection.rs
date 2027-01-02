//! The transport interface: a listener, a connector and a connection.
//!
//! Every call returns at once. A connection moves whole messages as bytes; what the
//! bytes mean is the [frame](crate::frame) layer's business, through [`MessageConnection`].

use std::fmt;

use crate::frame::{self, FrameError, Message};

/// How a message travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Every message arrives, once, in the order sent. A QUIC or WebTransport stream.
    Reliable,
    /// A message may be lost or arrive out of order, and must fit one datagram
    /// ([`Connection::max_datagram_size`]). QUIC or WebTransport datagrams.
    Unreliable,
}

/// Which end closed a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// This end.
    Local,
    /// The other end.
    Remote,
}

/// Why a connection closed. QUIC and WebTransport both carry a code and a reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseInfo {
    pub by: Side,
    /// An application code. 0 is a normal close.
    pub code: u32,
    /// Text for the player, such as why a join was refused.
    pub reason: String,
}

/// Where a connection is in its life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    /// The handshake is under way. Sends are queued until it completes.
    Connecting,
    Open,
    /// Closed for good. Messages that arrived before the close can still be received.
    Closed(CloseInfo),
}

/// A send that could not be queued.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    /// The connection is closed.
    Closed,
    /// An unreliable message larger than one datagram, or any message larger than the
    /// frame allows.
    TooLarge { size: usize, max: usize },
}

/// A connect that failed before any handshake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectError {
    /// The address does not parse for this transport.
    InvalidAddress(String),
    /// Nothing is listening there.
    Refused(String),
}

/// A listen that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListenError {
    /// The address does not parse for this transport.
    InvalidAddress(String),
    /// Something already listens there.
    AddressInUse(String),
    /// The transport could not listen for another reason, given as text.
    Failed(String),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SendError::Closed => write!(f, "the connection is closed"),
            SendError::TooLarge { size, max } => {
                write!(f, "message of {size} bytes is larger than {max}")
            }
        }
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::InvalidAddress(a) => write!(f, "invalid address {a:?}"),
            ConnectError::Refused(a) => write!(f, "nothing is listening at {a:?}"),
        }
    }
}

impl fmt::Display for ListenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ListenError::InvalidAddress(a) => write!(f, "invalid address {a:?}"),
            ListenError::AddressInUse(a) => write!(f, "address {a:?} is already in use"),
            ListenError::Failed(why) => write!(f, "cannot listen: {why}"),
        }
    }
}

impl std::error::Error for SendError {}
impl std::error::Error for ConnectError {}
impl std::error::Error for ListenError {}

/// Bytes a connection has carried.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    pub received: u64,
    pub sent: u64,
}

/// One connection between a client and a game server. Every call returns at once.
///
/// The trait does not require `Send`: the browser's WebTransport objects cannot cross
/// threads. An implementation that can, such as the loopback, is `Send` itself.
pub trait Connection {
    /// Queues one whole message. Its bytes are copied; nothing is shared with the
    /// receiver.
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError>;

    /// Takes the next message that has arrived on the channel, if any.
    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>>;

    /// Where the connection is in its life. Once closed it stays closed.
    fn state(&self) -> ConnectionState;

    /// Closes the connection with a code and a reason the other end sees. Closing a
    /// closed connection does nothing.
    fn close(&mut self, code: u32, reason: &str);

    /// The largest message the unreliable channel takes, in bytes.
    fn max_datagram_size(&self) -> usize;

    /// The other end's address, as the transport writes it.
    fn remote_address(&self) -> &str;

    /// How long a message takes to the other end and back, in seconds, as the transport
    /// last measured it. `None` if it measures nothing.
    fn round_trip(&self) -> Option<f64> {
        None
    }

    /// Whether a relay is known to carry the connection, as the coordinator does for a
    /// player who comes by WebSocket.
    fn relayed(&self) -> bool {
        false
    }

    /// The bytes that have come and gone over the network since the connection opened, with
    /// all that the transport adds, as it counts them. `None` if it counts none.
    fn carried(&self) -> Option<Carried> {
        None
    }

    /// Says that a player has joined over the connection. Until then it may be closed by
    /// its listener, so that one who takes every place keeps nobody else out.
    fn settle(&mut self) {}

    /// The bytes of reliable messages that wait here until the network takes them, where
    /// the transport counts them.
    fn unsent(&self) -> usize {
        0
    }

    /// Whether the connection has closed, from either end.
    fn is_closed(&self) -> bool {
        matches!(self.state(), ConnectionState::Closed(_))
    }
}

/// A game server's end: accepts connections at an address.
pub trait Listener {
    /// The address clients connect to.
    fn address(&self) -> &str;

    /// Takes the next connection that has arrived, if any.
    fn accept(&mut self) -> Option<Box<dyn Connection>>;
}

/// A client's end: connects to an address.
pub trait Connector {
    /// Starts a connection. It may begin in [`ConnectionState::Connecting`]; a handshake
    /// that later fails shows as [`ConnectionState::Closed`].
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError>;
}

/// Sending and receiving typed messages over any connection: each one is encoded to a
/// [frame](crate::frame) on send and decoded and checked on receive.
pub trait MessageConnection {
    /// Encodes the message and queues its frame.
    fn send_message<M: Message>(&mut self, channel: Channel, message: &M) -> Result<(), SendError>;

    /// Encodes the message and queues its frame as a datagram if it fits in one, or
    /// else on the reliable channel. Returns the channel it went on.
    fn send_datagram_message<M: Message>(&mut self, message: &M) -> Result<Channel, SendError>;

    /// Takes the next frame that has arrived on the channel and decodes it. A damaged
    /// frame is dropped and returned as an error; the next call carries on.
    fn recv_message<M: Message>(&mut self, channel: Channel) -> Option<Result<M, FrameError>>;
}

fn encoded<M: Message>(message: &M) -> Result<Vec<u8>, SendError> {
    frame::encode(message).map_err(|e| match e {
        FrameError::TooLarge { size, max } => SendError::TooLarge { size, max },
        _ => unreachable!("encoding only fails on size"),
    })
}

impl<C: Connection + ?Sized> MessageConnection for C {
    fn send_message<M: Message>(&mut self, channel: Channel, message: &M) -> Result<(), SendError> {
        self.send(channel, &encoded(message)?)
    }

    fn send_datagram_message<M: Message>(&mut self, message: &M) -> Result<Channel, SendError> {
        let bytes = encoded(message)?;
        let channel = if bytes.len() <= self.max_datagram_size() {
            Channel::Unreliable
        } else {
            Channel::Reliable
        };
        self.send(channel, &bytes).map(|()| channel)
    }

    fn recv_message<M: Message>(&mut self, channel: Channel) -> Option<Result<M, FrameError>> {
        self.recv(channel).map(|bytes| frame::decode(&bytes))
    }
}
