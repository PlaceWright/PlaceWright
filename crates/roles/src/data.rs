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
    use super::MemoryDataStore;

    crate::data_store_conformance!(MemoryDataStore::new());
}
