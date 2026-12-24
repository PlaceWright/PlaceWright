//! Tickets: what lets a user into the server a join was answered with.
//!
//! The coordinator issues a ticket through a [`TicketIssuer`] handed to it at
//! startup, and the game server checks it with the key the launcher gave it. The
//! client carries the ticket as bytes it does not read, so it needs nothing of how a
//! ticket is made or checked.

use std::fmt;

use crate::{Arrival, GameId, PlaceId, ServerId, UserId};

/// A signed, short-lived pass into one game server, as bytes. Only the issuer and the
/// server that checks it read them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Ticket(pub Vec<u8>);

impl fmt::Debug for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Ticket({} bytes)", self.0.len())
    }
}

/// What a game server checks tickets with: the issuer's public key. It can check a
/// ticket and cannot make one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TicketKey(pub [u8; 32]);

/// The seat a ticket gives: who, and in which server of which place of which game.
/// The server takes the user's names from here, not from the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    pub game: GameId,
    pub place: PlaceId,
    pub server: ServerId,
    pub user: UserId,
    /// `Player.Name`.
    pub name: String,
    /// `Player.DisplayName`.
    pub display_name: String,
    /// Where the user was teleported from, if they were.
    pub arrival: Option<Arrival>,
}

/// Makes tickets. The coordinator holds one.
pub trait TicketIssuer {
    /// A new ticket for the seat, which expires a short time from now.
    fn issue(&mut self, seat: &Seat) -> Ticket;

    /// The key a game server checks this issuer's tickets with.
    fn key(&self) -> TicketKey;

    /// Bytes nobody without the issuer's private key can guess, never the same twice:
    /// what a server's `JobId` and a reserved server's id are made of.
    fn random(&mut self) -> [u8; 16];
}

/// An issuer for tests that signs nothing: its ticket is the seat's server and user
/// ids.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    pub struct Issuer;

    impl TicketIssuer for Issuer {
        fn issue(&mut self, seat: &Seat) -> Ticket {
            let mut bytes = seat.server.0.to_le_bytes().to_vec();
            bytes.extend_from_slice(&seat.user.0.to_le_bytes());
            Ticket(bytes)
        }

        fn key(&self) -> TicketKey {
            TicketKey([7; 32])
        }

        /// Counts, for tests.
        fn random(&mut self) -> [u8; 16] {
            thread_local! {
                static DRAWN: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
            }
            DRAWN.with(|drawn| {
                drawn.set(drawn.get() + 1);
                drawn.get().to_be_bytes()
            })
        }
    }
}
