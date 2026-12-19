//! The memory store: what `MemoryStoreService` stands on. Quick, short-lived data
//! shared by every game server of a game, each value removed when it expires.
//!
//! Only the hash map is here: a key's value read, set with an expiry, removed, and
//! written only if it is still at the version read, which is what `UpdateAsync`
//! needs. Sorted maps, queues and listing a map's keys are not built yet.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::{DataError, DataReply, DataResult, Entry, GameId, RequestId, Version};

/// The longest a value may live, Roblox's 45 days.
pub const MAX_EXPIRY: Duration = Duration::from_secs(45 * 24 * 60 * 60);

/// What a value is kept under: the game, the hash map's name as given to
/// `GetHashMap`, and the key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MemoryKey {
    pub game: GameId,
    pub map: String,
    pub key: String,
}

impl MemoryKey {
    pub fn new(game: GameId, map: impl Into<String>, key: impl Into<String>) -> Self {
        MemoryKey {
            game,
            map: map.into(),
            key: key.into(),
        }
    }
}

/// One thing asked of a memory store. Each is answered as the data store's
/// request of the same name is, with a [`DataReply`] or a [`DataError`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemoryRequest {
    /// Reads a key: [`DataReply::Got`].
    Get(MemoryKey),
    /// Stores a value whatever was there, until it expires: [`DataReply::Stored`].
    Set {
        key: MemoryKey,
        value: Vec<u8>,
        expires: Duration,
    },
    /// Removes a key: [`DataReply::Removed`].
    Remove(MemoryKey),
    /// Stores a value with its expiry, or removes the key if `value` is `None`, only
    /// if the key is still at `expected`; `None` expects it absent or expired.
    /// [`DataReply::Written`], or [`DataError::Conflict`] holding what is there.
    WriteIf {
        key: MemoryKey,
        expected: Option<Version>,
        value: Option<(Vec<u8>, Duration)>,
    },
}

/// A hash map of bytes shared by a game's servers, whose values expire. It is
/// asked and polled as a [`DataStore`](crate::DataStore) is, with the same rules:
/// replies in the order asked, exactly one each, every write a version never given
/// before. An expiry of zero or past [`MAX_EXPIRY`] is a [`DataError::Failed`].
pub trait MemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId;
    fn poll(&mut self) -> Vec<(RequestId, DataResult)>;
}

/// Refuses an expiry Roblox would refuse.
pub fn check_expiry(expires: Duration) -> Result<(), DataError> {
    if expires.is_zero() || expires > MAX_EXPIRY {
        return Err(DataError::Failed(format!(
            "an expiry is more than 0 and at most 45 days, not {} seconds",
            expires.as_secs_f64()
        )));
    }
    Ok(())
}

/// Milliseconds on some clock that only goes forward.
pub type MemoryClock = Box<dyn Fn() -> u64 + Send>;

struct Shared {
    clock: MemoryClock,
    /// Each value, its version and when it expires on the clock.
    entries: HashMap<MemoryKey, (Entry, u64)>,
    last_version: u64,
}

impl Shared {
    fn current(&mut self, key: &MemoryKey) -> Option<Entry> {
        let now = (self.clock)();
        match self.entries.get(key) {
            Some((_, expires)) if *expires <= now => {
                self.entries.remove(key);
                None
            }
            Some((entry, _)) => Some(entry.clone()),
            None => None,
        }
    }

    fn store(&mut self, key: MemoryKey, value: Vec<u8>, expires: Duration) -> Version {
        self.last_version += 1;
        let version = Version(self.last_version);
        let at = (self.clock)().saturating_add(expires.as_millis() as u64);
        self.entries.insert(key, (Entry { value, version }, at));
        version
    }

    fn carry_out(&mut self, request: MemoryRequest) -> DataResult {
        match request {
            MemoryRequest::Get(key) => Ok(DataReply::Got(self.current(&key))),
            MemoryRequest::Set {
                key,
                value,
                expires,
            } => {
                check_expiry(expires)?;
                Ok(DataReply::Stored(self.store(key, value, expires)))
            }
            MemoryRequest::Remove(key) => {
                let old = self.current(&key);
                self.entries.remove(&key);
                Ok(DataReply::Removed(old))
            }
            MemoryRequest::WriteIf {
                key,
                expected,
                value,
            } => {
                if let Some((_, expires)) = &value {
                    check_expiry(*expires)?;
                }
                let current = self.current(&key);
                if current.as_ref().map(|entry| entry.version) != expected {
                    return Err(DataError::Conflict(current));
                }
                Ok(DataReply::Written(match value {
                    Some((value, expires)) => Some(self.store(key, value, expires)),
                    None => {
                        self.entries.remove(&key);
                        None
                    }
                }))
            }
        }
    }
}

/// A memory store shared by the game servers of one process, on a clock it is
/// given. Each server gets a handle from [`connect`](InProcessMemoryHub::connect).
/// It may be shared between threads.
#[derive(Clone)]
pub struct InProcessMemoryHub {
    shared: Arc<Mutex<Shared>>,
}

impl InProcessMemoryHub {
    pub fn new(clock: MemoryClock) -> Self {
        InProcessMemoryHub {
            shared: Arc::new(Mutex::new(Shared {
                clock,
                entries: HashMap::new(),
                last_version: 0,
            })),
        }
    }

    pub fn connect(&self) -> InProcessMemoryStore {
        InProcessMemoryStore {
            shared: self.shared.clone(),
            last_request: 0,
            queued: Vec::new(),
        }
    }
}

/// One handle on an [`InProcessMemoryHub`]. A request is carried out by the next
/// poll, never as it is made.
pub struct InProcessMemoryStore {
    shared: Arc<Mutex<Shared>>,
    last_request: u64,
    queued: Vec<(RequestId, MemoryRequest)>,
}

impl MemoryStore for InProcessMemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.queued.push((id, request));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut self.queued)
            .into_iter()
            .map(|(id, request)| (id, shared.carry_out(request)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::InProcessMemoryHub;

    #[expect(
        clippy::disallowed_types,
        reason = "the test's clock is the real one, for the expiry check"
    )]
    fn hub() -> InProcessMemoryHub {
        let start = std::time::Instant::now();
        InProcessMemoryHub::new(Box::new(move || start.elapsed().as_millis() as u64))
    }

    crate::memory_store_conformance!(hub(), |hub: &InProcessMemoryHub| hub.connect());
}
