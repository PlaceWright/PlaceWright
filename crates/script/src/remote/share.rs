//! What one client may have a server keep for it: the events and invocations nobody has
//! heard yet, and the callbacks that run for it. Each is counted for the client's user, so
//! that what one sends takes nothing from the others, and one who leaves and comes again
//! begins no new count.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use placewright_core::InstanceId;

use super::Arguments;
use crate::runtime::Shared;

/// How many things are kept, and about how many bytes they take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Amount {
    count: usize,
    bytes: usize,
}

/// How many events, or invocations, of one client wait on one remote that nothing listens
/// to. One more is dropped. **Proposed:** Roblox documents a limit and not its size.
const ON_A_REMOTE: Amount = Amount {
    count: 256,
    bytes: 4 * 1024 * 1024,
};

/// The same on all remotes together. **Proposed:** four remotes' worth, which a game whose
/// server listens to what its clients fire never comes near.
const ON_ALL: Amount = Amount {
    count: 1024,
    bytes: 8 * 1024 * 1024,
};

/// How many callbacks run for one client at once. **Proposed:** Roblox documents no limit. It
/// is four seconds of the most a client may call, so a callback that waits for a data store
/// or a player's choice stays far below it, and a thread that waits is a few kilobytes.
const UNDER_WAY: Amount = Amount {
    count: 2048,
    bytes: 8 * 1024 * 1024,
};

/// How much is kept for each `K`; nothing for one that has nothing.
type Counts<K> = Rc<RefCell<HashMap<K, Amount>>>;

/// A part of what may be kept, given back when it is dropped.
pub(super) struct Share<K: Eq + Hash> {
    counts: Counts<K>,
    of: K,
    bytes: usize,
}

impl<K: Clone + Eq + Hash> Share<K> {
    /// The first is taken however large it is.
    fn take(counts: &Counts<K>, of: K, bytes: usize, most: Amount) -> Option<Share<K>> {
        let mut all = counts.borrow_mut();
        let held = all.get(&of).copied().unwrap_or_default();
        if held.count >= most.count || held.count > 0 && held.bytes + bytes > most.bytes {
            return None;
        }
        let now = Amount {
            count: held.count + 1,
            bytes: held.bytes + bytes,
        };
        all.insert(of.clone(), now);
        Some(Share {
            counts: Rc::clone(counts),
            of,
            bytes,
        })
    }
}

impl<K: Eq + Hash> Drop for Share<K> {
    fn drop(&mut self) {
        let mut all = self.counts.borrow_mut();
        if let Some(held) = all.get_mut(&self.of) {
            held.count -= 1;
            held.bytes -= self.bytes;
            if held.count == 0 {
                all.remove(&self.of);
            }
        }
    }
}

/// The share of something that waits to be heard.
pub(super) struct Unheard {
    _on_remote: Share<(InstanceId, Option<i64>)>,
    /// None for what came from a server, which its client trusts.
    _on_all: Option<Share<i64>>,
}

/// The share of a callback that runs, given back once, when it ends. One that can never end,
/// since nothing would resume it, gives it back when its thread is collected.
pub(super) type Running = Rc<Cell<Option<Share<i64>>>>;

#[derive(Default)]
pub(super) struct Shares {
    on_remotes: Counts<(InstanceId, Option<i64>)>,
    on_all: Counts<i64>,
    under_way: Counts<i64>,
}

/// The user whose client something came from.
pub(super) fn user_of(shared: &Shared, from: Option<InstanceId>) -> Option<i64> {
    let player = from?;
    Some(shared.model.borrow().read(player).whole("UserId", 0))
}

impl Shares {
    /// A share for something from `user` that is to wait on a remote, if there is room.
    pub(super) fn wait(
        &self,
        remote: InstanceId,
        user: Option<i64>,
        what: &Arguments,
    ) -> Option<Unheard> {
        let bytes = what.weight();
        let on_remote = Share::take(&self.on_remotes, (remote, user), bytes, ON_A_REMOTE)?;
        let on_all = match user {
            Some(user) => Some(Share::take(&self.on_all, user, bytes, ON_ALL)?),
            None => None,
        };
        Some(Unheard {
            _on_remote: on_remote,
            _on_all: on_all,
        })
    }

    /// A share for a callback that is to run for `user`, if there is room.
    pub(super) fn run(&self, user: i64, what: &Arguments) -> Option<Share<i64>> {
        Share::take(&self.under_way, user, what.weight(), UNDER_WAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_is_given_back_and_the_first_is_taken_however_large() {
        let counts: Counts<i64> = Counts::default();
        let most = Amount {
            count: 2,
            bytes: 10,
        };
        let large = Share::take(&counts, 1, 100, most).unwrap();
        assert!(Share::take(&counts, 1, 1, most).is_none());
        // Another's are its own.
        let other = Share::take(&counts, 2, 5, most).unwrap();
        drop(large);
        let small = [5, 5].map(|bytes| Share::take(&counts, 1, bytes, most).unwrap());
        assert!(Share::take(&counts, 1, 0, most).is_none());
        drop((small, other));
        assert!(counts.borrow().is_empty());
    }
}
