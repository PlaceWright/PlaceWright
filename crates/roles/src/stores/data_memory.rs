//! The data store that lives in memory.

use std::collections::BTreeMap;

use super::data::{
    kept_until, DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry, Info,
    ListKeys, ListStores, ListVersions, RequestId, Sorted, StoreInfo, Version, VersionInfo, Write,
    KEPT_MS,
};
use crate::GameId;

/// One write or removal of a key.
#[derive(Clone, Debug)]
struct Kept {
    version: Version,
    /// Nothing for a removal.
    value: Option<Vec<u8>>,
    info: Info,
    rank: Option<i64>,
    /// When a later version took its place, for one that was the latest once.
    replaced_ms: Option<u64>,
}

impl Kept {
    fn entry(&self) -> Option<Entry> {
        Some(Entry {
            value: self.value.clone()?,
            version: self.version,
            info: self.info.clone(),
        })
    }

    /// Whether it can still be read: a version that was replaced and a removal go in
    /// the end.
    fn readable(&self, now_ms: u64) -> bool {
        let gone_ms = match self.replaced_ms {
            None if self.value.is_none() => self.info.updated_ms,
            None => return true,
            Some(replaced) => replaced,
        };
        gone_ms.saturating_add(KEPT_MS) > now_ms
    }
}

/// What is kept under a key.
#[derive(Debug, Default)]
struct Record {
    latest: Option<Kept>,
    /// The versions before the latest, oldest first.
    older: Vec<Kept>,
}

impl Record {
    fn versions(&self) -> impl DoubleEndedIterator<Item = &Kept> {
        self.older.iter().chain(&self.latest)
    }

    fn current(&self) -> Option<Entry> {
        self.latest.as_ref().and_then(Kept::entry)
    }
}

/// A store that lives in memory and is gone when it is dropped. A request is
/// carried out by the next [`poll`](DataStore::poll), never as it is made, so code
/// written against this store cannot come to need an answer at once.
#[derive(Debug, Default)]
pub struct MemoryDataStore {
    records: BTreeMap<DataKey, Record>,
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

    /// Puts a version in front of what a key held.
    fn put(&mut self, key: DataKey, value: Option<Vec<u8>>, write: Write) -> (Version, Info) {
        self.last_version += 1;
        let version = Version(self.last_version);
        let removal = value.is_none();
        let ordered = key.ordered;
        let now_ms = write.now_ms;
        let record = self.records.entry(key).or_default();
        let before = record.latest.take();
        let info = Info {
            user_ids: write.user_ids,
            metadata: write.metadata,
            created_ms: match &before {
                Some(before) if before.value.is_some() => before.info.created_ms,
                _ => now_ms,
            },
            updated_ms: now_ms,
        };
        if let Some(mut before) = before {
            let marked = removal || before.value.is_none();
            if kept_until(ordered, marked, before.info.updated_ms, now_ms).is_some() {
                before.replaced_ms = Some(now_ms);
                record.older.push(before);
            }
        }
        record.older.retain(|old| old.readable(now_ms));
        record.latest = Some(Kept {
            version,
            value,
            info: info.clone(),
            rank: write.rank,
            replaced_ms: None,
        });
        (version, info)
    }

    fn current(&self, key: &DataKey) -> Option<Entry> {
        self.records.get(key).and_then(Record::current)
    }

    fn remove(&mut self, key: DataKey, now_ms: u64) -> Option<Entry> {
        let current = self.current(&key)?;
        if key.ordered {
            self.records.remove(&key);
        } else {
            self.put(key, None, Write::new([], now_ms));
        }
        Some(current)
    }

    fn remove_version(&mut self, key: &DataKey, version: Version) -> Option<Entry> {
        let record = self.records.get_mut(key)?;
        let removed = match &record.latest {
            Some(latest) if latest.version == version => record.latest.take(),
            _ => {
                let at = record.older.iter().position(|v| v.version == version)?;
                Some(record.older.remove(at))
            }
        };
        if record.latest.is_none() && record.older.is_empty() {
            self.records.remove(key);
        }
        removed.and_then(|removed| removed.entry())
    }

    fn versions(&self, list: &ListVersions) -> Vec<VersionInfo> {
        let Some(record) = self.records.get(&list.key) else {
            return Vec::new();
        };
        let mut found: Vec<VersionInfo> = record
            .versions()
            .filter(|kept| {
                let at = kept.info.updated_ms;
                kept.readable(list.now_ms)
                    && list.from_ms.is_none_or(|from| at >= from)
                    && list.to_ms.is_none_or(|to| at <= to)
                    && list.after.is_none_or(|after| match list.ascending {
                        true => kept.version > after,
                        false => kept.version < after,
                    })
            })
            .map(|kept| VersionInfo {
                version: kept.version,
                created_ms: kept.info.updated_ms,
                deleted: kept.value.is_none(),
            })
            .collect();
        if !list.ascending {
            found.reverse();
        }
        found.truncate(list.limit as usize);
        found
    }

    /// The records of a game's standard stores that hold something to list.
    fn standard(&self, game: GameId, now_ms: u64) -> impl Iterator<Item = (&DataKey, &Kept)> {
        self.records
            .iter()
            .filter(move |(key, _)| key.game == game && !key.ordered)
            .filter_map(|(key, record)| Some((key, record.latest.as_ref()?)))
            .filter(move |(_, latest)| latest.readable(now_ms))
    }

    fn keys(&self, list: &ListKeys) -> Vec<String> {
        let mut found: Vec<String> = self
            .standard(list.game, list.now_ms)
            .filter(|(key, latest)| {
                key.store == list.store
                    && list.scope.as_ref().is_none_or(|scope| *scope == key.scope)
                    && !(list.exclude_deleted && latest.value.is_none())
            })
            .map(|(key, _)| match list.scope {
                Some(_) => key.key.clone(),
                None => format!("{}/{}", key.scope, key.key),
            })
            .filter(|path| {
                path.starts_with(&list.prefix)
                    && list.after.as_ref().is_none_or(|after| path > after)
            })
            .collect();
        found.sort();
        found.truncate(list.limit as usize);
        found
    }

    fn stores(&self, list: &ListStores) -> Vec<StoreInfo> {
        let mut found: BTreeMap<&str, StoreInfo> = BTreeMap::new();
        for (key, latest) in self.standard(list.game, list.now_ms) {
            let after = list.after.as_ref().is_none_or(|after| key.store > *after);
            if !after || !key.store.starts_with(&list.prefix) {
                continue;
            }
            let info = found.entry(&key.store).or_insert_with(|| StoreInfo {
                name: key.store.clone(),
                created_ms: u64::MAX,
                updated_ms: 0,
            });
            info.created_ms = info.created_ms.min(latest.info.created_ms);
            info.updated_ms = info.updated_ms.max(latest.info.updated_ms);
        }
        found.into_values().take(list.limit as usize).collect()
    }

    fn sorted(&self, list: &Sorted) -> Vec<(String, i64)> {
        let mut found: Vec<(i64, String)> = self
            .records
            .iter()
            .filter(|(key, _)| {
                key.ordered
                    && key.game == list.game
                    && key.store == list.store
                    && key.scope == list.scope
            })
            .filter_map(|(key, record)| Some((record.latest.as_ref()?.rank?, key.key.clone())))
            .filter(|at| {
                list.min.is_none_or(|min| at.0 >= min)
                    && list.max.is_none_or(|max| at.0 <= max)
                    && list
                        .after
                        .as_ref()
                        .is_none_or(|after| match list.ascending {
                            true => at > after,
                            false => at < after,
                        })
            })
            .collect();
        found.sort();
        if !list.ascending {
            found.reverse();
        }
        found.truncate(list.limit as usize);
        found.into_iter().map(|(rank, key)| (key, rank)).collect()
    }

    fn carry_out(&mut self, request: DataRequest) -> DataResult {
        Ok(match request {
            DataRequest::Get(key) => DataReply::Got(self.current(&key)),
            DataRequest::Set(key, mut write) => {
                let value = std::mem::take(&mut write.value);
                let (version, info) = self.put(key, Some(value), write);
                DataReply::Stored(version, info)
            }
            DataRequest::Remove { key, now_ms } => DataReply::Removed(self.remove(key, now_ms)),
            DataRequest::WriteIf {
                key,
                expected,
                mut write,
            } => {
                let current = self.current(&key);
                if current.as_ref().map(|entry| entry.version) != expected {
                    return Err(DataError::Conflict(current));
                }
                let value = std::mem::take(&mut write.value);
                let (version, info) = self.put(key, Some(value), write);
                DataReply::Stored(version, info)
            }
            DataRequest::GetVersion {
                key,
                version,
                now_ms,
            } => DataReply::Got(self.records.get(&key).and_then(|record| {
                let mut versions = record.versions();
                let kept = versions.find(|kept| kept.version == version)?;
                kept.readable(now_ms).then(|| kept.entry()).flatten()
            })),
            DataRequest::GetVersionAt { key, at_ms, now_ms } => {
                DataReply::Got(self.records.get(&key).and_then(|record| {
                    let mut versions = record.versions().rev();
                    let kept = versions.find(|kept| kept.info.updated_ms <= at_ms)?;
                    let was_latest = kept.replaced_ms.is_none_or(|replaced| replaced > at_ms);
                    (was_latest && kept.readable(now_ms))
                        .then(|| kept.entry())
                        .flatten()
                }))
            }
            DataRequest::RemoveVersion { key, version } => {
                DataReply::Removed(self.remove_version(&key, version))
            }
            DataRequest::ListVersions(list) => DataReply::Versions(self.versions(&list)),
            DataRequest::ListKeys(list) => DataReply::Keys(self.keys(&list)),
            DataRequest::ListStores(list) => DataReply::Stores(self.stores(&list)),
            DataRequest::Sorted(list) => DataReply::Sorted(self.sorted(&list)),
        })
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
    use super::{DataRequest, DataStore, MemoryDataStore, Write};
    use crate::conformance::key;

    crate::data_store_conformance!(MemoryDataStore::new());

    #[test]
    fn a_request_is_not_carried_out_as_it_is_made() {
        let mut store = MemoryDataStore::new();
        store.request(DataRequest::Set(key(1), Write::new(*b"5", 1)));
        assert!(store.records.is_empty());
        assert_eq!(store.poll().len(), 1);
        assert_eq!(store.records.len(), 1);
    }
}
