//! The checks every [`DataStore`] must pass, shared by each implementation's tests.
//!
//! Each check takes a fresh, empty store and panics if the store gets something
//! wrong. [`data_store_conformance!`](crate::data_store_conformance) makes one test
//! of each. Built for this crate's tests and, with the `conformance` feature, for
//! the tests of a crate that implements the store.

use crate::{DataError, DataKey, DataStore, Entry, GameId, Version};

/// A key of one game; the store, scope and key are the same for every game.
pub fn key(game: u64) -> DataKey {
    DataKey::new(GameId(game), "coins", "global", "user_1")
}

pub fn a_value_is_read_back_and_removed(mut store: impl DataStore) {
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

pub fn every_part_of_the_key_counts(mut store: impl DataStore) {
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

pub fn one_game_does_not_see_anothers_value(mut store: impl DataStore) {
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

pub fn a_checked_write_needs_the_version_that_is_there(mut store: impl DataStore) {
    // An absent key is expected with `None`.
    let first = store.write_if(&key(1), None, Some(b"1".to_vec())).unwrap();
    let stale = store.write_if(&key(1), None, Some(b"x".to_vec()));
    assert!(matches!(stale, Err(DataError::Conflict(Some(entry))) if entry.value == b"1"));
    let second = store.write_if(&key(1), first, Some(b"2".to_vec())).unwrap();
    assert!(second > first);
    let stale = store.write_if(&key(1), first, Some(b"x".to_vec()));
    assert!(matches!(stale, Err(DataError::Conflict(Some(entry))) if entry.value == b"2"));
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"2");
    assert_eq!(store.write_if(&key(1), second, None).unwrap(), None);
    assert_eq!(store.get(&key(1)).unwrap(), None);
    // Expecting a version of a key that is absent fails, holding nothing.
    let stale = store.write_if(&key(1), second, Some(b"x".to_vec()));
    assert_eq!(stale, Err(DataError::Conflict(None)));
}

pub fn a_version_is_not_given_again_after_a_removal(mut store: impl DataStore) {
    let old = store.set(&key(1), b"old".to_vec()).unwrap();
    store.remove(&key(1)).unwrap();
    let new = store.set(&key(1), b"new".to_vec()).unwrap();
    assert_ne!(new, old);
    let stale = store.write_if(&key(1), Some(old), Some(b"x".to_vec()));
    assert!(matches!(stale, Err(DataError::Conflict(Some(_)))));
}

pub fn update_changes_the_value_or_leaves_it(mut store: impl DataStore) {
    let mut add_one = |old: Option<&[u8]>| Some(vec![old.map_or(0, |old| old[0]) + 1]);
    store.update(&key(1), &mut add_one).unwrap();
    let entry = store.update(&key(1), &mut add_one).unwrap().unwrap();
    assert_eq!(entry.value, [2]);
    assert_eq!(store.get(&key(1)).unwrap(), Some(entry.clone()));
    // Returning nothing writes nothing.
    let kept = store.update(&key(1), &mut |_| None).unwrap();
    assert_eq!(kept, Some(entry));
}

pub fn update_starts_again_when_the_key_was_written_meanwhile(store: impl DataStore) {
    let mut store = Raced {
        inner: store,
        race: true,
    };
    let mut runs = 0;
    let entry = store
        .update(&key(1), &mut |old| {
            runs += 1;
            Some(vec![old.map_or(0, |old| old[0]) + 1])
        })
        .unwrap()
        .unwrap();
    assert_eq!((runs, entry.value), (2, vec![11]));
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, [11]);
}

/// A store in which someone else writes the key once, between a read and the write
/// that follows it.
struct Raced<S> {
    inner: S,
    race: bool,
}

impl<S: DataStore> DataStore for Raced<S> {
    fn get(&self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        self.inner.get(key)
    }
    fn set(&mut self, key: &DataKey, value: Vec<u8>) -> Result<Version, DataError> {
        self.inner.set(key, value)
    }
    fn remove(&mut self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        self.inner.remove(key)
    }
    fn write_if(
        &mut self,
        key: &DataKey,
        expected: Option<Version>,
        value: Option<Vec<u8>>,
    ) -> Result<Option<Version>, DataError> {
        if std::mem::take(&mut self.race) {
            self.inner.set(key, vec![10])?;
        }
        self.inner.write_if(key, expected, value)
    }
}

/// Makes one test of each conformance check, each given a store from `$new`, an
/// expression that makes a fresh, empty store.
#[macro_export]
macro_rules! data_store_conformance {
    ($new:expr) => {
        $crate::data_store_conformance!(@tests $new;
            a_value_is_read_back_and_removed,
            every_part_of_the_key_counts,
            one_game_does_not_see_anothers_value,
            a_checked_write_needs_the_version_that_is_there,
            a_version_is_not_given_again_after_a_removal,
            update_changes_the_value_or_leaves_it,
            update_starts_again_when_the_key_was_written_meanwhile,
        );
    };
    (@tests $new:expr; $($check:ident,)*) => {
        $(
            #[test]
            fn $check() {
                $crate::conformance::$check($new);
            }
        )*
    };
}
