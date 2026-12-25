//! The transport over QUIC, through `quinn`: a [`QuicListener`] for a game server, a
//! [`QuicConnector`] for a client, and the [`QuicConnection`] both give.
//!
//! The listener's one UDP port also takes browsers, over WebTransport through
//! `wtransport`: a browser offers the protocol name `h3` where a native client offers
//! [`ALPN`], and its session gives a [`QuicConnection`] like any other.
//! [`WebTransportClient`] reaches a server that way from native code, as a browser
//! does, for tests and tools.
//!
//! This crate is native only and not client-safe: it uses threads and sockets. The
//! browser client reaches the same server through the browser's own WebTransport.
//!
//! Nothing here waits in a frame. Each endpoint has a thread of its own,
//! `placewright-quic`, which owns a current-thread `tokio` runtime and the `quinn`
//! endpoint. A send crosses to it on a channel; what arrives is put in queues that
//! `recv` empties. The caller never touches `tokio`.
//!
//! - The reliable channel is one two-way stream, opened by the client, as
//!   [`placewright_transport::stream`] lays it out.
//! - The unreliable channel is QUIC datagrams, or WebTransport's, one message each.
//! - The server's certificate is self-signed and made at startup, and a new one every
//!   [`CERTIFICATE_RENEWAL`]; a client checks it against the SHA-256 hash its address
//!   carries. See [`ServerIdentity`].
//!
//! The design is in `.claude/docs/design/quic-and-webtransport.md`.

mod certificate;
mod client;
mod connection;
mod driver;
mod listener;
mod webtransport;

use std::time::Duration;

pub use certificate::{
    hash_of, CertificateHash, ServerIdentity, CERTIFICATE_LIFETIME, CERTIFICATE_RENEWAL,
};
pub use connection::{QuicConnection, QuicConnector};
pub use listener::QuicListener;
pub use placewright_transport::address::{QuicAddress, SCHEME};
pub use webtransport::WebTransportClient;

/// The protocol name a native client offers in the TLS handshake.
pub const ALPN: &[u8] = b"placewright/1";

/// The protocol name a browser offers for WebTransport, HTTP/3's. Anything but this
/// and [`ALPN`] is refused.
pub const WEBTRANSPORT_ALPN: &[u8] = b"h3";

/// The largest unreliable message, in bytes. It is fixed, so a message that fits once
/// always fits, whatever the path allows later.
///
/// On a path of QUIC's smallest packet size, 1200 bytes, `quinn` with its 8-byte
/// connection ids takes a datagram of 1162. The rest is margin: a peer may choose
/// connection ids of up to 20 bytes, and a WebTransport datagram carries its session
/// id in front, one byte for the first session of a connection.
pub const QUIC_MAX_DATAGRAM: usize = placewright_transport::NETWORK_MAX_DATAGRAM;

/// A connection that has heard nothing for this long is closed with
/// [`placewright_transport::close::TIMED_OUT`]. The smaller of the two ends' values
/// holds.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a connection with nothing else to send proves it is alive. Well under
/// the idle timeout, so a lost probe or two does not end a healthy connection.
pub const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(2);

/// How long a connect waits for the server to answer before it closes with
/// [`placewright_transport::close::UNREACHABLE`].
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a closing end waits for the other to finish reading what was sent before
/// it closes anyway.
pub const CLOSE_LINGER: Duration = Duration::from_secs(1);

/// The timings of one endpoint. Tests shorten them; a game uses the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuicConfig {
    pub idle_timeout: Duration,
    pub keep_alive_interval: Duration,
    pub connect_timeout: Duration,
    pub close_linger: Duration,
    /// How long a listener's certificates are valid.
    pub certificate_lifetime: Duration,
    /// How long a listener presents a certificate before it makes a new one.
    pub certificate_renewal: Duration,
}

impl Default for QuicConfig {
    fn default() -> Self {
        QuicConfig {
            idle_timeout: IDLE_TIMEOUT,
            keep_alive_interval: KEEP_ALIVE_INTERVAL,
            connect_timeout: CONNECT_TIMEOUT,
            close_linger: CLOSE_LINGER,
            certificate_lifetime: CERTIFICATE_LIFETIME,
            certificate_renewal: CERTIFICATE_RENEWAL,
        }
    }
}

// The game server and the client may each hold theirs on a thread of its own.
const _: () = {
    const fn is_send<T: Send>() {}
    is_send::<QuicConnection>();
    is_send::<QuicListener>();
    is_send::<QuicConnector>();
};
