//! The data store's tables in SQLite, and how each request is carried out on them.
//!
//! `records` holds the latest version of every key, with no value once the key is
//! removed. `old_versions` holds the versions it took the place of, until they
//! expire. What has expired is never read, and is removed once in a while.

use placewright_roles::{
    kept_until, DataError, DataKey, DataReply, DataRequest, DataResult, Entry, Info, ListKeys,
    ListStores, ListVersions, Sorted, StoreInfo, Version, VersionInfo, Write, KEPT_MS,
};
use sqlx::sqlite::{SqliteArguments, SqliteRow};
use sqlx::{Connection, QueryBuilder, Row, Sqlite, SqliteConnection};

use crate::sqlite::Schema;

/// Every key of every game, and the one counter that gives out versions, so that a
/// version is never given twice to any key, even after a removal.
///
/// SQLite's integers are signed, so a game id is kept as the signed number with the
/// same bits: every id still has a row key of its own.
pub(crate) const SCHEMA: Schema = Schema {
    steps: &[
        "
CREATE TABLE IF NOT EXISTS entries (
    game INTEGER NOT NULL,
    store TEXT NOT NULL,
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    value BLOB NOT NULL,
    version INTEGER NOT NULL,
    PRIMARY KEY (game, store, scope, key)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS versions (
    id INTEGER PRIMARY KEY CHECK (id = 0),
    last INTEGER NOT NULL
);
INSERT OR IGNORE INTO versions (id, last) VALUES (0, 0);
PRAGMA user_version = 1;
",
        // The values of a file from before times were kept count as written now.
        "
CREATE TABLE records (
    game INTEGER NOT NULL,
    ordered INTEGER NOT NULL,
    store TEXT NOT NULL,
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    value BLOB,
    version INTEGER NOT NULL,
    rank INTEGER,
    user_ids TEXT NOT NULL,
    metadata BLOB,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL,
    PRIMARY KEY (game, ordered, store, scope, key)
) WITHOUT ROWID;
CREATE INDEX records_by_rank ON records (game, store, scope, rank, key) WHERE ordered = 1;
CREATE INDEX records_removed ON records (updated_ms) WHERE value IS NULL;
CREATE TABLE old_versions (
    game INTEGER NOT NULL,
    ordered INTEGER NOT NULL,
    store TEXT NOT NULL,
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    value BLOB,
    version INTEGER NOT NULL,
    user_ids TEXT NOT NULL,
    metadata BLOB,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL,
    replaced_ms INTEGER NOT NULL,
    PRIMARY KEY (game, ordered, store, scope, key, version)
) WITHOUT ROWID;
CREATE INDEX old_versions_by_age ON old_versions (replaced_ms);
INSERT INTO records (game, ordered, store, scope, key, value, version, user_ids, created_ms,
                     updated_ms)
    SELECT game, 0, store, scope, key, value, version, '',
           CAST(strftime('%s', 'now') AS INTEGER) * 1000,
           CAST(strftime('%s', 'now') AS INTEGER) * 1000
    FROM entries;
DROP TABLE entries;
PRAGMA user_version = 2;
",
    ],
};

/// How long after the last time what has expired is removed again, by the clock of the
/// writes: an hour.
const SWEEP_MS: u64 = 60 * 60 * 1000;

/// Carries out requests on one open file.
#[derive(Default)]
pub(crate) struct Records {
    /// When what had expired was last removed.
    swept_ms: Option<u64>,
}

/// The condition that picks one key; its five values are bound by [`on_key`].
macro_rules! where_key {
    () => {
        " WHERE game = ? AND ordered = ? AND store = ? AND scope = ? AND key = ?"
    };
}

type Query<'q> = sqlx::query::Query<'q, Sqlite, SqliteArguments>;

fn on_key<'q>(sql: &'static str, key: &'q DataKey) -> Query<'q> {
    sqlx::query(sql)
        .bind(key.game.0 as i64)
        .bind(key.ordered)
        .bind(&key.store)
        .bind(&key.scope)
        .bind(&key.key)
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

fn number(row: &SqliteRow, column: &str) -> Result<u64, sqlx::Error> {
    Ok(row.try_get::<i64, _>(column)? as u64)
}

fn kept(row: SqliteRow) -> Result<Kept, sqlx::Error> {
    let user_ids: &str = row.try_get("user_ids")?;
    let user_ids = user_ids.split(',').filter(|id| !id.is_empty());
    Ok(Kept {
        value: row.try_get("value")?,
        version: Version(number(&row, "version")?),
        info: Info {
            user_ids: user_ids.filter_map(|id| id.parse().ok()).collect(),
            metadata: row.try_get("metadata")?,
            created_ms: number(&row, "created_ms")?,
            updated_ms: number(&row, "updated_ms")?,
        },
    })
}

fn failed(error: sqlx::Error) -> DataError {
    DataError::Failed(format!("the database failed: {error}"))
}

impl Records {
    pub(crate) async fn carry_out(
        &mut self,
        connection: &mut SqliteConnection,
        request: DataRequest,
    ) -> DataResult {
        match request {
            DataRequest::Get(key) => latest(connection, &key)
                .await
                .map(|latest| DataReply::Got(latest.and_then(Kept::entry))),
            DataRequest::Set(key, write) => {
                self.sweep(connection, write.now_ms).await;
                return in_transaction(connection, async |connection| {
                    let before = latest(connection, &key).await?;
                    Ok(Ok(store(connection, &key, before, write).await?))
                })
                .await;
            }
            DataRequest::WriteIf {
                key,
                expected,
                write,
            } => {
                self.sweep(connection, write.now_ms).await;
                return in_transaction(connection, async |connection| {
                    let before = latest(connection, &key).await?;
                    let found = before.as_ref().filter(|before| before.value.is_some());
                    if found.map(|before| before.version) != expected {
                        return Ok(Err(DataError::Conflict(before.and_then(Kept::entry))));
                    }
                    Ok(Ok(store(connection, &key, before, write).await?))
                })
                .await;
            }
            DataRequest::Remove { key, now_ms } => {
                return in_transaction(connection, async |connection| {
                    Ok(Ok(DataReply::Removed(
                        remove(connection, &key, now_ms).await?,
                    )))
                })
                .await;
            }
            DataRequest::RemoveVersion { key, version } => {
                return in_transaction(connection, async |connection| {
                    let row = on_key(
                        concat!(
                            "DELETE FROM records",
                            where_key!(),
                            " AND version = ? RETURNING *"
                        ),
                        &key,
                    )
                    .bind(version.0 as i64)
                    .fetch_optional(&mut *connection)
                    .await?;
                    let row = match row {
                        Some(row) => Some(row),
                        None => {
                            on_key(
                                concat!(
                                    "DELETE FROM old_versions",
                                    where_key!(),
                                    " AND version = ? RETURNING *"
                                ),
                                &key,
                            )
                            .bind(version.0 as i64)
                            .fetch_optional(&mut *connection)
                            .await?
                        }
                    };
                    let removed = row.map(kept).transpose()?;
                    Ok(Ok(DataReply::Removed(removed.and_then(Kept::entry))))
                })
                .await;
            }
            DataRequest::GetVersion {
                key,
                version,
                now_ms,
            } => version_where(connection, &key, now_ms, |query| {
                query.push(" AND version = ").push_bind(version.0 as i64);
            })
            .await
            .map(|(kept, _)| DataReply::Got(kept.and_then(Kept::entry))),
            DataRequest::GetVersionAt { key, at_ms, now_ms } => {
                version_where(connection, &key, now_ms, |query| {
                    query.push(" AND updated_ms <= ").push_bind(at_ms as i64);
                })
                .await
                .map(|(kept, replaced_ms)| {
                    let was_latest = replaced_ms.is_none_or(|replaced| replaced > at_ms);
                    DataReply::Got(kept.filter(|_| was_latest).and_then(Kept::entry))
                })
            }
            DataRequest::ListVersions(list) => {
                versions(connection, list).await.map(DataReply::Versions)
            }
            DataRequest::ListKeys(list) => keys(connection, list).await.map(DataReply::Keys),
            DataRequest::ListStores(list) => stores(connection, list).await.map(DataReply::Stores),
            DataRequest::Sorted(list) => sorted(connection, list).await.map(DataReply::Sorted),
        }
        .map_err(failed)
    }

    /// Removes what has expired, if that was not done lately. Nothing depends on it
    /// but the file's size, so a failure is left for the next time.
    async fn sweep(&mut self, connection: &mut SqliteConnection, now_ms: u64) {
        let due = self
            .swept_ms
            .is_none_or(|swept| now_ms >= swept.saturating_add(SWEEP_MS));
        if !due {
            return;
        }
        self.swept_ms = Some(now_ms);
        let before = now_ms.saturating_sub(KEPT_MS) as i64;
        for sql in [
            "DELETE FROM old_versions WHERE replaced_ms <= ?",
            "DELETE FROM records WHERE value IS NULL AND updated_ms <= ?",
        ] {
            let _ = sqlx::query(sql)
                .bind(before)
                .execute(&mut *connection)
                .await;
        }
    }
}

/// Runs a step in a write transaction, which takes the file's write lock at once so
/// that what the step reads cannot change before it writes. Nothing the step did is
/// kept unless it succeeds.
async fn in_transaction(
    connection: &mut SqliteConnection,
    step: impl AsyncFnOnce(&mut SqliteConnection) -> Result<DataResult, sqlx::Error>,
) -> DataResult {
    let result = async {
        let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
        let result = step(&mut transaction).await?;
        if result.is_ok() {
            transaction.commit().await?;
        } else {
            transaction.rollback().await?;
        }
        Ok::<_, sqlx::Error>(result)
    };
    result.await.map_err(failed)?
}

async fn latest(
    connection: &mut SqliteConnection,
    key: &DataKey,
) -> Result<Option<Kept>, sqlx::Error> {
    let row = on_key(concat!("SELECT * FROM records", where_key!()), key)
        .fetch_optional(&mut *connection)
        .await?;
    row.map(kept).transpose()
}

/// Puts a version in front of `before`, what the key's row holds now: a value, or
/// nothing for a removal. Must run in a write transaction.
async fn put(
    connection: &mut SqliteConnection,
    key: &DataKey,
    before: Option<Kept>,
    value: Option<Vec<u8>>,
    write: Write,
) -> Result<(Version, Info), sqlx::Error> {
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
            on_key(
                concat!(
                    "INSERT INTO old_versions (game, ordered, store, scope, key, value, version,
                         user_ids, metadata, created_ms, updated_ms, replaced_ms)
                     SELECT game, ordered, store, scope, key, value, version, user_ids, metadata,
                            created_ms, updated_ms, ?6
                     FROM records",
                    " WHERE game = ?1 AND ordered = ?2 AND store = ?3 AND scope = ?4 AND key = ?5"
                ),
                key,
            )
            .bind(now_ms as i64)
            .execute(&mut *connection)
            .await?;
        }
    }
    let version: i64 =
        sqlx::query("UPDATE versions SET last = last + 1 WHERE id = 0 RETURNING last")
            .fetch_one(&mut *connection)
            .await?
            .try_get(0)?;
    let user_ids: Vec<String> = info.user_ids.iter().map(i64::to_string).collect();
    on_key(
        "INSERT OR REPLACE INTO records (game, ordered, store, scope, key, value, version, rank,
             user_ids, metadata, created_ms, updated_ms)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        key,
    )
    .bind(value)
    .bind(version)
    .bind(write.rank)
    .bind(user_ids.join(","))
    .bind(info.metadata.clone())
    .bind(info.created_ms as i64)
    .bind(info.updated_ms as i64)
    .execute(&mut *connection)
    .await?;
    Ok((Version(version as u64), info))
}

async fn store(
    connection: &mut SqliteConnection,
    key: &DataKey,
    before: Option<Kept>,
    mut write: Write,
) -> Result<DataReply, sqlx::Error> {
    let value = std::mem::take(&mut write.value);
    let (version, info) = put(connection, key, before, Some(value), write).await?;
    Ok(DataReply::Stored(version, info))
}

async fn remove(
    connection: &mut SqliteConnection,
    key: &DataKey,
    now_ms: u64,
) -> Result<Option<Entry>, sqlx::Error> {
    let Some(before) = latest(connection, key).await? else {
        return Ok(None);
    };
    if before.value.is_none() {
        return Ok(None);
    }
    if key.ordered {
        on_key(concat!("DELETE FROM records", where_key!()), key)
            .execute(&mut *connection)
            .await?;
        return Ok(before.entry());
    }
    let mark = Kept {
        value: before.value.clone(),
        version: before.version,
        info: before.info.clone(),
    };
    put(connection, key, Some(mark), None, Write::new([], now_ms)).await?;
    Ok(before.entry())
}

type Asking = QueryBuilder<Sqlite>;

/// Starts a query on every readable version of a key, the latest among them.
fn every_version(key: &DataKey, now_ms: u64) -> Asking {
    let since = now_ms.saturating_sub(KEPT_MS) as i64;
    let mut query = QueryBuilder::new("SELECT * FROM (");
    let of_key = |query: &mut Asking| {
        query.push(" WHERE game = ").push_bind(key.game.0 as i64);
        query.push(" AND ordered = ").push_bind(key.ordered);
        query.push(" AND store = ").push_bind(&key.store);
        query.push(" AND scope = ").push_bind(&key.scope);
        query.push(" AND key = ").push_bind(&key.key);
    };
    query.push(
        "SELECT value, version, user_ids, metadata, created_ms, updated_ms, NULL AS replaced_ms
         FROM records",
    );
    of_key(&mut query);
    query.push(" AND (value IS NOT NULL OR updated_ms > ");
    query.push_bind(since);
    query.push(
        ") UNION ALL
         SELECT value, version, user_ids, metadata, created_ms, updated_ms, replaced_ms
         FROM old_versions",
    );
    of_key(&mut query);
    query.push(" AND replaced_ms > ").push_bind(since);
    query.push(") WHERE 1 = 1");
    query
}

/// The latest version of a key that a condition picks, and when it was replaced.
async fn version_where(
    connection: &mut SqliteConnection,
    key: &DataKey,
    now_ms: u64,
    condition: impl FnOnce(&mut Asking),
) -> Result<(Option<Kept>, Option<u64>), sqlx::Error> {
    let mut query = every_version(key, now_ms);
    condition(&mut query);
    query.push(" ORDER BY version DESC LIMIT 1");
    let Some(row) = query.build().fetch_optional(&mut *connection).await? else {
        return Ok((None, None));
    };
    let replaced: Option<i64> = row.try_get("replaced_ms")?;
    Ok((Some(kept(row)?), replaced.map(|at| at as u64)))
}

async fn versions(
    connection: &mut SqliteConnection,
    list: ListVersions,
) -> Result<Vec<VersionInfo>, sqlx::Error> {
    let mut query = every_version(&list.key, list.now_ms);
    if let Some(from) = list.from_ms {
        query.push(" AND updated_ms >= ").push_bind(from as i64);
    }
    if let Some(to) = list.to_ms {
        query.push(" AND updated_ms <= ").push_bind(to as i64);
    }
    let (follows, order) = direction(list.ascending);
    if let Some(after) = list.after {
        query.push(" AND version ").push(follows);
        query.push_bind(after.0 as i64);
    }
    query.push(" ORDER BY version ").push(order);
    query.push(" LIMIT ").push_bind(i64::from(list.limit));
    let rows = query.build().fetch_all(&mut *connection).await?;
    rows.iter()
        .map(|row| {
            let value: Option<&[u8]> = row.try_get("value")?;
            Ok(VersionInfo {
                version: Version(number(row, "version")?),
                created_ms: number(row, "updated_ms")?,
                deleted: value.is_none(),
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
fn listed(what: &str, game: i64, now_ms: u64) -> Asking {
    let mut query = QueryBuilder::new(what);
    query.push(" FROM records WHERE game = ").push_bind(game);
    query.push(" AND ordered = 0 AND (value IS NOT NULL OR updated_ms > ");
    query.push_bind(now_ms.saturating_sub(KEPT_MS) as i64);
    query.push(")");
    query
}

/// Adds the part of a list that starts with a text and follows another. SQLite
/// compares text by its bytes.
fn in_part(query: &mut Asking, column: &str, prefix: String, after: Option<String>) {
    if !prefix.is_empty() {
        query.push(format!(" AND substr({column}, 1, length("));
        query.push_bind(prefix.clone()).push(")) = ");
        query.push_bind(prefix);
    }
    if let Some(after) = after {
        query.push(format!(" AND {column} > ")).push_bind(after);
    }
}

async fn keys(
    connection: &mut SqliteConnection,
    list: ListKeys,
) -> Result<Vec<String>, sqlx::Error> {
    let path = match &list.scope {
        Some(_) => "key",
        None => "(scope || '/' || key)",
    };
    let select = format!("SELECT {path} AS path");
    let mut query = listed(&select, list.game.0 as i64, list.now_ms);
    query.push(" AND store = ").push_bind(list.store);
    if let Some(scope) = list.scope {
        query.push(" AND scope = ").push_bind(scope);
    }
    if list.exclude_deleted {
        query.push(" AND value IS NOT NULL");
    }
    in_part(&mut query, path, list.prefix, list.after);
    query.push(" ORDER BY path LIMIT ");
    query.push_bind(i64::from(list.limit));
    let rows = query.build().fetch_all(&mut *connection).await?;
    rows.iter().map(|row| row.try_get("path")).collect()
}

async fn stores(
    connection: &mut SqliteConnection,
    list: ListStores,
) -> Result<Vec<StoreInfo>, sqlx::Error> {
    let mut query = listed(
        "SELECT store, MIN(created_ms) AS created_ms, MAX(updated_ms) AS updated_ms",
        list.game.0 as i64,
        list.now_ms,
    );
    in_part(&mut query, "store", list.prefix, list.after);
    query.push(" GROUP BY store ORDER BY store LIMIT ");
    query.push_bind(i64::from(list.limit));
    let rows = query.build().fetch_all(&mut *connection).await?;
    rows.iter()
        .map(|row| {
            Ok(StoreInfo {
                name: row.try_get("store")?,
                created_ms: number(row, "created_ms")?,
                updated_ms: number(row, "updated_ms")?,
            })
        })
        .collect()
}

async fn sorted(
    connection: &mut SqliteConnection,
    list: Sorted,
) -> Result<Vec<(String, i64)>, sqlx::Error> {
    let mut query = QueryBuilder::new("SELECT key, rank FROM records WHERE ordered = 1");
    query.push(" AND game = ").push_bind(list.game.0 as i64);
    query.push(" AND store = ").push_bind(list.store);
    query.push(" AND scope = ").push_bind(list.scope);
    query.push(" AND rank IS NOT NULL");
    if let Some(min) = list.min {
        query.push(" AND rank >= ").push_bind(min);
    }
    if let Some(max) = list.max {
        query.push(" AND rank <= ").push_bind(max);
    }
    let (follows, order) = direction(list.ascending);
    if let Some((rank, key)) = list.after {
        query.push(" AND (rank, key) ").push(follows).push("(");
        query.push_bind(rank).push(", ").push_bind(key).push(")");
    }
    query.push(format!(" ORDER BY rank {order}, key {order} LIMIT "));
    query.push_bind(i64::from(list.limit));
    let rows = query.build().fetch_all(&mut *connection).await?;
    rows.iter()
        .map(|row| Ok((row.try_get("key")?, row.try_get("rank")?)))
        .collect()
}
