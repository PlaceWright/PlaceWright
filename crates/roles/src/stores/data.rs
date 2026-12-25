//! The data store: everything that must outlive a game server.

use std::fmt;

use crate::GameId;

/// How long a version that is no longer the latest can still be read, and how long a
/// removed key is still listed: 30 days, in milliseconds.
pub const KEPT_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// An hour in milliseconds. Of the writes of one clock hour, only the last is kept.
const HOUR_MS: u64 = 60 * 60 * 1000;

/// What a value is kept under. The game id is part of every key, so one game can
/// never read or write another's values.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DataKey {
    pub game: GameId,
    /// Whether the store is an ordered one, which holds whole numbers it can sort by.
    /// An ordered store and another of the same name share nothing.
    pub ordered: bool,
    /// The store's name, as given to `DataStoreService:GetDataStore`.
    pub store: String,
    /// The store's scope, its second argument.
    pub scope: String,
    pub key: String,
}

impl DataKey {
    /// A key of a store that is not an ordered one.
    pub fn new(
        game: GameId,
        store: impl Into<String>,
        scope: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        DataKey {
            game,
            ordered: false,
            store: store.into(),
            scope: scope.into(),
            key: key.into(),
        }
    }

    /// The same key of the ordered store of the same name.
    pub fn ordered(mut self) -> Self {
        self.ordered = true;
        self
    }
}

/// Which write of a key a value is. Every write gives a key a version it has never
/// had before, even after the key was removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Version(pub u64);

/// What is kept beside a value. The times are in milliseconds since the Unix epoch, as
/// whoever wrote gave them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    /// The players the value is about.
    pub user_ids: Vec<i64>,
    /// The game's own notes on the value, whose bytes the store does not read.
    pub metadata: Option<Vec<u8>>,
    /// When the key was first written, or first written again after it was removed.
    pub created_ms: u64,
    /// When this version was written.
    pub updated_ms: u64,
}

/// A stored value and the write that put it there. The store does not read the
/// bytes: whoever stores a value chooses its encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub value: Vec<u8>,
    pub version: Version,
    pub info: Info,
}

/// A value to store and what to keep beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Write {
    pub value: Vec<u8>,
    pub user_ids: Vec<i64>,
    pub metadata: Option<Vec<u8>>,
    /// What an ordered store sorts the key by. Nothing for any other store.
    pub rank: Option<i64>,
    /// The writer's clock, in milliseconds since the Unix epoch.
    pub now_ms: u64,
}

impl Write {
    /// A write of a value alone.
    pub fn new(value: impl Into<Vec<u8>>, now_ms: u64) -> Self {
        Write {
            value: value.into(),
            now_ms,
            ..Write::default()
        }
    }

    /// A write to an ordered store.
    pub fn ranked(value: impl Into<Vec<u8>>, rank: i64, now_ms: u64) -> Self {
        Write {
            rank: Some(rank),
            ..Write::new(value, now_ms)
        }
    }
}

/// When a version written at `old_ms` stops being readable once a write at `now_ms`
/// takes its place, or `None` if it is gone at once. An ordered store keeps no old
/// version, and the rest keep the last of each clock hour. A removal, and a write to
/// a removed key, always keep what was there.
pub fn kept_until(ordered: bool, removal: bool, old_ms: u64, now_ms: u64) -> Option<u64> {
    let same_hour = old_ms / HOUR_MS == now_ms / HOUR_MS;
    (!ordered && (removal || !same_hour)).then(|| now_ms.saturating_add(KEPT_MS))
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

/// Makes a key's new value from what it holds; `None` leaves the key as it is.
pub type Change<'a> = dyn FnMut(Option<&Entry>) -> Option<Write> + 'a;

/// Names one request made of one store, so its reply can be told from the others.
/// A store never gives the same id twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub u64);

/// One thing asked of a store.
///
/// A standard store keeps the versions a key had: a write puts a new one in front of
/// the last, by the rule of [`kept_until`], and a removal puts a mark there that says
/// the key is gone. An ordered store keeps only what is there now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataRequest {
    /// Reads the value under a key. Answered with [`DataReply::Got`].
    Get(DataKey),
    /// Stores a value whatever was there. Answered with [`DataReply::Stored`].
    Set(DataKey, Write),
    /// Removes a key whatever was there. Answered with [`DataReply::Removed`].
    Remove { key: DataKey, now_ms: u64 },
    /// Stores a value only if the key is still at the `expected` version; `None`
    /// expects the key to be absent. The check and the write are one step. Answered
    /// with [`DataReply::Stored`], or with [`DataError::Conflict`] and nothing
    /// changed.
    WriteIf {
        key: DataKey,
        expected: Option<Version>,
        write: Write,
    },
    /// Reads one version of a key. Answered with [`DataReply::Got`], which holds
    /// nothing if there is no such version or it is a removal.
    GetVersion {
        key: DataKey,
        version: Version,
        now_ms: u64,
    },
    /// Reads the version that was the latest at a time. Answered as `GetVersion` is;
    /// with nothing too if the version of that time is no longer kept.
    GetVersionAt {
        key: DataKey,
        at_ms: u64,
        now_ms: u64,
    },
    /// Removes one version of a key for good, and says nothing if there was none. A
    /// key whose latest version is removed is absent. Answered with
    /// [`DataReply::Removed`], which holds nothing for a removal.
    RemoveVersion { key: DataKey, version: Version },
    /// Lists the versions of a key. Answered with [`DataReply::Versions`].
    ListVersions(ListVersions),
    /// Lists the keys of a standard store. Answered with [`DataReply::Keys`].
    ListKeys(ListKeys),
    /// Lists a game's standard stores. Answered with [`DataReply::Stores`].
    ListStores(ListStores),
    /// Lists an ordered store's keys by rank. Answered with [`DataReply::Sorted`].
    Sorted(Sorted),
}

/// Which versions of a key to list: those written from `from_ms` to `to_ms`, in the
/// order they were written or the other way round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListVersions {
    pub key: DataKey,
    pub ascending: bool,
    pub from_ms: Option<u64>,
    pub to_ms: Option<u64>,
    /// Only what follows this version, in the order asked for.
    pub after: Option<Version>,
    pub limit: u32,
    pub now_ms: u64,
}

/// Which keys of a store to list, in the order of their bytes.
///
/// Each key is given by its path: the key itself, or `scope/key` when the list is of
/// every scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListKeys {
    pub game: GameId,
    pub store: String,
    /// The scope to list, or `None` for every one.
    pub scope: Option<String>,
    /// How the path starts.
    pub prefix: String,
    /// Only paths that follow this one.
    pub after: Option<String>,
    pub limit: u32,
    /// Leaves out the keys that were removed and are still kept.
    pub exclude_deleted: bool,
    pub now_ms: u64,
}

/// Which of a game's stores to list, in the order of their names' bytes. A store is
/// there as long as it holds a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListStores {
    pub game: GameId,
    pub prefix: String,
    /// Only names that follow this one.
    pub after: Option<String>,
    pub limit: u32,
    pub now_ms: u64,
}

/// Which keys of an ordered store to list, by rank and then by the key's bytes; the
/// other way round if not `ascending`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sorted {
    pub game: GameId,
    pub store: String,
    pub scope: String,
    pub ascending: bool,
    /// The least and the greatest rank to list.
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// Only what follows this key at this rank, in the order asked for.
    pub after: Option<(i64, String)>,
    pub limit: u32,
}

/// One version of a key, as a list gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionInfo {
    pub version: Version,
    pub created_ms: u64,
    /// Whether it is a removal, which has no value.
    pub deleted: bool,
}

/// One of a game's stores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreInfo {
    pub name: String,
    /// When the oldest of its keys was first written.
    pub created_ms: u64,
    /// When a key of it was last written.
    pub updated_ms: u64,
}

/// What a request that happened found or did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataReply {
    /// The value under the key, if there is one.
    Got(Option<Entry>),
    /// The version the value was stored with, and what is kept beside it.
    Stored(Version, Info),
    /// What the key held before it was removed.
    Removed(Option<Entry>),
    Versions(Vec<VersionInfo>),
    /// The paths of the keys found: see [`ListKeys`].
    Keys(Vec<String>),
    Stores(Vec<StoreInfo>),
    Sorted(Vec<(String, i64)>),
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
    writing: Option<Write>,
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
            (Ok(DataReply::Stored(version, info)), Some(write)) => {
                return Some(Ok(Some(Entry {
                    value: write.value,
                    version,
                    info,
                })));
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
        let Some(write) = change(current.as_ref()) else {
            return Some(Ok(current));
        };
        self.waiting = store.request(DataRequest::WriteIf {
            key: self.key.clone(),
            expected: current.map(|entry| entry.version),
            write: write.clone(),
        });
        self.writing = Some(write);
        None
    }
}
