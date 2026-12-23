//! How long each waiting step of a join may take, and the words a player is given when
//! one runs out or the connection is lost. The native player and the browser client
//! share them.

use std::time::Duration;

/// How long the coordinator has to give its first answer, the login's challenge. It
/// starts nothing, so a coordinator that takes longer cannot be reached.
pub const REACH_LIMIT: Duration = Duration::from_secs(10);

/// How long the whole of the coordinator's answer to a join may take. It may start a
/// game server first, which its launcher gives 60 seconds.
pub const JOIN_ANSWER_LIMIT: Duration = Duration::from_secs(90);

/// How long the game server has to let the player in, from the join sent on the
/// connection: the connection's own 5 seconds to open, then the place.
pub const LET_IN_LIMIT: Duration = Duration::from_secs(20);

/// How long a join may wait for the coordinator before the player is told a game
/// server is being started for it.
pub const SLOW_ANSWER: Duration = Duration::from_secs(3);

/// The coordinator could not be reached: `why` is what failed.
pub fn cannot_reach(why: &str) -> String {
    format!(
        "Cannot reach the game's server. Check your internet connection and try again; \
         if it keeps happening, the server may be down. ({why})"
    )
}

/// The coordinator did not answer the join within [`JOIN_ANSWER_LIMIT`].
pub const NO_ANSWER: &str = "The game's server took too long to answer. Try again in a \
    minute; if it keeps happening, the server may be busy or down.";

/// The game server could not be reached: `why` is the connection's reason.
pub fn cannot_connect(why: &str) -> String {
    format!(
        "Cannot connect to the game server. Check your internet connection and try again; \
         a firewall may be blocking it. ({why})"
    )
}

/// The game server did not let the player in within [`LET_IN_LIMIT`].
pub const NOT_LET_IN: &str = "The game server did not let you in in time. Try again; if it \
    keeps happening, the server may be busy.";

/// The connection was lost after the player was let in: `why` is its reason.
pub fn lost(why: &str) -> String {
    format!("Lost the connection to the game: {why}. Join again to keep playing.")
}

/// How many seconds after the player is let in the default loading screen goes from a
/// game with something in `ReplicatedFirst`. **Proposed:** Roblox documents a few seconds.
pub const OWN_SCREEN_AFTER: f64 = 5.0;
