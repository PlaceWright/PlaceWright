//! The checks every [`MemoryStore`] must pass. Each takes a fresh backing and a way
//! to make a handle on it; every handle of one backing is a game server sharing the
//! same memory store.

use std::time::Duration;

use crate::{
    Bound, GameId, MapKind, MapName, MemoryEntry, MemoryError, MemoryKey, MemoryReply,
    MemoryRequest, MemoryResult, MemoryStore, MemoryWrite, QueueName, Range, RequestId, SortKey,
    Version, MAX_EXPIRY,
};

use super::{nap, PATIENCE};

/// A long enough expiry for a value that must not expire during a check.
const MINUTE: Duration = Duration::from_secs(60);

/// How long what must expire during a check is kept.
const BRIEF: Duration = Duration::from_millis(300);

/// A memory store whose replies are waited for, for tests only.
pub struct BlockingMemory<S> {
    pub store: S,
    arrived: Vec<(RequestId, MemoryResult)>,
}

impl<S: MemoryStore> BlockingMemory<S> {
    pub fn new(store: S) -> Self {
        BlockingMemory {
            store,
            arrived: Vec::new(),
        }
    }

    pub fn wait(&mut self, id: RequestId) -> MemoryResult {
        for _ in 0..PATIENCE {
            self.arrived.extend(self.store.poll());
            if let Some(at) = self.arrived.iter().position(|(done, _)| *done == id) {
                return self.arrived.remove(at).1;
            }
            nap();
        }
        panic!("no reply to {id:?}");
    }

    pub fn ask(&mut self, request: MemoryRequest) -> MemoryResult {
        let id = self.store.request(request);
        self.wait(id)
    }

    pub fn get(&mut self, key: &MemoryKey) -> Result<Option<MemoryEntry>, MemoryError> {
        match self.ask(MemoryRequest::Get(key.clone()))? {
            MemoryReply::Got(entry) => Ok(entry),
            other => panic!("a read was answered with {other:?}"),
        }
    }

    pub fn set(
        &mut self,
        key: &MemoryKey,
        value: &[u8],
        expires: Duration,
    ) -> Result<Version, MemoryError> {
        self.write(key, MemoryWrite::new(value, expires))
            .map(|(version, _)| version)
    }

    fn write(
        &mut self,
        key: &MemoryKey,
        write: MemoryWrite,
    ) -> Result<(Version, bool), MemoryError> {
        match self.ask(MemoryRequest::Set(key.clone(), write))? {
            MemoryReply::Stored { version, existed } => Ok((version, existed)),
            other => panic!("a write was answered with {other:?}"),
        }
    }

    pub fn remove(&mut self, key: &MemoryKey) -> Result<Option<MemoryEntry>, MemoryError> {
        match self.ask(MemoryRequest::Remove(key.clone()))? {
            MemoryReply::Removed(entry) => Ok(entry),
            other => panic!("a removal was answered with {other:?}"),
        }
    }

    pub fn write_if(
        &mut self,
        key: &MemoryKey,
        expected: Option<Version>,
        value: &[u8],
    ) -> Result<Version, MemoryError> {
        let request = MemoryRequest::WriteIf {
            key: key.clone(),
            expected,
            write: MemoryWrite::new(value, MINUTE),
        };
        match self.ask(request)? {
            MemoryReply::Stored { version, .. } => Ok(version),
            other => panic!("a checked write was answered with {other:?}"),
        }
    }

    fn keys(&mut self, range: Range) -> String {
        match self.ask(MemoryRequest::Range(range)).unwrap() {
            MemoryReply::Items(items) => items.into_iter().map(|(key, _)| key).collect(),
            other => panic!("a range was answered with {other:?}"),
        }
    }

    fn size(&mut self, request: MemoryRequest) -> u64 {
        match self.ask(request).unwrap() {
            MemoryReply::Size(size) => size,
            other => panic!("a size was answered with {other:?}"),
        }
    }

    fn add(&mut self, value: &str, priority: f64, expires: Duration) {
        let request = MemoryRequest::Add {
            queue: queue(),
            value: value.into(),
            priority,
            expires,
        };
        assert_eq!(self.ask(request), Ok(MemoryReply::Added));
    }

    /// Reads a queue: what was read, run together, and the read's id.
    fn read(&mut self, count: u32, all_or_nothing: bool, hidden_for: Duration) -> (String, String) {
        let request = MemoryRequest::Read {
            queue: queue(),
            count,
            all_or_nothing,
            hidden_for,
        };
        match self.ask(request).unwrap() {
            MemoryReply::Read { id, values } => {
                assert_eq!(id.is_empty(), values.is_empty());
                (String::from_utf8(values.concat()).unwrap(), id)
            }
            other => panic!("a queue's read was answered with {other:?}"),
        }
    }

    fn finish(&mut self, id: &str) {
        let request = MemoryRequest::Finish {
            queue: queue(),
            id: id.to_owned(),
        };
        assert_eq!(self.ask(request), Ok(MemoryReply::Finished));
    }

    fn queued(&mut self, without_hidden: bool) -> u64 {
        self.size(MemoryRequest::QueueSize {
            queue: queue(),
            without_hidden,
        })
    }
}

fn key(game: u64) -> MemoryKey {
    MemoryKey::new(GameId(game), "lobby", "user_1")
}

fn queue() -> QueueName {
    QueueName {
        game: GameId(1),
        name: "waiting".to_owned(),
    }
}

fn map(kind: MapKind) -> MapName {
    MapName {
        game: GameId(1),
        kind,
        name: "best".to_owned(),
    }
}

fn all(kind: MapKind) -> Range {
    Range {
        map: map(kind),
        ascending: true,
        lower: Bound::default(),
        upper: Bound::default(),
        limit: 100,
    }
}

fn wait_out_the_brief() {
    for _ in 0..1000 {
        nap();
    }
}

pub fn a_value_is_read_back_and_removed<B, S: MemoryStore>(backing: &B, connect: impl Fn(&B) -> S) {
    let mut store = BlockingMemory::new(connect(backing));
    assert_eq!(store.get(&key(1)).unwrap(), None);
    let version = store.set(&key(1), b"5", MINUTE).unwrap();
    let entry = store.get(&key(1)).unwrap().unwrap();
    let expected = MemoryEntry {
        value: b"5".to_vec(),
        sort_key: None,
        version,
    };
    assert_eq!(entry, expected);
    // A write says whether it wrote over something.
    let again = store.write(&key(1), MemoryWrite::new(*b"6", MINUTE));
    assert!(matches!(again, Ok((_, true))));
    assert_eq!(store.remove(&key(1)).unwrap().unwrap().value, b"6");
    assert_eq!(store.get(&key(1)).unwrap(), None);
    assert_eq!(store.remove(&key(1)).unwrap(), None);
    let again = store.write(&key(1), MemoryWrite::new(*b"7", MINUTE));
    assert!(matches!(again, Ok((_, false))));
}

pub fn every_part_of_the_key_counts<B, S: MemoryStore>(backing: &B, connect: impl Fn(&B) -> S) {
    let mut store = BlockingMemory::new(connect(backing));
    let keys = [
        key(1),
        key(2),
        key(u64::MAX),
        MemoryKey::sorted(GameId(1), "lobby", "user_1"),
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
    let first = store.write_if(&key(1), None, b"1").unwrap();
    let stale = store.write_if(&key(1), None, b"x");
    assert!(matches!(stale, Err(MemoryError::Conflict(Some(entry))) if entry.value == b"1"));
    let second = store.write_if(&key(1), Some(first), b"2").unwrap();
    assert!(second > first);
    let stale = store.write_if(&key(1), Some(first), b"x");
    assert!(matches!(stale, Err(MemoryError::Conflict(Some(entry))) if entry.value == b"2"));
    store.remove(&key(1)).unwrap();
    let stale = store.write_if(&key(1), Some(second), b"x");
    assert_eq!(stale, Err(MemoryError::Conflict(None)));
    // A version is not given again after a removal.
    let third = store.set(&key(1), b"3", MINUTE).unwrap();
    assert!(third > second);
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
        write: MemoryWrite::new(value, MINUTE),
    };
    let our_id = ours.store.request(request(b"ours"));
    let their_id = theirs.store.request(request(b"theirs"));
    let outcomes = [ours.wait(our_id), theirs.wait(their_id)];
    let won = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
    assert_eq!(won, 1, "{outcomes:?}");
    assert!(outcomes
        .iter()
        .any(|outcome| matches!(outcome, Err(MemoryError::Conflict(Some(_))))));
}

pub fn a_value_is_gone_once_it_expires<B, S: MemoryStore>(backing: &B, connect: impl Fn(&B) -> S) {
    let mut store = BlockingMemory::new(connect(backing));
    store.set(&key(1), b"brief", BRIEF).unwrap();
    store.set(&key(2), b"kept", MINUTE).unwrap();
    let other = MemoryKey::new(GameId(1), "lobby", "user_2");
    store.set(&other, b"kept", MINUTE).unwrap();
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"brief");
    // A value written again lives as long as the last write says.
    let renewed = MemoryKey::new(GameId(1), "lobby", "user_3");
    store.set(&renewed, b"brief", BRIEF).unwrap();
    store.set(&renewed, b"kept", MINUTE).unwrap();
    wait_out_the_brief();
    assert_eq!(store.get(&key(1)).unwrap(), None);
    for kept in [&key(2), &other, &renewed] {
        assert_eq!(store.get(kept).unwrap().unwrap().value, b"kept");
    }
    let lobby = key(1).map;
    assert_eq!(store.size(MemoryRequest::Size(lobby.clone())), 2);
    let listed = Range {
        map: lobby,
        ..all(MapKind::Hash)
    };
    assert_eq!(store.keys(listed), "user_2user_3");
    // An expired key is absent to a checked write as well.
    store.write_if(&key(1), None, b"new").unwrap();
}

pub fn an_expiry_past_the_limits_is_refused<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut store = BlockingMemory::new(connect(backing));
    let failed =
        |outcome: Result<Version, MemoryError>| matches!(outcome, Err(MemoryError::Failed(_)));
    assert!(failed(store.set(&key(1), b"x", Duration::ZERO)));
    let too_long = MAX_EXPIRY + Duration::from_secs(1);
    assert!(failed(store.set(&key(1), b"x", too_long)));
    let checked = store.ask(MemoryRequest::WriteIf {
        key: key(1),
        expected: None,
        write: MemoryWrite::new(*b"x", too_long),
    });
    assert!(matches!(checked, Err(MemoryError::Failed(_))));
    let added = store.ask(MemoryRequest::Add {
        queue: queue(),
        value: b"x".to_vec(),
        priority: 0.0,
        expires: too_long,
    });
    assert!(matches!(added, Err(MemoryError::Failed(_))));
    assert_eq!(store.get(&key(1)).unwrap(), None);
    store.set(&key(1), b"x", MAX_EXPIRY).unwrap();
}

pub fn a_hash_map_lists_its_items_by_key<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut store = BlockingMemory::new(connect(backing));
    assert_eq!(store.keys(all(MapKind::Hash)), "");
    for key in ["c", "a", "\u{e9}", "B", "b"] {
        let key = MemoryKey::new(GameId(1), "best", key);
        store.set(&key, key.key.as_bytes(), MINUTE).unwrap();
    }
    let elsewhere = MemoryKey::new(GameId(1), "other", "z");
    store.set(&elsewhere, b"z", MINUTE).unwrap();
    assert_eq!(store.keys(all(MapKind::Hash)), "Babc\u{e9}");
    let part = Range {
        lower: Bound {
            key: Some("a".to_owned()),
            ..Bound::default()
        },
        limit: 2,
        ..all(MapKind::Hash)
    };
    assert_eq!(store.keys(part.clone()), "bc");
    match store.ask(MemoryRequest::Range(part)).unwrap() {
        MemoryReply::Items(items) => assert_eq!(items[0].1.value, b"b"),
        other => panic!("a range was answered with {other:?}"),
    }
    assert_eq!(store.size(MemoryRequest::Size(map(MapKind::Hash))), 5);
    assert_eq!(store.size(MemoryRequest::Size(map(MapKind::Sorted))), 0);
}

pub fn a_sorted_map_is_ordered_by_sort_key_and_then_key<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut store = BlockingMemory::new(connect(backing));
    let number = |n| Some(SortKey::Number(n));
    let text = |t: &str| Some(SortKey::Text(t.to_owned()));
    let items = [
        ("a", None),
        ("b", text("x")),
        ("c", number(3.25)),
        ("d", number(-1.0)),
        ("e", number(3.25)),
        ("f", text("w")),
        ("g", None),
        // Written twice below: only the last sort key counts.
        ("h", number(100.0)),
    ];
    for (key, sort_key) in &items {
        let key = MemoryKey::sorted(GameId(1), "best", *key);
        let write = MemoryWrite {
            sort_key: sort_key.clone(),
            ..MemoryWrite::new(*b"1", MINUTE)
        };
        store.write(&key, write.clone()).unwrap();
        let entry = store.get(&key).unwrap().unwrap();
        assert_eq!(entry.sort_key, write.sort_key);
    }
    let h = MemoryKey::sorted(GameId(1), "best", "h");
    let write = MemoryWrite {
        sort_key: number(0.5),
        ..MemoryWrite::new(*b"2", MINUTE)
    };
    store.write(&h, write).unwrap();
    assert_eq!(store.keys(all(MapKind::Sorted)), "dhcefbag");
    let mut list = |ascending, lower: (_, Option<&str>), upper: (_, Option<&str>), limit| {
        let bound = |(sort_key, key): (_, Option<&str>)| Bound {
            sort_key,
            key: key.map(str::to_owned),
        };
        store.keys(Range {
            ascending,
            lower: bound(lower),
            upper: bound(upper),
            limit,
            ..all(MapKind::Sorted)
        })
    };
    let none = || (None, None);
    assert_eq!(list(true, none(), none(), 3), "dhc");
    assert_eq!(list(false, none(), none(), 3), "gab");
    // A bound with a key is one item; one with a sort key alone is all that have it.
    assert_eq!(list(true, (number(3.25), Some("c")), none(), 9), "efbag");
    assert_eq!(list(true, (number(3.25), None), none(), 9), "fbag");
    assert_eq!(list(true, none(), (number(3.25), None), 9), "dh");
    assert_eq!(list(false, none(), (number(3.25), Some("e")), 9), "chd");
    assert_eq!(list(true, (None, Some("a")), none(), 9), "g");
    assert_eq!(list(true, (text("w"), None), (None, Some("g")), 9), "ba");
    // It need not be there, and a range turned round holds nothing.
    assert_eq!(list(true, (number(1.0), None), (text("w"), None), 9), "ce");
    assert_eq!(list(true, (text("w"), None), (number(1.0), None), 9), "");
    store.remove(&h).unwrap();
    assert_eq!(store.keys(all(MapKind::Sorted)), "dcefbag");
    assert_eq!(store.size(MemoryRequest::Size(map(MapKind::Sorted))), 7);
}

pub fn a_queue_is_read_by_priority_and_then_age<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut store = BlockingMemory::new(connect(backing));
    let mut other = BlockingMemory::new(connect(backing));
    assert_eq!(store.read(5, false, MINUTE), (String::new(), String::new()));
    for (value, priority) in [("a", 0.0), ("b", 1.5), ("c", 0.0), ("d", -1.0), ("e", 1.5)] {
        store.add(value, priority, MINUTE);
    }
    assert_eq!(other.queued(false), 5);
    // More than there are: nothing, or what there is.
    assert_eq!(store.read(6, true, MINUTE).0, "");
    let (first, first_id) = store.read(2, true, MINUTE);
    assert_eq!(first, "be");
    // What one reader holds no other reads.
    let (second, second_id) = other.read(9, false, MINUTE);
    assert_eq!(second, "acd");
    assert_ne!(first_id, second_id);
    assert_eq!(store.read(1, false, MINUTE).0, "");
    assert_eq!((store.queued(false), store.queued(true)), (5, 0));
    // Any server may finish a read, and only what it read goes.
    other.finish(&first_id);
    assert_eq!(store.queued(false), 3);
    store.finish("nothing gave this");
    store.finish("");
    assert_eq!(store.queued(false), 3);
}

pub fn a_value_read_and_not_finished_is_seen_again<B, S: MemoryStore>(
    backing: &B,
    connect: impl Fn(&B) -> S,
) {
    let mut store = BlockingMemory::new(connect(backing));
    store.add("a", 0.0, MINUTE);
    store.add("b", 5.0, MINUTE);
    store.add("c", 9.0, BRIEF);
    let (read, late) = store.read(2, false, BRIEF);
    assert_eq!(read, "cb");
    wait_out_the_brief();
    // The one that expired is gone, hidden or not; the other is in its old place.
    assert_eq!((store.queued(false), store.queued(true)), (2, 2));
    store.finish(&late);
    assert_eq!(store.queued(false), 2);
    let (read, id) = store.read(9, false, MINUTE);
    assert_eq!(read, "ba");
    // An old read's id does nothing to a newer read of the same values.
    store.finish(&late);
    assert_eq!(store.queued(false), 2);
    store.finish(&id);
    assert_eq!(store.queued(false), 0);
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
            a_hash_map_lists_its_items_by_key,
            a_sorted_map_is_ordered_by_sort_key_and_then_key,
            a_queue_is_read_by_priority_and_then_age,
            a_value_read_and_not_finished_is_seen_again,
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
