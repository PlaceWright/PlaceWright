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

/// Names one request made of one store, so its reply can be told from the others.
/// A store never gives the same id twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub u64);

/// One thing asked of a store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataRequest {
    /// Reads the value under a key. Answered with [`DataReply::Got`].
    Get(DataKey),
    /// Stores a value whatever was there. Answered with [`DataReply::Stored`].
    Set(DataKey, Vec<u8>),
    /// Removes a key whatever was there. Answered with [`DataReply::Removed`].
    Remove(DataKey),
    /// Stores a value, or removes the key if `value` is `None`, only if the key is
    /// still at the `expected` version; `None` expects the key to be absent. The
    /// check and the write are one step. Answered with [`DataReply::Written`], or
    /// with [`DataError::Conflict`] and nothing changed.
    WriteIf {
        key: DataKey,
        expected: Option<Version>,
        value: Option<Vec<u8>>,
    },
}

/// What a request that happened found or did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataReply {
    /// The value under the key, if there is one.
    Got(Option<Entry>),
    /// The version the value was stored with.
    Stored(Version),
    /// What the key held before it was removed.
    Removed(Option<Entry>),
    /// The version a checked write stored, which is `None` after a removal.
    Written(Option<Version>),
}

/// How a request ended.
pub type DataResult = Result<DataReply, DataError>;

/// A keyed store of bytes. Nothing here waits: a request is handed over and its
/// reply is collected later, as a message is sent and received on a connection.
///
/// One store carries out its requests in the order they were made, and hands back
/// their replies in that order. Every request gets exactly one reply.
pub trait DataStore {
    /// Asks for something. Returns at once, and before the request has been
    /// carried out: its reply comes from a later [`poll`](DataStore::poll), under
    /// the id returned here.
    fn request(&mut self, request: DataRequest) -> RequestId;

    /// The replies that have arrived since the last call, oldest first. Returns at
    /// once, with nothing if none has.
    fn poll(&mut self) -> Vec<(RequestId, DataResult)>;
}

/// One read-modify-write of a key, which is what `UpdateAsync` needs: read the key,
/// have a function make its new value, and store that if nobody wrote the key in
/// between; if somebody did, make the new value again from what is there now.
///
/// It never waits. [`start`](Update::start) asks for the read. Whoever polls the
/// store hands the reply to the request [`waiting`](Update::waiting) names to
/// [`step`](Update::step), until that returns the outcome.
#[derive(Debug)]
pub struct Update {
    key: DataKey,
    waiting: RequestId,
    /// The value of the checked write that is waited on; `None` while the first
    /// read is.
    writing: Option<Vec<u8>>,
}

impl Update {
    /// Starts an update of a key by asking the store for what it holds.
    pub fn start<S: DataStore + ?Sized>(store: &mut S, key: DataKey) -> Update {
        let waiting = store.request(DataRequest::Get(key.clone()));
        Update {
            key,
            waiting,
            writing: None,
        }
    }

    /// The request whose reply the update needs next.
    pub fn waiting(&self) -> RequestId {
        self.waiting
    }

    /// Takes the reply to the request the update waits on. Returns `None` if the
    /// update made another request and waits on that one now, or how the update
    /// ended: with what the key holds afterwards, or with the store's error.
    ///
    /// `change` is called with the key's value, once for the read and once more
    /// for each write that lost to someone else's. If it returns `None` nothing is
    /// written and the update ends.
    pub fn step<S: DataStore + ?Sized>(
        &mut self,
        store: &mut S,
        reply: DataResult,
        change: &mut Change<'_>,
    ) -> Option<Result<Option<Entry>, DataError>> {
        let current = match (reply, self.writing.take()) {
            (Ok(DataReply::Got(current)), None) => current,
            (Ok(DataReply::Written(version)), Some(value)) => {
                return Some(Ok(version.map(|version| Entry { value, version })));
            }
            // The conflict holds what is there now, so there is no need to read.
            (Err(DataError::Conflict(current)), Some(_)) => current,
            (Err(error), _) => return Some(Err(error)),
            (Ok(other), _) => {
                return Some(Err(DataError::Failed(format!(
                    "the update was handed a reply it did not wait on: {other:?}"
                ))));
            }
        };
        let Some(value) = change(current.as_ref().map(|entry| entry.value.as_slice())) else {
            return Some(Ok(current));
        };
        self.waiting = store.request(DataRequest::WriteIf {
            key: self.key.clone(),
            expected: current.map(|entry| entry.version),
            value: Some(value.clone()),
        });
        self.writing = Some(value);
        None
    }
}

/// A store that lives in memory and is gone when it is dropped. A request is
/// carried out by the next [`poll`](DataStore::poll), never as it is made, so code
/// written against this store cannot come to need an answer at once.
#[derive(Debug, Default)]
pub struct MemoryDataStore {
    entries: HashMap<DataKey, Entry>,
    /// The last version given out, to any key.
    last_version: u64,
    /// The last request id given out.
    last_request: u64,
    /// The requests no poll has carried out yet, oldest first.
    queued: Vec<(RequestId, DataRequest)>,
}

impl MemoryDataStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn store(&mut self, key: DataKey, value: Vec<u8>) -> Version {
        self.last_version += 1;
        let version = Version(self.last_version);
        self.entries.insert(key, Entry { value, version });
        version
    }

    fn carry_out(&mut self, request: DataRequest) -> DataResult {
        match request {
            DataRequest::Get(key) => Ok(DataReply::Got(self.entries.get(&key).cloned())),
            DataRequest::Set(key, value) => Ok(DataReply::Stored(self.store(key, value))),
            DataRequest::Remove(key) => Ok(DataReply::Removed(self.entries.remove(&key))),
            DataRequest::WriteIf {
                key,
                expected,
                value,
            } => {
                let current = self.entries.get(&key);
                if current.map(|entry| entry.version) != expected {
                    return Err(DataError::Conflict(current.cloned()));
                }
                Ok(DataReply::Written(match value {
                    Some(value) => Some(self.store(key, value)),
                    None => {
                        self.entries.remove(&key);
                        None
                    }
                }))
            }
        }
    }
}

impl DataStore for MemoryDataStore {
    fn request(&mut self, request: DataRequest) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.queued.push((id, request));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        std::mem::take(&mut self.queued)
            .into_iter()
            .map(|(id, request)| (id, self.carry_out(request)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{DataRequest, DataStore, MemoryDataStore};
    use crate::conformance::key;

    crate::data_store_conformance!(MemoryDataStore::new());

    #[test]
    fn a_request_is_not_carried_out_as_it_is_made() {
        let mut store = MemoryDataStore::new();
        store.request(DataRequest::Set(key(1), b"5".to_vec()));
        assert!(store.entries.is_empty());
        assert_eq!(store.poll().len(), 1);
        assert_eq!(store.entries.len(), 1);
    }
}
