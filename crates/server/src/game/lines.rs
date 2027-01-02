//! The lines a game server writes that a client can cause: a few a minute of each kind for
//! each user, and how many more there were.

use placewright_roles::UserId;

use super::server::warn;
use crate::quiet::{Few, LeftOut};

/// How many of each kind are written for a user in a minute. **Proposed:** enough to see
/// what a client does wrong, and that it is no single mishap.
const MOST: u32 = 5;

/// What a client caused a line with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Caused {
    Joined,
    Unreadable,
    RemoteCall,
    TeleportData,
}

impl Caused {
    fn left_out(self, lines: u64, user: &str) -> String {
        let what = match self {
            Caused::Joined => "joins",
            Caused::Unreadable => "messages that could not be read",
            Caused::RemoteCall => "remote calls that could not be read",
            Caused::TeleportData => "cases of teleport data that was dropped",
        };
        format!("{lines} more {what}, of {user}, were left out here")
    }
}

/// Kept for the whole server and not with a client, so that one who leaves and comes again
/// begins no new count.
pub(super) struct Lines(Few<(Caused, UserId)>);

impl Default for Lines {
    fn default() -> Self {
        Lines(Few::new(MOST))
    }
}

impl Lines {
    /// Whether a line that `user` caused is written.
    pub(super) fn may(&mut self, what: Caused, user: UserId, now: f64) -> bool {
        self.0.may((what, user), now)
    }

    /// Writes a warning that `user` caused, or counts it.
    pub(super) fn warn(&mut self, what: Caused, user: UserId, now: f64, text: &str) {
        if self.may(what, user, now) {
            warn(text);
        }
    }

    /// Says what was left out of the minutes that are over.
    pub(super) fn tell(&mut self, now: f64) {
        for LeftOut { of, lines } in self.0.left_out(now) {
            match of {
                Some((what, user)) => warn(&what.left_out(lines, &format!("user {user}"))),
                None => warn(&format!(
                    "{lines} lines about many users were left out here"
                )),
            }
        }
    }
}

impl Drop for Lines {
    fn drop(&mut self) {
        self.tell(f64::INFINITY);
    }
}
