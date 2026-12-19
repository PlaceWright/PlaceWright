//! The checks every [`MemoryStore`] must pass. Each takes a fresh backing and a way
//! to make a handle on it; every handle of one backing is a game server sharing the
//! same memory store.

use std::time::Duration;

use crate::{
    DataError, DataReply, DataResult, Entry, GameId, MemoryKey, MemoryRequest, MemoryStore,
    RequestId, Version, MAX_EXPIRY,
};

use super::{nap, PATIENCE};

/// A long enough expiry for a value that must not expire during a check.
const MINUTE: Duration = Duration::from_secs(60);

/// A memory store whose replies are waited for, for tests only.
pub struct BlockingMemory<S> {
    pub store: S,
    arrived: Vec<(RequestId, DataResult)>,
}

impl<S: MemoryStore> BlockingMemory<S> {
    pub fn new(store: S) -> Self {
        BlockingMemory {
            store,
            arrived: Vec::new(),
        }
    }

    pub fn wait(&mut self, id: RequestId) -> DataResult {
        for _ in 0..PATIENCE {
            self.arrived.extend(self.store.poll());
            if let Some(at) = self.arrived.iter().position(|(done, _)| *done == id) {
                return self.arrived.remove(at).1;
            }
            nap();
        }
        panic!("no reply to {id:?}");
    }

    pub fn ask(&mut self, request: MemoryRequest) -> DataResult {
        let id = self.store.request(request);
        self.wait(id)
    }

    pub fn get(&mut self, key: &MemoryKey) -> Result<Option<Entry>, DataError> {
        match self.ask(MemoryRequest::Get(key.clone()))? {
            DataReply::Got(entry) => Ok(entry),
            other => panic!("a read was answered with {other:?}"),
        }
    }

    pub fn set(
        &mut self,
        key: &MemoryKey,
        value: &[u8],
        expires: Duration,
    ) -> Result<Version, DataError> {
        let request = MemoryRequest::Set {
            key: key.clone(),
            value: value.to_vec(),
            expires,
        };
        match self.ask(request)? {
            DataReply::Stored(version) => Ok(version),
            other => panic!("a write was answered with {other:?}"),
        }
    }

    pub fn remove(&mut self, key: &MemoryKey) -> Result<Option<Entry>, DataError> {
        match self.ask(MemoryRequest::Remove(key.clone()))? {
            DataReply::Removed(entry) => Ok(entry),
            other => panic!("a removal was answered with {other:?}"),
        }
    }

    pub fn write_if(
        &mut self,
        key: &MemoryKey,
        expected: Option<Version>,
        value: Option<&[u8]>,
    ) -> Result<Option<Version>, DataError> {
        let request = MemoryRequest::WriteIf {
            key: key.clone(),
            expected,
            value: value.map(|value| (value.to_vec(), MINUTE)),
        };
        match self.ask(request)? {
            DataReply::Written(version) => Ok(version),
            other => panic!("a checked write was answered with {other:?}"),
        }
    }
}

fn key(game: u64) -> MemoryKey {
    MemoryKey::new(GameId(game), "lobby", "user_1")
}

pub fn a_value_is_read_back_and_removed<B, S: MemoryStore>(backing: &B, connect: impl Fn(&B) -> S) {
    let mut store = BlockingMemory::new(connect(backing));
    assert_eq!(store.get(&key(1)).unwrap(), None);
    let version = store.set(&key(1), b"5", MINUTE).unwrap();
    let entry = store.get(&key(1)).unwrap().unwrap();
    assert_eq!(
        (entry.value.as_slice(), entry.version),
        (&b"5"[..], version)
    );
    assert_eq!(store.remove(&key(1)).unwrap(), Some(entry));
    assert_eq!(store.get(&key(1)).unwrap(), None);
    assert_eq!(store.remove(&key(1)).unwrap(), None);
}

pub fn every_part_of_the_key_counts<B, S: MemoryStore>(backing: &B, connect: impl Fn(&B) -> S) {
    let mut store = BlockingMemory::new(connect(backing));
    let keys = [
        key(1),
        key(2),
        key(u64::MAX),
        MemoryKey::new(GameId(1), "lobby:", "user_1"),
        MemoryKey::new(GameId(1), "lobby", ":user_1"),
        MemoryKey::new(GameId(1), "lobb", "y:user_1"),
        MemoryKey::new(GameId(1), "lobby", "user_2"),
    ];
    for (i, key) in keys.iter().enumerate() {
        store.set(key, &[i as u8], MINUTE).unwrap();
    }
    for (i, key) in keys.iter().enumerate() {
        assert_eq!(store.get(key).unwrap().unwrap().value, [i as u8]);
    }
}

pub fn a_checked_write_needs_the_version_that_is_there<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut store = BlockingMemory::new(connect(backing));
    let first = store.write_if(&key(1), None, Some(b"1")).unwrap();
    let stale = store.write_if(&key(1), None, Some(b"x"));
    assert!(matches!(stale, Err(DataError::Conflict(Some(entry))) if entry.value == b"1"));
    let second = store.write_if(&key(1), first, Some(b"2")).unwrap();
    assert!(second > first);
    let stale = store.write_if(&key(1), first, Some(b"x"));
    assert!(matches!(stale, Err(DataError::Conflict(Some(entry))) if entry.value == b"2"));
    assert_eq!(store.write_if(&key(1), second, None).unwrap(), None);
    assert_eq!(store.get(&key(1)).unwrap(), None);
    let stale = store.write_if(&key(1), second, Some(b"x"));
    assert_eq!(stale, Err(DataError::Conflict(None)));
    // A version is not given again after a removal.
    let third = store.set(&key(1), b"3", MINUTE).unwrap();
    assert!(Some(third) > second);
}

pub fn handles_share_the_values_and_one_racing_write_wins<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut ours = BlockingMemory::new(connect(backing));
    let mut theirs = BlockingMemory::new(connect(backing));
    let seen = ours.set(&key(1), b"0", MINUTE).unwrap();
    assert_eq!(theirs.get(&key(1)).unwrap().unwrap().version, seen);
    // Both ask before either reply is polled.
    let request = |value: &[u8]| MemoryRequest::WriteIf {
        key: key(1),
        expected: Some(seen),
        value: Some((value.to_vec(), MINUTE)),
    };
    let our_id = ours.store.request(request(b"ours"));
    let their_id = theirs.store.request(request(b"theirs"));
    let outcomes = [ours.wait(our_id), theirs.wait(their_id)];
    let won = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
    assert_eq!(won, 1, "{outcomes:?}");
    assert!(outcomes
        .iter()
        .any(|outcome| matches!(outcome, Err(DataError::Conflict(Some(_))))));
}

pub fn a_value_is_gone_once_it_expires<B, S: MemoryStore>(backing: &B, connect: impl Fn(&B) -> S) {
    let mut store = BlockingMemory::new(connect(backing));
    store
        .set(&key(1), b"brief", Duration::from_millis(300))
        .unwrap();
    store.set(&key(2), b"kept", MINUTE).unwrap();
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"brief");
    for _ in 0..1000 {
        nap();
    }
    assert_eq!(store.get(&key(1)).unwrap(), None);
    assert_eq!(store.get(&key(2)).unwrap().unwrap().value, b"kept");
    // An expired key is absent to a checked write as well.
    store.write_if(&key(1), None, Some(b"new")).unwrap();
}

pub fn an_expiry_past_the_limits_is_refused<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut store = BlockingMemory::new(connect(backing));
    let failed = |outcome: Result<Version, DataError>| matches!(outcome, Err(DataError::Failed(_)));
    assert!(failed(store.set(&key(1), b"x", Duration::ZERO)));
    let too_long = MAX_EXPIRY + Duration::from_secs(1);
    assert!(failed(store.set(&key(1), b"x", too_long)));
    let checked = store.ask(MemoryRequest::WriteIf {
        key: key(1),
        expected: None,
        value: Some((b"x".to_vec(), too_long)),
    });
    assert!(matches!(checked, Err(DataError::Failed(_))));
    assert_eq!(store.get(&key(1)).unwrap(), None);
    store.set(&key(1), b"x", MAX_EXPIRY).unwrap();
}

/// Makes one test of each memory store check, as
/// [`messaging_conformance!`](crate::messaging_conformance) does.
#[macro_export]
macro_rules! memory_store_conformance {
    (maybe $backing:expr, $connect:expr) => {
        $crate::memory_store_conformance!(@tests $backing, $connect;
            a_value_is_read_back_and_removed,
            every_part_of_the_key_counts,
            a_checked_write_needs_the_version_that_is_there,
            handles_share_the_values_and_one_racing_write_wins,
            a_value_is_gone_once_it_expires,
            an_expiry_past_the_limits_is_refused,
        );
    };
    ($backing:expr, $connect:expr) => {
        $crate::memory_store_conformance!(maybe Some($backing), $connect);
    };
    (@tests $backing:expr, $connect:expr; $($check:ident,)*) => {
        $(
            #[test]
            fn $check() {
                match $backing {
                    Some(backing) => $crate::conformance::memory::$check(&backing, $connect),
                    None => eprintln!("skipped: no server to test against"),
                }
            }
        )*
    };
}
