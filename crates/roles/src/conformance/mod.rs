//! The checks every [`DataStore`] must pass, shared by each implementation's tests.
//!
//! Each check takes a fresh, empty store and panics if the store gets something
//! wrong. [`data_store_conformance!`](crate::data_store_conformance) makes one test
//! of each. Built for this crate's tests and, with the `conformance` feature, for
//! the tests of a crate that implements the store.
//!
//! [`Blocking`] waits for a reply, which only a test or a tool may do: a game asks
//! and polls.

use std::collections::HashMap;
use std::time::Duration;

use crate::{
    Change, DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry, GameId,
    RequestId, Update, Version, Write,
};

pub mod data;
pub mod memory;
pub mod messaging;

pub use data::*;
pub use memory::BlockingMemory;
pub use messaging::Endpoint;

/// A key of one game; the store, scope and key are the same for every game.
pub fn key(game: u64) -> DataKey {
    DataKey::new(GameId(game), "coins", "global", "user_1")
}

/// When the checks' first writes are made: ten minutes into a clock hour, in
/// milliseconds since the Unix epoch.
pub const START_MS: u64 = 500_000 * 3_600_000 + 600_000;

/// How long [`Blocking::wait`] sleeps between two polls.
const NAP: Duration = Duration::from_millis(1);

/// How many polls [`Blocking::wait`] makes before it gives the reply up for lost.
const PATIENCE: u32 = 60_000;

/// A store whose replies are waited for, for tests and tools only. A reply that
/// arrives while another is waited for is kept until it is asked for.
pub struct Blocking<S> {
    pub store: S,
    arrived: HashMap<RequestId, DataResult>,
}

impl<S: DataStore> Blocking<S> {
    pub fn new(store: S) -> Self {
        Blocking {
            store,
            arrived: HashMap::new(),
        }
    }

    /// Polls the store until the reply to a request is there. Panics if it does
    /// not come.
    #[expect(
        clippy::disallowed_methods,
        reason = "only a test waits for a store; the game polls it each frame"
    )]
    pub fn wait(&mut self, id: RequestId) -> DataResult {
        for _ in 0..PATIENCE {
            self.arrived.extend(self.store.poll());
            if let Some(reply) = self.arrived.remove(&id) {
                return reply;
            }
            std::thread::sleep(NAP);
        }
        panic!("no reply to {id:?}");
    }

    /// Makes a request and waits for its reply.
    pub fn ask(&mut self, request: DataRequest) -> DataResult {
        let id = self.store.request(request);
        self.wait(id)
    }

    pub fn get(&mut self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        match self.ask(DataRequest::Get(key.clone()))? {
            DataReply::Got(entry) => Ok(entry),
            other => panic!("a read was answered with {other:?}"),
        }
    }

    /// Stores a value at [`START_MS`].
    pub fn set(&mut self, key: &DataKey, value: Vec<u8>) -> Result<Version, DataError> {
        self.write(key, Write::new(value, START_MS))
    }

    pub fn write(&mut self, key: &DataKey, write: Write) -> Result<Version, DataError> {
        match self.ask(DataRequest::Set(key.clone(), write))? {
            DataReply::Stored(version, _) => Ok(version),
            other => panic!("a write was answered with {other:?}"),
        }
    }

    /// Removes a key at [`START_MS`].
    pub fn remove(&mut self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        self.remove_at(key, START_MS)
    }

    pub fn remove_at(&mut self, key: &DataKey, now_ms: u64) -> Result<Option<Entry>, DataError> {
        let key = key.clone();
        match self.ask(DataRequest::Remove { key, now_ms })? {
            DataReply::Removed(entry) => Ok(entry),
            other => panic!("a removal was answered with {other:?}"),
        }
    }

    pub fn write_if(
        &mut self,
        key: &DataKey,
        expected: Option<Version>,
        value: Vec<u8>,
    ) -> Result<Version, DataError> {
        let request = DataRequest::WriteIf {
            key: key.clone(),
            expected,
            write: Write::new(value, START_MS),
        };
        match self.ask(request)? {
            DataReply::Stored(version, _) => Ok(version),
            other => panic!("a checked write was answered with {other:?}"),
        }
    }

    /// Runs an [`Update`] to its end.
    pub fn update(
        &mut self,
        key: &DataKey,
        change: &mut Change<'_>,
    ) -> Result<Option<Entry>, DataError> {
        let mut update = Update::start(&mut self.store, key.clone());
        loop {
            let reply = self.wait(update.waiting());
            if let Some(outcome) = update.step(&mut self.store, reply, change) {
                return outcome;
            }
        }
    }
}

pub fn a_value_is_read_back_and_removed(store: impl DataStore) {
    let mut store = Blocking::new(store);
    assert_eq!(store.get(&key(1)).unwrap(), None);
    let version = store.set(&key(1), b"5".to_vec()).unwrap();
    let entry = store.get(&key(1)).unwrap().unwrap();
    assert_eq!(
        (entry.value.as_slice(), entry.version),
        (&b"5"[..], version)
    );
    assert_eq!(store.remove(&key(1)).unwrap(), Some(entry));
    assert_eq!(store.get(&key(1)).unwrap(), None);
    assert_eq!(store.remove(&key(1)).unwrap(), None);
}

pub fn every_part_of_the_key_counts(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let keys = [
        key(1),
        DataKey::new(GameId(1), "gems", "global", "user_1"),
        DataKey::new(GameId(1), "coins", "other", "user_1"),
        DataKey::new(GameId(1), "coins", "global", "user_2"),
    ];
    for (i, key) in keys.iter().enumerate() {
        store.set(key, vec![i as u8]).unwrap();
    }
    for (i, key) in keys.iter().enumerate() {
        assert_eq!(store.get(key).unwrap().unwrap().value, [i as u8]);
    }
}

pub fn one_game_does_not_see_anothers_value(store: impl DataStore) {
    let mut store = Blocking::new(store);
    store.set(&key(1), b"mine".to_vec()).unwrap();
    assert_eq!(store.get(&key(2)).unwrap(), None);
    store.set(&key(2), b"theirs".to_vec()).unwrap();
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"mine");
    store.remove(&key(2)).unwrap();
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"mine");
    // A game id past the largest signed number is a game of its own too.
    assert_eq!(store.get(&key(u64::MAX)).unwrap(), None);
    store.set(&key(u64::MAX), b"far".to_vec()).unwrap();
    assert_eq!(store.get(&key(u64::MAX)).unwrap().unwrap().value, b"far");
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"mine");
}

pub fn a_checked_write_needs_the_version_that_is_there(store: impl DataStore) {
    let mut store = Blocking::new(store);
    // An absent key is expected with `None`.
    let first = store.write_if(&key(1), None, b"1".to_vec()).unwrap();
    let stale = store.write_if(&key(1), None, b"x".to_vec());
    assert!(matches!(stale, Err(DataError::Conflict(Some(entry))) if entry.value == b"1"));
    let second = store.write_if(&key(1), Some(first), b"2".to_vec()).unwrap();
    assert!(second > first);
    let stale = store.write_if(&key(1), Some(first), b"x".to_vec());
    assert!(matches!(stale, Err(DataError::Conflict(Some(entry))) if entry.value == b"2"));
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"2");
    store.remove(&key(1)).unwrap();
    // Expecting a version of a key that is absent fails, holding nothing.
    let stale = store.write_if(&key(1), Some(second), b"x".to_vec());
    assert_eq!(stale, Err(DataError::Conflict(None)));
    // A removed key is absent.
    store.write_if(&key(1), None, b"3".to_vec()).unwrap();
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"3");
}

pub fn a_version_is_not_given_again_after_a_removal(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let old = store.set(&key(1), b"old".to_vec()).unwrap();
    store.remove(&key(1)).unwrap();
    let new = store.set(&key(1), b"new".to_vec()).unwrap();
    assert_ne!(new, old);
    let stale = store.write_if(&key(1), Some(old), b"x".to_vec());
    assert!(matches!(stale, Err(DataError::Conflict(Some(_)))));
}

pub fn update_changes_the_value_or_leaves_it(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let mut add_one = |old: Option<&Entry>| {
        let old = old.map_or(0, |old| old.value[0]);
        Some(Write::new([old + 1], START_MS))
    };
    store.update(&key(1), &mut add_one).unwrap();
    let entry = store.update(&key(1), &mut add_one).unwrap().unwrap();
    assert_eq!(entry.value, [2]);
    assert_eq!(store.get(&key(1)).unwrap(), Some(entry.clone()));
    // Returning nothing writes nothing.
    let kept = store.update(&key(1), &mut |_| None).unwrap();
    assert_eq!(kept, Some(entry.clone()));
    assert_eq!(store.get(&key(1)).unwrap(), Some(entry));
}

pub fn update_starts_again_when_the_key_was_written_meanwhile(store: impl DataStore) {
    let mut store = Blocking::new(Raced {
        inner: store,
        race: true,
        theirs: Vec::new(),
    });
    let mut runs = 0;
    let entry = store
        .update(&key(1), &mut |old| {
            runs += 1;
            let old = old.map_or(0, |old| old.value[0]);
            Some(Write::new([old + 1], START_MS))
        })
        .unwrap()
        .unwrap();
    assert_eq!((runs, entry.value), (2, vec![11]));
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, [11]);
}

pub fn a_reply_comes_once_and_from_a_poll(mut store: impl DataStore) {
    assert_eq!(store.poll(), []);
    let first = store.request(DataRequest::Set(key(1), Write::new(*b"5", START_MS)));
    let second = store.request(DataRequest::Get(key(1)));
    assert_ne!(first, second);
    // Nothing is handed back but by a poll, and each reply by one poll only.
    let mut store = Blocking::new(store);
    let DataReply::Stored(version, info) = store.wait(first).unwrap() else {
        panic!("a write was not answered as one");
    };
    let entry = Entry {
        value: b"5".to_vec(),
        version,
        info,
    };
    assert_eq!(store.wait(second), Ok(DataReply::Got(Some(entry))));
    assert_eq!(store.store.poll(), []);
    let third = store.store.request(DataRequest::Get(key(2)));
    assert!(third != first && third != second);
    assert_eq!(store.wait(third), Ok(DataReply::Got(None)));
    assert_eq!(store.store.poll(), []);
}

pub fn requests_queued_together_complete_in_order(mut store: impl DataStore) {
    // Two keys written in turn and each read back, with a checked write that must
    // fail in the middle, all before the first poll.
    const ROUNDS: u8 = 100;
    let mut asked = Vec::new();
    for round in 0..ROUNDS {
        let key = key(u64::from(round % 2));
        asked.push(store.request(DataRequest::Set(key.clone(), Write::new([round], START_MS))));
        asked.push(store.request(DataRequest::Get(key.clone())));
        if round == ROUNDS / 2 {
            asked.push(store.request(DataRequest::WriteIf {
                key,
                expected: None,
                write: Write::new(*b"x", START_MS),
            }));
        }
    }
    assert!(asked.windows(2).all(|pair| pair[0] != pair[1]));

    let mut replies = Vec::new();
    let mut polls = 0;
    while replies.len() < asked.len() {
        replies.extend(store.poll());
        polls += 1;
        assert!(polls < PATIENCE, "the replies did not all come");
        nap();
    }
    let ids: Vec<RequestId> = replies.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, asked);

    let mut replies = replies.into_iter().map(|(_, reply)| reply);
    let mut last = None;
    for round in 0..ROUNDS {
        let Some(Ok(DataReply::Stored(version, info))) = replies.next() else {
            panic!("write {round} was not answered as one");
        };
        assert!(Some(version) > last, "versions go up in the order asked");
        last = Some(version);
        // The read sees the write made just before it, not a later one.
        let entry = Entry {
            value: vec![round],
            version,
            info,
        };
        assert_eq!(
            replies.next(),
            Some(Ok(DataReply::Got(Some(entry.clone()))))
        );
        if round == ROUNDS / 2 {
            assert_eq!(replies.next(), Some(Err(DataError::Conflict(Some(entry)))));
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "only a test waits for a store; the game polls it each frame"
)]
fn nap() {
    std::thread::sleep(NAP);
}

/// A store in which someone else writes the key once, between a read and the write
/// that follows it.
struct Raced<S> {
    inner: S,
    race: bool,
    /// The other writer's requests, whose replies are not ours to hand back.
    theirs: Vec<RequestId>,
}

impl<S: DataStore> DataStore for Raced<S> {
    fn request(&mut self, request: DataRequest) -> RequestId {
        if let DataRequest::WriteIf { key, .. } = &request {
            if std::mem::take(&mut self.race) {
                let id = self
                    .inner
                    .request(DataRequest::Set(key.clone(), Write::new([10], START_MS)));
                self.theirs.push(id);
            }
        }
        self.inner.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        let mut replies = self.inner.poll();
        replies.retain(|(id, _)| !self.theirs.contains(id));
        replies
    }
}

/// Makes one test of each conformance check, each given a store from `$new`, an
/// expression that makes a fresh, empty store. With `maybe`, `$new` gives an
/// `Option` of a store, and a test given `None` passes at once, saying so: for a
/// store that needs a server the machine may not have.
#[macro_export]
macro_rules! data_store_conformance {
    (maybe $new:expr) => {
        $crate::data_store_conformance!(@list maybe $new);
    };
    (@list $kind:ident $new:expr) => {
        $crate::data_store_conformance!(@$kind $new;
            a_value_is_read_back_and_removed,
            every_part_of_the_key_counts,
            one_game_does_not_see_anothers_value,
            a_checked_write_needs_the_version_that_is_there,
            a_version_is_not_given_again_after_a_removal,
            update_changes_the_value_or_leaves_it,
            update_starts_again_when_the_key_was_written_meanwhile,
            a_reply_comes_once_and_from_a_poll,
            requests_queued_together_complete_in_order,
            what_is_kept_beside_a_value_comes_back,
            the_last_write_of_each_hour_is_kept,
            a_removal_is_a_version_that_reads_as_nothing,
            a_version_that_was_replaced_is_kept_for_thirty_days,
            the_version_of_a_time_is_found,
            one_version_is_removed_for_good,
            versions_are_listed_both_ways_and_in_parts,
            keys_are_listed_by_scope_and_prefix,
            stores_are_listed_with_their_times,
            an_ordered_store_sorts_its_keys,
            an_ordered_store_keeps_no_older_version,
        );
    };
    (@maybe $new:expr; $($check:ident,)*) => {
        $(
            #[test]
            fn $check() {
                match $new {
                    Some(store) => $crate::conformance::$check(store),
                    None => eprintln!("skipped: no server to test against"),
                }
            }
        )*
    };
    (@always $new:expr; $($check:ident,)*) => {
        $(
            #[test]
            fn $check() {
                $crate::conformance::$check($new);
            }
        )*
    };
    ($new:expr) => {
        $crate::data_store_conformance!(@list always $new);
    };
}
