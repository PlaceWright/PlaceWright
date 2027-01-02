//! The coordinator's part: carrying one player's connection between their WebSocket and
//! the game server.

use std::time::Duration;

use placewright_quic::RelayEnd;
use placewright_transport::close::UNREACHABLE;
use placewright_transport::mux::Arrived;
use placewright_transport::{Channel, CloseInfo, ConnectionState, Side};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::WebSocketStream;

use crate::socket::{info, Socket};

/// How long a client has to send its first reliable message, its join, before the relay
/// lets go of it.
pub const FIRST_MESSAGE: Duration = Duration::from_secs(10);

/// How often each side is told how far away the other is.
const HOP_EVERY: Duration = Duration::from_secs(2);

/// The most bytes that wait here on their way to either end before the relay holds back
/// the end they come from.
const MOST_WAITING: usize = 1024 * 1024;

/// Carries both channels between a client's `socket` and a game server until either
/// closes, and passes on how it closed. `joined` is called when the client's first
/// reliable message has gone to the game server, which shows that this is the connection
/// the client plays over; a client that sends none within `patience` is let go. `largest`
/// is the largest message the game server takes from a client.
///
/// An end that does not keep up holds back the other, and only what goes that way: a
/// client by its [window](placewright_transport::mux), a game server by QUIC's.
pub async fn carry<S: AsyncRead + AsyncWrite + Unpin>(
    socket: WebSocketStream<S>,
    server: RelayEnd,
    patience: Duration,
    largest: usize,
    joined: impl FnOnce(),
) {
    let mut socket = Socket::new(socket, true, largest);
    let mut joined = Some(joined);
    let patience = tokio::time::sleep(patience);
    tokio::pin!(patience);
    let mut hop = tokio::time::interval_at(tokio::time::Instant::now() + HOP_EVERY / 4, HOP_EVERY);
    loop {
        // Looked at first: once it says closed, everything that arrived is there.
        let state = server.state();
        while socket.mux.waiting() < MOST_WAITING {
            let Some(message) = server.recv(Channel::Reliable) else {
                break;
            };
            socket.mux.send_reliable(&message);
        }
        let now = socket.now();
        while let Some(message) = server.recv(Channel::Unreliable) {
            socket.mux.send_unreliable(message, now);
        }
        let closed = matches!(state, ConnectionState::Closed(_));
        if let (ConnectionState::Closed(why), true) = (state, server.is_empty(Channel::Reliable)) {
            socket.mux.close(why.code, &why.reason);
            return socket.finish().await;
        }
        // Nothing more goes to one that has closed.
        socket.mux.hold(!closed && server.unsent() >= MOST_WAITING);
        tokio::select! {
            arrived = socket.next() => match arrived {
                Ok(arrived) => for arrived in arrived {
                    match arrived {
                        Arrived::Reliable(message) => {
                            // A game server that has closed says so in its state.
                            let _ = server.send(Channel::Reliable, &message);
                            if let Some(joined) = joined.take() {
                                joined();
                            }
                        }
                        Arrived::Unreliable(message) => {
                            let _ = server.send(Channel::Unreliable, &message);
                        }
                        Arrived::Close { code, reason } => {
                            server.close(code, &reason);
                            return socket.finish().await;
                        }
                    }
                },
                Err(CloseInfo { by, code, reason }) => {
                    server.close(code, &reason);
                    // One that broke the rules is told; one that is gone is not there.
                    if by == Side::Local {
                        socket.mux.close(code, &reason);
                    }
                    return socket.finish().await;
                }
            },
            () = server.changed() => {}
            _ = hop.tick() => {
                if let Some(player) = socket.mux.round_trip() {
                    server.send_hop(player.min(60.0));
                }
                if let Some(beyond) = server.round_trip() {
                    socket.mux.send_hop(beyond.min(60.0));
                }
            }
            () = &mut patience, if joined.is_some() => {
                let why = info(Side::Local, UNREACHABLE, "nothing was asked of the game server");
                server.close(0, "");
                socket.mux.close(why.code, &why.reason);
                return socket.finish().await;
            }
        }
    }
}
