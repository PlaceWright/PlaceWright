//! The codes a game server closes a client's connection with. The connection carries
//! the code and a reason the player can read; 0 is a normal close.

/// The ticket was good but the server could not add the player, or nobody joined over the
/// connection in time.
pub const JOIN_FAILED: u32 = 1;
/// The join carried no ticket.
pub const TICKET_MISSING: u32 = 2;
/// The ticket cannot be read: too short, too long, or of another version.
pub const TICKET_MALFORMED: u32 = 3;
/// The ticket's signature does not match it: it was changed, or another key made it.
pub const TICKET_ALTERED: u32 = 4;
/// The ticket's time is up.
pub const TICKET_EXPIRED: u32 = 5;
/// The ticket is for another game, place or server.
pub const TICKET_ELSEWHERE: u32 = 6;
/// The ticket has already admitted a connection.
pub const TICKET_USED: u32 = 7;
/// The client is from another build than the server, or its join could not be read,
/// which a client of the same build never sends. The reason says what to do.
pub const BUILD_MISMATCH: u32 = 8;
/// The game server has stopped: it was shut down, or the player hosting it left.
pub const SHUT_DOWN: u32 = 9;
/// The user joined the same server again from elsewhere, which took this connection's
/// place.
pub const JOINED_ELSEWHERE: u32 = 10;
/// A script of the game disconnected the player. The reason is the script's, or our own
/// words if it gave none.
pub const KICKED: u32 = 11;
/// The server has as many players as it takes.
pub const FULL: u32 = 12;
