//! The data store: everything that must outlive a game server.

use std::collections::HashMap;
use std::fmt;

use crate::GameId;

/// What a value is kept under. The game id is part of every key, so one game can
/// never read or write another's values.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DataKey {
    pub game: GameId,
    /// The store's name, as given to `DataStoreService:GetDataStore`.
    pub store: String,
    /// The store's scope, its second argument.
    pub scope: String,
    pub key: String,
}

impl DataKey {
    pub fn new(
        game: GameId,
        store: impl Into<String>,
        scope: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        DataKey {
            game,
            store: store.into(),
            scope: scope.into(),
            key: key.into(),
        }
    }
}

/// Which write of a key a value is. Every write gives a key a version it has never
/// had before, even after the key was removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Version(pub u64);

/// A stored value and the write that put it there. The store does not read the
/// bytes: whoever stores a value chooses its encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub value: Vec<u8>,
    pub version: Version,
}

/// A read or write did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DataError {
    /// The key was written since the version the caller named. Holds what is there
    /// now.
    Conflict(Option<Entry>),
    /// The store could not answer.
    Failed(String),
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataError::Conflict(_) => f.write_str("the key was written by someone else"),
            DataError::Failed(why) => write!(f, "the data store failed: {why}"),
        }
    }
}

impl std::error::Error for DataError {}

/// Makes a key's new value from its old one; `None` leaves the key as it is.
pub type Change<'a> = dyn FnMut(Option<&[u8]>) -> Option<Vec<u8>> + 'a;

/// A keyed store of bytes.
pub trait DataStore {
    /// The value under a key, if there is one.
    fn get(&self, key: &DataKey) -> Result<Option<Entry>, DataError>;

    /// Stores a value whatever was there. Returns the new version.
    fn set(&mut self, key: &DataKey, value: Vec<u8>) -> Result<Version, DataError>;

    /// Removes a key whatever was there. Returns what was.
    fn remove(&mut self, key: &DataKey) -> Result<Option<Entry>, DataError>;

    /// Stores a value, or removes the key if `value` is `None`, only if the key is
    /// still at the `expected` version; `None` expects the key to be absent. The
    /// check and the write are one step. Returns the new version, which is `None`
    /// after a removal, or [`DataError::Conflict`] with nothing changed.
    fn write_if(
        &mut self,
        key: &DataKey,
        expected: Option<Version>,
        value: Option<Vec<u8>>,
    ) -> Result<Option<Version>, DataError>;

    /// Reads a key, has `change` make its new value, and stores that if nobody wrote
    /// the key in between; otherwise starts again, so `change` may run many times.
    /// If `change` returns `None` nothing is written. Returns what the key holds
    /// afterwards. This is what `UpdateAsync` needs.
    fn update(
        &mut self,
        key: &DataKey,
        change: &mut Change<'_>,
    ) -> Result<Option<Entry>, DataError> {
        loop {
            let old = self.get(key)?;
            let Some(value) = change(old.as_ref().map(|entry| entry.value.as_slice())) else {
                return Ok(old);
            };
            let expected = old.map(|entry| entry.version);
            match self.write_if(key, expected, Some(value.clone())) {
                Ok(version) => {
                    return Ok(version.map(|version| Entry { value, version }));
                }
                Err(DataError::Conflict(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

/// A store that lives in memory and is gone when it is dropped.
#[derive(Debug, Default)]
pub struct MemoryDataStore {
    entries: HashMap<DataKey, Entry>,
    /// The last version given out, to any key.
    last_version: u64,
}

impl MemoryDataStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_version(&mut self) -> Version {
        self.last_version += 1;
        Version(self.last_version)
    }
}

impl DataStore for MemoryDataStore {
    fn get(&self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        Ok(self.entries.get(key).cloned())
    }

    fn set(&mut self, key: &DataKey, value: Vec<u8>) -> Result<Version, DataError> {
        let version = self.next_version();
        self.entries.insert(key.clone(), Entry { value, version });
        Ok(version)
    }

    fn remove(&mut self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        Ok(self.entries.remove(key))
    }

    fn write_if(
        &mut self,
        key: &DataKey,
        expected: Option<Version>,
        value: Option<Vec<u8>>,
    ) -> Result<Option<Version>, DataError> {
        let current = self.entries.get(key);
        if current.map(|entry| entry.version) != expected {
            return Err(DataError::Conflict(current.cloned()));
        }
        match value {
            Some(value) => self.set(key, value).map(Some),
            None => {
                self.entries.remove(key);
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(game: u64) -> DataKey {
        DataKey::new(GameId(game), "coins", "global", "user_1")
    }

    #[test]
    fn a_value_is_read_back_and_removed() {
        let mut store = MemoryDataStore::new();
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

    #[test]
    fn one_game_does_not_see_anothers_value() {
        let mut store = MemoryDataStore::new();
        store.set(&key(1), b"mine".to_vec()).unwrap();
        assert_eq!(store.get(&key(2)).unwrap(), None);
        store.set(&key(2), b"theirs".to_vec()).unwrap();
        assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"mine");
        store.remove(&key(2)).unwrap();
        assert_eq!(store.get(&key(1)).unwrap().unwrap().value, b"mine");
    }

    #[test]
    fn a_checked_write_needs_the_version_that_is_there() {
        let mut store = MemoryDataStore::new();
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
    }

    #[test]
    fn a_version_is_not_given_again_after_a_removal() {
        let mut store = MemoryDataStore::new();
        let old = store.set(&key(1), b"old".to_vec()).unwrap();
        store.remove(&key(1)).unwrap();
        store.set(&key(1), b"new".to_vec()).unwrap();
        let stale = store.write_if(&key(1), Some(old), Some(b"x".to_vec()));
        assert!(matches!(stale, Err(DataError::Conflict(Some(_)))));
    }

    #[test]
    fn update_changes_the_value_or_leaves_it() {
        let mut store = MemoryDataStore::new();
        let mut add_one = |old: Option<&[u8]>| Some(vec![old.map_or(0, |old| old[0]) + 1]);
        store.update(&key(1), &mut add_one).unwrap();
        let entry = store.update(&key(1), &mut add_one).unwrap().unwrap();
        assert_eq!(entry.value, [2]);
        assert_eq!(store.get(&key(1)).unwrap(), Some(entry.clone()));
        // Returning nothing writes nothing.
        let kept = store.update(&key(1), &mut |_| None).unwrap();
        assert_eq!(kept, Some(entry));
    }

    /// A store in which someone else writes the key once, between a read and the
    /// write that follows it.
    struct Raced {
        inner: MemoryDataStore,
        race: bool,
    }

    impl DataStore for Raced {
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

    #[test]
    fn update_starts_again_when_the_key_was_written_meanwhile() {
        let mut store = Raced {
            inner: MemoryDataStore::new(),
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
    }
}
