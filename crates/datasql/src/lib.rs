//! How a data store's requests are carried out on SQL tables. The SQLite store and the
//! Postgres store share it: each keeps its own schema, its own way of opening a
//! database and of locking a key for a write, and gives the few steps that differ
//! between the two as [`Tables`].
//!
//! `records` holds the latest version of every key, with no value once the key is
//! removed. `old_versions` holds the versions it took the place of, until they
//! expire. What has expired is never read, and is removed once in a while, when
//! [`Sweep`] says so.
//!
//! This crate links no database, so a program that links one store has no other's
//! client in it. The design is in `.claude/docs/design/data-store.md`.

mod query;

use placewright_roles::{
    kept_until, DataError, DataKey, DataReply, DataRequest, DataResult, Entry, Info, ListKeys,
    ListStores, ListVersions, Sorted, StoreInfo, Version, VersionInfo, Write, KEPT_MS,
};

pub use query::{Bound, Query};

/// A database's tables, on one connection.
#[allow(async_fn_in_trait)] // Each store runs these on its own thread, so none need be `Send`.
pub trait Tables {
    type Row;
    type Error;

    /// The condition that a row is of an ordered store, as the index by rank has it.
    const ORDERED: &'static str;
    /// The condition that a row is of a standard store.
    const STANDARD: &'static str;

    /// Every row a query gives.
    async fn rows(&mut self, query: Query) -> Result<Vec<Self::Row>, Self::Error>;

    /// Runs a query that gives nothing.
    async fn run(&mut self, query: Query) -> Result<(), Self::Error>;

    /// Writes a key's row in `records`, in place of any there, with the next version,
    /// which it returns.
    async fn write(
        &mut self,
        key: &DataKey,
        value: Option<Vec<u8>>,
        rank: Option<i64>,
        info: &Info,
    ) -> Result<i64, Self::Error>;

    /// Adds the condition that a column's text starts with `prefix`, compared by bytes.
    fn starts_with(query: &mut Query, column: &str, prefix: &str);

    fn number(row: &Self::Row, column: &str) -> Result<i64, Self::Error>;
    /// A number that may be null.
    fn maybe_number(row: &Self::Row, column: &str) -> Result<Option<i64>, Self::Error>;
    fn text(row: &Self::Row, column: &str) -> Result<String, Self::Error>;
    fn bytes<'r>(row: &'r Self::Row, column: &str) -> Result<Option<&'r [u8]>, Self::Error>;
    /// The column `user_ids`.
    fn user_ids(row: &Self::Row) -> Result<Vec<i64>, Self::Error>;
}

/// How long after the last time what has expired is removed again, by the clock of the
/// writes: an hour.
const SWEEP_MS: u64 = 60 * 60 * 1000;

/// When what had expired was last removed.
#[derive(Default)]
pub struct Sweep {
    swept_ms: Option<u64>,
}

impl Sweep {
    /// The time of a write that what has expired is to be removed with, if that was not
    /// done lately.
    pub fn due(&self, request: &DataRequest) -> Option<u64> {
        let (DataRequest::Set(_, write) | DataRequest::WriteIf { write, .. }) = request else {
            return None;
        };
        let due = |swept: u64| write.now_ms >= swept.saturating_add(SWEEP_MS);
        self.swept_ms.is_none_or(due).then_some(write.now_ms)
    }

    /// It is being removed, at a write's time.
    pub fn swept(&mut self, now_ms: u64) {
        self.swept_ms = Some(now_ms);
    }
}

/// The time up to which what was replaced or removed has expired.
pub fn expired_ms(now_ms: u64) -> i64 {
    now_ms.saturating_sub(KEPT_MS) as i64
}

/// The key a request writes. Such a request must run in a transaction in which nobody
/// else writes that key, and which is kept only if [`carry_out`] gives a reply.
pub fn written_key(request: &DataRequest) -> Option<&DataKey> {
    match request {
        DataRequest::Set(key, _)
        | DataRequest::WriteIf { key, .. }
        | DataRequest::Remove { key, .. }
        | DataRequest::RemoveVersion { key, .. } => Some(key),
        _ => None,
    }
}

/// Carries out a request. One with a [`written_key`] must be in a transaction.
pub async fn carry_out<T: Tables>(
    tables: &mut T,
    request: DataRequest,
) -> Result<DataResult, T::Error> {
    Ok(Ok(match request {
        DataRequest::Get(key) => {
            let latest = latest(tables, &key).await?;
            DataReply::Got(latest.and_then(Kept::entry))
        }
        DataRequest::Set(key, write) => {
            let before = latest(tables, &key).await?;
            store(tables, &key, before, write).await?
        }
        DataRequest::WriteIf {
            key,
            expected,
            write,
        } => {
            let before = latest(tables, &key).await?;
            let found = before.as_ref().filter(|before| before.value.is_some());
            if found.map(|before| before.version) != expected {
                return Ok(Err(DataError::Conflict(before.and_then(Kept::entry))));
            }
            store(tables, &key, before, write).await?
        }
        DataRequest::Remove { key, now_ms } => {
            DataReply::Removed(remove(tables, &key, now_ms).await?)
        }
        DataRequest::RemoveVersion { key, version } => {
            DataReply::Removed(remove_version(tables, &key, version).await?)
        }
        DataRequest::GetVersion {
            key,
            version,
            now_ms,
        } => {
            let (kept, _) = version_where(tables, &key, now_ms, |query| {
                query.push(" AND version = ").bind(version.0 as i64);
            })
            .await?;
            DataReply::Got(kept.and_then(Kept::entry))
        }
        DataRequest::GetVersionAt { key, at_ms, now_ms } => {
            let (kept, replaced_ms) = version_where(tables, &key, now_ms, |query| {
                query.push(" AND updated_ms <= ").bind(at_ms as i64);
            })
            .await?;
            let was_latest = replaced_ms.is_none_or(|replaced| replaced > at_ms);
            DataReply::Got(kept.filter(|_| was_latest).and_then(Kept::entry))
        }
        DataRequest::ListVersions(list) => DataReply::Versions(versions(tables, list).await?),
        DataRequest::ListKeys(list) => DataReply::Keys(keys(tables, list).await?),
        DataRequest::ListStores(list) => DataReply::Stores(stores(tables, list).await?),
        DataRequest::Sorted(list) => DataReply::Sorted(sorted(tables, list).await?),
    }))
}

/// What a row of either table says of a version.
struct Kept {
    value: Option<Vec<u8>>,
    version: Version,
    info: Info,
}

impl Kept {
    fn entry(self) -> Option<Entry> {
        Some(Entry {
            value: self.value?,
            version: self.version,
            info: self.info,
        })
    }
}

fn number<T: Tables>(row: &T::Row, column: &str) -> Result<u64, T::Error> {
    Ok(T::number(row, column)? as u64)
}

fn kept<T: Tables>(row: &T::Row) -> Result<Kept, T::Error> {
    Ok(Kept {
        value: T::bytes(row, "value")?.map(<[u8]>::to_vec),
        version: Version(number::<T>(row, "version")?),
        info: Info {
            user_ids: T::user_ids(row)?,
            metadata: T::bytes(row, "metadata")?.map(<[u8]>::to_vec),
            created_ms: number::<T>(row, "created_ms")?,
            updated_ms: number::<T>(row, "updated_ms")?,
        },
    })
}

async fn first<T: Tables>(tables: &mut T, query: Query) -> Result<Option<T::Row>, T::Error> {
    Ok(tables.rows(query).await?.into_iter().next())
}

/// Adds the condition that picks one key.
fn where_key(query: &mut Query, key: &DataKey) {
    query.push(" WHERE game = ").bind(key.game.0 as i64);
    query.push(" AND ordered = ").bind(key.ordered);
    query.push(" AND store = ").bind(key.store.as_str());
    query.push(" AND scope = ").bind(key.scope.as_str());
    query.push(" AND key = ").bind(key.key.as_str());
}

/// A query on one key's rows.
fn on_key(sql: &str, key: &DataKey) -> Query {
    let mut query = Query::new(sql);
    where_key(&mut query, key);
    query
}

async fn latest<T: Tables>(tables: &mut T, key: &DataKey) -> Result<Option<Kept>, T::Error> {
    let row = first(tables, on_key("SELECT * FROM records", key)).await?;
    row.map(|row| kept::<T>(&row)).transpose()
}

/// Puts a version in front of `before`, what the key's row holds now: a value, or
/// nothing for a removal.
async fn put<T: Tables>(
    tables: &mut T,
    key: &DataKey,
    before: Option<Kept>,
    value: Option<Vec<u8>>,
    write: Write,
) -> Result<(Version, Info), T::Error> {
    let now_ms = write.now_ms;
    let info = Info {
        user_ids: write.user_ids,
        metadata: write.metadata,
        created_ms: match &before {
            Some(before) if before.value.is_some() => before.info.created_ms,
            _ => now_ms,
        },
        updated_ms: now_ms,
    };
    if let Some(before) = before {
        let marked = value.is_none() || before.value.is_none();
        if kept_until(key.ordered, marked, before.info.updated_ms, now_ms).is_some() {
            let mut query = Query::new(
                "INSERT INTO old_versions (game, ordered, store, scope, key, value, version,
                     user_ids, metadata, created_ms, updated_ms, replaced_ms)
                 SELECT game, ordered, store, scope, key, value, version, user_ids, metadata,
                        created_ms, updated_ms, ",
            );
            query.bind(now_ms as i64).push(" FROM records");
            where_key(&mut query, key);
            tables.run(query).await?;
        }
    }
    let version = tables.write(key, value, write.rank, &info).await?;
    Ok((Version(version as u64), info))
}

async fn store<T: Tables>(
    tables: &mut T,
    key: &DataKey,
    before: Option<Kept>,
    mut write: Write,
) -> Result<DataReply, T::Error> {
    let value = std::mem::take(&mut write.value);
    let (version, info) = put(tables, key, before, Some(value), write).await?;
    Ok(DataReply::Stored(version, info))
}

async fn remove<T: Tables>(
    tables: &mut T,
    key: &DataKey,
    now_ms: u64,
) -> Result<Option<Entry>, T::Error> {
    let Some(before) = latest(tables, key).await? else {
        return Ok(None);
    };
    if before.value.is_none() {
        return Ok(None);
    }
    if key.ordered {
        tables.run(on_key("DELETE FROM records", key)).await?;
        return Ok(before.entry());
    }
    let mark = Kept {
        value: before.value.clone(),
        version: before.version,
        info: before.info.clone(),
    };
    put(tables, key, Some(mark), None, Write::new([], now_ms)).await?;
    Ok(before.entry())
}

async fn remove_version<T: Tables>(
    tables: &mut T,
    key: &DataKey,
    version: Version,
) -> Result<Option<Entry>, T::Error> {
    for sql in ["DELETE FROM records", "DELETE FROM old_versions"] {
        let mut query = on_key(sql, key);
        query.push(" AND version = ").bind(version.0 as i64);
        query.push(" RETURNING *");
        if let Some(row) = first(tables, query).await? {
            return Ok(kept::<T>(&row)?.entry());
        }
    }
    Ok(None)
}

/// Starts a query on every readable version of a key, the latest among them.
fn every_version(key: &DataKey, now_ms: u64) -> Query {
    let since = expired_ms(now_ms);
    let mut query = Query::new(
        "SELECT * FROM (
         SELECT value, version, user_ids, metadata, created_ms, updated_ms,
                CAST(NULL AS bigint) AS replaced_ms
         FROM records",
    );
    where_key(&mut query, key);
    query.push(" AND (value IS NOT NULL OR updated_ms > ");
    query.bind(since);
    query.push(
        ") UNION ALL
         SELECT value, version, user_ids, metadata, created_ms, updated_ms, replaced_ms
         FROM old_versions",
    );
    where_key(&mut query, key);
    query.push(" AND replaced_ms > ").bind(since);
    query.push(") AS kept WHERE true");
    query
}

/// The latest version of a key that a condition picks, and when it was replaced.
async fn version_where<T: Tables>(
    tables: &mut T,
    key: &DataKey,
    now_ms: u64,
    condition: impl FnOnce(&mut Query),
) -> Result<(Option<Kept>, Option<u64>), T::Error> {
    let mut query = every_version(key, now_ms);
    condition(&mut query);
    query.push(" ORDER BY version DESC LIMIT 1");
    let Some(row) = first(tables, query).await? else {
        return Ok((None, None));
    };
    let replaced = T::maybe_number(&row, "replaced_ms")?;
    Ok((Some(kept::<T>(&row)?), replaced.map(|at| at as u64)))
}

async fn versions<T: Tables>(
    tables: &mut T,
    list: ListVersions,
) -> Result<Vec<VersionInfo>, T::Error> {
    let mut query = every_version(&list.key, list.now_ms);
    if let Some(from) = list.from_ms {
        query.push(" AND updated_ms >= ").bind(from as i64);
    }
    if let Some(to) = list.to_ms {
        query.push(" AND updated_ms <= ").bind(to as i64);
    }
    let (follows, order) = direction(list.ascending);
    if let Some(after) = list.after {
        query.push(" AND version ").push(follows);
        query.bind(after.0 as i64);
    }
    query.push(" ORDER BY version ").push(order);
    query.push(" LIMIT ").bind(i64::from(list.limit));
    let rows = tables.rows(query).await?;
    rows.iter()
        .map(|row| {
            Ok(VersionInfo {
                version: Version(number::<T>(row, "version")?),
                created_ms: number::<T>(row, "updated_ms")?,
                deleted: T::bytes(row, "value")?.is_none(),
            })
        })
        .collect()
}

fn direction(ascending: bool) -> (&'static str, &'static str) {
    match ascending {
        true => ("> ", "ASC"),
        false => ("< ", "DESC"),
    }
}

/// Starts a query on the latest version of a game's standard keys that are listed.
fn listed<T: Tables>(what: &str, game: i64, now_ms: u64) -> Query {
    let mut query = Query::new(what);
    query.push(" FROM records WHERE game = ").bind(game);
    query.push(" AND ").push(T::STANDARD);
    query.push(" AND (value IS NOT NULL OR updated_ms > ");
    query.bind(expired_ms(now_ms)).push(")");
    query
}

/// Adds the part of a list that starts with a text and follows another.
fn in_part<T: Tables>(query: &mut Query, column: &str, prefix: &str, after: Option<&str>) {
    if !prefix.is_empty() {
        query.push(" AND ");
        T::starts_with(query, column, prefix);
    }
    if let Some(after) = after {
        query.push(" AND ").push(column).push(" > ").bind(after);
    }
}

async fn keys<T: Tables>(tables: &mut T, list: ListKeys) -> Result<Vec<String>, T::Error> {
    let path = match &list.scope {
        Some(_) => "key",
        None => "(scope || '/' || key)",
    };
    let select = format!("SELECT {path} AS path");
    let mut query = listed::<T>(&select, list.game.0 as i64, list.now_ms);
    query.push(" AND store = ").bind(list.store.as_str());
    if let Some(scope) = &list.scope {
        query.push(" AND scope = ").bind(scope.as_str());
    }
    if list.exclude_deleted {
        query.push(" AND value IS NOT NULL");
    }
    in_part::<T>(&mut query, path, &list.prefix, list.after.as_deref());
    query.push(" ORDER BY path LIMIT ");
    query.bind(i64::from(list.limit));
    let rows = tables.rows(query).await?;
    rows.iter().map(|row| T::text(row, "path")).collect()
}

async fn stores<T: Tables>(tables: &mut T, list: ListStores) -> Result<Vec<StoreInfo>, T::Error> {
    let mut query = listed::<T>(
        "SELECT store, MIN(created_ms) AS created_ms, MAX(updated_ms) AS updated_ms",
        list.game.0 as i64,
        list.now_ms,
    );
    in_part::<T>(&mut query, "store", &list.prefix, list.after.as_deref());
    query.push(" GROUP BY store ORDER BY store LIMIT ");
    query.bind(i64::from(list.limit));
    let rows = tables.rows(query).await?;
    rows.iter()
        .map(|row| {
            Ok(StoreInfo {
                name: T::text(row, "store")?,
                created_ms: number::<T>(row, "created_ms")?,
                updated_ms: number::<T>(row, "updated_ms")?,
            })
        })
        .collect()
}

async fn sorted<T: Tables>(tables: &mut T, list: Sorted) -> Result<Vec<(String, i64)>, T::Error> {
    let mut query = Query::new("SELECT key, rank FROM records WHERE ");
    query.push(T::ORDERED);
    query.push(" AND game = ").bind(list.game.0 as i64);
    query.push(" AND store = ").bind(list.store.as_str());
    query.push(" AND scope = ").bind(list.scope.as_str());
    query.push(" AND rank IS NOT NULL");
    if let Some(min) = list.min {
        query.push(" AND rank >= ").bind(min);
    }
    if let Some(max) = list.max {
        query.push(" AND rank <= ").bind(max);
    }
    let (follows, order) = direction(list.ascending);
    if let Some((rank, key)) = &list.after {
        query.push(" AND (rank, key) ").push(follows).push("(");
        query.bind(*rank).push(", ").bind(key.as_str()).push(")");
    }
    query.push(&format!(" ORDER BY rank {order}, key {order} LIMIT "));
    query.bind(i64::from(list.limit));
    let rows = tables.rows(query).await?;
    rows.iter()
        .map(|row| Ok((T::text(row, "key")?, T::number(row, "rank")?)))
        .collect()
}
