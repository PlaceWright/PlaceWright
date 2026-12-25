//! The checks of what a data store keeps beside its values: older versions, notes,
//! times and lists.

use super::{Blocking, START_MS};
use crate::{
    DataError, DataKey, DataReply, DataRequest, DataStore, Entry, GameId, Info, ListKeys,
    ListStores, ListVersions, Sorted, StoreInfo, Version, VersionInfo, Write, KEPT_MS,
};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

fn key(key: &str) -> DataKey {
    DataKey::new(GameId(1), "coins", "global", key)
}

fn ranked(key: &str) -> DataKey {
    DataKey::new(GameId(1), "best", "global", key).ordered()
}

impl<S: DataStore> Blocking<S> {
    fn put(&mut self, key: &DataKey, value: &str, now_ms: u64) -> Version {
        self.write(key, Write::new(value, now_ms)).unwrap()
    }

    fn got(&mut self, request: DataRequest) -> Option<Entry> {
        match self.ask(request) {
            Ok(DataReply::Got(entry)) => entry,
            other => panic!("a read was answered with {other:?}"),
        }
    }

    fn version(&mut self, key: &DataKey, version: Version, now_ms: u64) -> Option<String> {
        let key = key.clone();
        self.got(DataRequest::GetVersion {
            key,
            version,
            now_ms,
        })
        .map(|entry| String::from_utf8(entry.value).unwrap())
    }

    fn version_at(&mut self, key: &DataKey, at_ms: u64, now_ms: u64) -> Option<String> {
        let key = key.clone();
        self.got(DataRequest::GetVersionAt { key, at_ms, now_ms })
            .map(|entry| String::from_utf8(entry.value).unwrap())
    }

    fn versions(&mut self, list: ListVersions) -> Vec<VersionInfo> {
        match self.ask(DataRequest::ListVersions(list)) {
            Ok(DataReply::Versions(versions)) => versions,
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn keys(&mut self, list: ListKeys) -> Vec<String> {
        match self.ask(DataRequest::ListKeys(list)) {
            Ok(DataReply::Keys(keys)) => keys,
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn stores(&mut self, list: ListStores) -> Vec<StoreInfo> {
        match self.ask(DataRequest::ListStores(list)) {
            Ok(DataReply::Stores(stores)) => stores,
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn sorted(&mut self, list: Sorted) -> Vec<(String, i64)> {
        match self.ask(DataRequest::Sorted(list)) {
            Ok(DataReply::Sorted(keys)) => keys,
            other => panic!("a list was answered with {other:?}"),
        }
    }
}

fn all_versions(key: &DataKey, now_ms: u64) -> ListVersions {
    ListVersions {
        key: key.clone(),
        ascending: true,
        from_ms: None,
        to_ms: None,
        after: None,
        limit: 100,
        now_ms,
    }
}

fn all_keys(scope: Option<&str>) -> ListKeys {
    ListKeys {
        game: GameId(1),
        store: "coins".to_owned(),
        scope: scope.map(str::to_owned),
        prefix: String::new(),
        after: None,
        limit: 100,
        exclude_deleted: false,
        now_ms: START_MS,
    }
}

fn all_stores() -> ListStores {
    ListStores {
        game: GameId(1),
        prefix: String::new(),
        after: None,
        limit: 100,
        now_ms: START_MS,
    }
}

fn all_sorted() -> Sorted {
    Sorted {
        game: GameId(1),
        store: "best".to_owned(),
        scope: "global".to_owned(),
        ascending: true,
        min: None,
        max: None,
        after: None,
        limit: 100,
    }
}

pub fn what_is_kept_beside_a_value_comes_back(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let write = Write {
        user_ids: vec![156, -2, i64::MAX],
        metadata: Some(b"{\"a\":1}".to_vec()),
        ..Write::new("5", START_MS)
    };
    let request = DataRequest::Set(key("a"), write.clone());
    let Ok(DataReply::Stored(version, info)) = store.ask(request) else {
        panic!("a write was not answered as one");
    };
    let expected = Info {
        user_ids: write.user_ids,
        metadata: write.metadata,
        created_ms: START_MS,
        updated_ms: START_MS,
    };
    assert_eq!(info, expected);
    let entry = store.get(&key("a")).unwrap().unwrap();
    assert_eq!((entry.version, entry.info), (version, expected));
    // A write that gives none has none, and the key keeps when it was made.
    let later = START_MS + MINUTE;
    let request = DataRequest::WriteIf {
        key: key("a"),
        expected: Some(version),
        write: Write::new("6", later),
    };
    let Ok(DataReply::Stored(_, info)) = store.ask(request) else {
        panic!("a write was not answered as one");
    };
    let expected = Info {
        created_ms: START_MS,
        updated_ms: later,
        ..Info::default()
    };
    assert_eq!(info, expected);
    let removed = store.remove_at(&key("a"), later).unwrap().unwrap();
    assert_eq!(removed.info, expected);
    // A key written again after its removal is a new one.
    store.put(&key("a"), "7", later + MINUTE);
    let entry = store.get(&key("a")).unwrap().unwrap();
    assert_eq!(entry.info.created_ms, later + MINUTE);
}

pub fn the_last_write_of_each_hour_is_kept(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    let second = store.put(&key, "2", START_MS + MINUTE);
    let third = store.put(&key, "3", START_MS + HOUR);
    let now = START_MS + HOUR;
    assert_eq!(store.version(&key, first, now), None);
    assert_eq!(store.version(&key, second, now).as_deref(), Some("2"));
    assert_eq!(store.version(&key, third, now).as_deref(), Some("3"));
    let listed = store.versions(all_versions(&key, now));
    let expected =
        [(second, START_MS + MINUTE), (third, now)].map(|(version, created_ms)| VersionInfo {
            version,
            created_ms,
            deleted: false,
        });
    assert_eq!(listed, expected);
    // The hours are the clock's, not counted from the first write.
    let fourth = store.put(&key, "4", now + 55 * MINUTE);
    assert_eq!(store.version(&key, third, now + HOUR).as_deref(), Some("3"));
    assert_eq!(
        store.version(&key, fourth, now + HOUR).as_deref(),
        Some("4")
    );
    assert_eq!(store.version(&key, Version(u64::MAX >> 1), now), None);
}

pub fn a_removal_is_a_version_that_reads_as_nothing(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    store.remove_at(&key, START_MS + 1).unwrap();
    // Nothing is removed twice.
    assert_eq!(store.remove_at(&key, START_MS + 2).unwrap(), None);
    let second = store.put(&key, "2", START_MS + 3);
    let now = START_MS + 3;
    // The same hour or not, a removal keeps what was there.
    assert_eq!(store.version(&key, first, now).as_deref(), Some("1"));
    let listed = store.versions(all_versions(&key, now));
    let marks: Vec<(u64, bool)> = listed.iter().map(|v| (v.created_ms, v.deleted)).collect();
    assert_eq!(
        marks,
        [
            (START_MS, false),
            (START_MS + 1, true),
            (START_MS + 3, false)
        ]
    );
    assert_eq!(store.version(&key, listed[1].version, now), None);
    assert_eq!((listed[0].version, listed[2].version), (first, second));
}

pub fn a_version_that_was_replaced_is_kept_for_thirty_days(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    // It counts from when it was replaced, however old it is.
    let replaced = START_MS + 3 * KEPT_MS;
    let second = store.put(&key, "2", replaced);
    let (before, after) = (replaced + KEPT_MS - 1, replaced + KEPT_MS);
    assert_eq!(store.version(&key, first, before).as_deref(), Some("1"));
    assert_eq!(store.versions(all_versions(&key, before)).len(), 2);
    assert_eq!(store.version(&key, first, after), None);
    assert_eq!(store.versions(all_versions(&key, after)).len(), 1);
    // The latest is kept for ever.
    let late = replaced + 9 * KEPT_MS;
    assert_eq!(store.version(&key, second, late).as_deref(), Some("2"));
    // A removed key is listed as long as it is kept.
    store.remove_at(&key, late).unwrap();
    let list = |now_ms| ListKeys {
        now_ms,
        ..all_keys(Some("global"))
    };
    assert_eq!(store.keys(list(late + KEPT_MS - 1)), ["a"]);
    assert_eq!(store.keys(list(late + KEPT_MS)), [""; 0]);
}

pub fn the_version_of_a_time_is_found(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    store.put(&key, "1", START_MS);
    store.put(&key, "2", START_MS + HOUR);
    store.put(&key, "3", START_MS + HOUR + MINUTE);
    store.remove_at(&key, START_MS + 2 * HOUR).unwrap();
    let now = START_MS + 3 * HOUR;
    let mut at = |at_ms: u64| store.version_at(&key, at_ms, now);
    assert_eq!(at(START_MS - 1), None);
    assert_eq!(at(START_MS).as_deref(), Some("1"));
    assert_eq!(at(START_MS + HOUR - 1).as_deref(), Some("1"));
    // The version of this time was written over within its hour.
    assert_eq!(at(START_MS + HOUR), None);
    assert_eq!(at(START_MS + HOUR + MINUTE).as_deref(), Some("3"));
    assert_eq!(at(START_MS + 2 * HOUR), None);
    assert_eq!(at(now), None);
}

pub fn one_version_is_removed_for_good(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    let second = store.put(&key, "2", START_MS + HOUR);
    let third = store.put(&key, "3", START_MS + 2 * HOUR);
    let now = START_MS + 2 * HOUR;
    let mut remove = |version| {
        let key = key.clone();
        match store.ask(DataRequest::RemoveVersion { key, version }) {
            Ok(DataReply::Removed(entry)) => entry.map(|entry| entry.value),
            other => panic!("a removal was answered with {other:?}"),
        }
    };
    assert_eq!(remove(second), Some(b"2".to_vec()));
    assert_eq!(remove(second), None);
    assert_eq!(remove(third), Some(b"3".to_vec()));
    // With its latest version gone the key is absent, and no removal is listed.
    assert_eq!(store.get(&key).unwrap(), None);
    let left = store.versions(all_versions(&key, now));
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].version, left[0].deleted), (first, false));
    let stale = store.write_if(&key, Some(third), b"x".to_vec());
    assert_eq!(stale, Err(DataError::Conflict(None)));
    store.write_if(&key, None, b"4".to_vec()).unwrap();
    assert_eq!(store.get(&key).unwrap().unwrap().value, b"4");
}

pub fn versions_are_listed_both_ways_and_in_parts(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let written: Vec<Version> = (0..5)
        .map(|hour| store.put(&key, "1", START_MS + hour * HOUR))
        .collect();
    let now = START_MS + 5 * HOUR;
    let mut list = |ascending, from: Option<u64>, to: Option<u64>, after, limit| {
        let list = ListVersions {
            ascending,
            from_ms: from.map(|hour| START_MS + hour * HOUR),
            to_ms: to.map(|hour| START_MS + hour * HOUR),
            after,
            limit,
            ..all_versions(&key, now)
        };
        let found = store.versions(list).into_iter();
        let at = |found: VersionInfo| written.iter().position(|v| *v == found.version).unwrap();
        found.map(at).collect::<Vec<usize>>()
    };
    assert_eq!(list(true, None, None, None, 2), [0, 1]);
    assert_eq!(list(true, None, None, Some(written[1]), 2), [2, 3]);
    assert_eq!(list(true, None, None, Some(written[3]), 2), [4]);
    assert_eq!(list(false, None, None, None, 2), [4, 3]);
    assert_eq!(list(false, None, None, Some(written[3]), 9), [2, 1, 0]);
    // Both ends are in.
    assert_eq!(list(true, Some(1), Some(3), None, 9), [1, 2, 3]);
    assert_eq!(list(false, Some(4), None, None, 9), [4]);
    let other = all_versions(&self::key("b"), now);
    assert_eq!(store.versions(other), []);
}

pub fn keys_are_listed_by_scope_and_prefix(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let keys = [
        ("global", "b"),
        ("global", "a%1"),
        ("global", "a_1"),
        ("global", "B"),
        ("global", "\u{e9}"),
        ("other", "a_2"),
    ];
    for (scope, key) in keys {
        store.put(&DataKey::new(GameId(1), "coins", scope, key), "1", START_MS);
    }
    for elsewhere in [
        DataKey::new(GameId(2), "coins", "global", "z"),
        DataKey::new(GameId(1), "gems", "global", "z"),
        DataKey::new(GameId(1), "coins", "global", "z").ordered(),
    ] {
        let write = Write::ranked("1", 1, START_MS);
        store.write(&elsewhere, write).unwrap();
    }
    // In the order of their bytes, on every store.
    let all = store.keys(all_keys(Some("global")));
    assert_eq!(all, ["B", "a%1", "a_1", "b", "\u{e9}"]);
    let mut list = |scope: Option<&str>, prefix: &str, after: Option<&str>, limit| {
        store.keys(ListKeys {
            prefix: prefix.to_owned(),
            after: after.map(str::to_owned),
            limit,
            ..all_keys(scope)
        })
    };
    // A prefix is plain text.
    assert_eq!(list(Some("global"), "a_", None, 9), ["a_1"]);
    assert_eq!(list(Some("global"), "a%", None, 9), ["a%1"]);
    assert_eq!(list(Some("global"), "", Some("a%1"), 2), ["a_1", "b"]);
    assert_eq!(list(Some("nowhere"), "", None, 9), [""; 0]);
    let every = list(None, "", Some("global/b"), 9);
    assert_eq!(every, ["global/\u{e9}", "other/a_2"]);
    assert_eq!(list(None, "other/a", None, 9), ["other/a_2"]);
    // A removed key is listed unless it is asked not to be.
    store.remove(&key("b")).unwrap();
    assert_eq!(store.keys(all_keys(Some("global"))).len(), 5);
    let without = store.keys(ListKeys {
        exclude_deleted: true,
        ..all_keys(Some("global"))
    });
    assert_eq!(without, ["B", "a%1", "a_1", "\u{e9}"]);
}

pub fn stores_are_listed_with_their_times(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let at = |store: &str, scope: &str, key: &str| DataKey::new(GameId(1), store, scope, key);
    store.put(&at("coins", "global", "a"), "1", START_MS + 1);
    store.put(&at("coins", "other", "b"), "1", START_MS);
    store.put(&at("coins", "global", "a"), "2", START_MS + 5);
    store.put(&at("Coins", "global", "a"), "1", START_MS);
    store.put(&at("gems", "global", "a"), "1", START_MS);
    store
        .write(&ranked("a"), Write::ranked("1", 1, START_MS))
        .unwrap();
    store.put(
        &DataKey::new(GameId(2), "theirs", "global", "a"),
        "1",
        START_MS,
    );
    let all = store.stores(all_stores());
    let names: Vec<&str> = all.iter().map(|store| store.name.as_str()).collect();
    assert_eq!(names, ["Coins", "coins", "gems"]);
    assert_eq!(
        (all[1].created_ms, all[1].updated_ms),
        (START_MS, START_MS + 5)
    );
    let mut list = |prefix: &str, after: Option<&str>, limit| {
        let list = ListStores {
            prefix: prefix.to_owned(),
            after: after.map(str::to_owned),
            limit,
            ..all_stores()
        };
        let found = store.stores(list).into_iter();
        found.map(|store| store.name).collect::<Vec<String>>()
    };
    assert_eq!(list("", None, 2), ["Coins", "coins"]);
    assert_eq!(list("", Some("coins"), 2), ["gems"]);
    assert_eq!(list("co", None, 9), ["coins"]);
}

pub fn an_ordered_store_sorts_its_keys(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let ranks = [("a", 5), ("b", -3), ("c", 5), ("d", i64::MAX), ("e", 0)];
    for (key, rank) in ranks {
        let write = Write::ranked(rank.to_string(), rank, START_MS);
        store.write(&ranked(key), write).unwrap();
    }
    // Others that must not be in the list.
    let elsewhere = DataKey::new(GameId(1), "best", "other", "z").ordered();
    store
        .write(&elsewhere, Write::ranked("1", 1, START_MS))
        .unwrap();
    store.put(
        &DataKey::new(GameId(1), "best", "global", "z"),
        "1",
        START_MS,
    );
    let mut list = |ascending, min, max, after: Option<(i64, &str)>, limit| {
        let list = Sorted {
            ascending,
            min,
            max,
            after: after.map(|(rank, key)| (rank, key.to_owned())),
            limit,
            ..all_sorted()
        };
        let found = store.sorted(list);
        assert!(found
            .iter()
            .all(|(key, rank)| ranks.iter().any(|(k, r)| k == key && r == rank)));
        let keys = found.into_iter().map(|(key, _)| key);
        keys.collect::<Vec<String>>().concat()
    };
    assert_eq!(list(true, None, None, None, 9), "beacd");
    assert_eq!(list(false, None, None, None, 9), "dcaeb");
    assert_eq!(list(true, Some(0), Some(5), None, 9), "eac");
    assert_eq!(list(true, None, None, Some((5, "a")), 9), "cd");
    assert_eq!(list(false, None, None, Some((5, "c")), 2), "ae");
    assert_eq!(list(false, None, None, None, 1), "d");
}

pub fn an_ordered_store_keeps_no_older_version(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let first = store
        .write(&ranked("a"), Write::ranked("1", 1, START_MS))
        .unwrap();
    let later = START_MS + 5 * HOUR;
    store
        .write(&ranked("a"), Write::ranked("2", 2, later))
        .unwrap();
    assert_eq!(store.version(&ranked("a"), first, later), None);
    assert_eq!(store.versions(all_versions(&ranked("a"), later)).len(), 1);
    assert_eq!(store.sorted(all_sorted()), [("a".to_owned(), 2)]);
    let removed = store.remove_at(&ranked("a"), later).unwrap().unwrap();
    assert_eq!(removed.value, b"2");
    assert_eq!(store.get(&ranked("a")).unwrap(), None);
    assert_eq!(store.versions(all_versions(&ranked("a"), later)), []);
    assert_eq!(store.sorted(all_sorted()), []);
}
