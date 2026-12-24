//! The ids the roles pass around.

use std::fmt;

/// One game: a set of places with shared data. Every key, registry entry and join
/// carries it, so that one coordinator or data store can serve many games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GameId(pub u64);

/// One place of a game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlaceId(pub u64);

/// One user, the same at every login: `Player.UserId`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UserId(pub i64);

/// One running game server. The coordinator gives them out, and never gives one
/// twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServerId(pub u64);

/// Where a client reaches a game server. The roles pass it on without reading it:
/// only the launcher that made it and the transport that connects to it know what
/// it says.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ServerAddress(pub String);

macro_rules! display {
    ($($name:ident)*) => {$(
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )*};
}
display!(GameId PlaceId UserId ServerId ServerAddress);
