//! The data store in Postgres.
//!
//! `records` holds the latest version of every key, with no value once the key is
//! removed. `old_versions` holds the versions it took the place of, until they
//! expire. What has expired is never read, and is removed once in a while.
//!
//! Every write is a transaction that starts by taking an advisory lock on its key. So
//! of two servers that write one key at once, the second waits until the first has
//! committed, and then reads what the first left: of two checked writes from the same
//! version, on any machines, one wins. A key that is absent has no row to lock, which
//! is why the lock is not the row's.

use placewright_native::worker::StoreWorker;
use placewright_roles::{
    kept_until, DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry, Info,
    ListKeys, ListStores, ListVersions, RequestId, Sorted, StoreInfo, Version, VersionInfo, Write,
    KEPT_MS,
};
use sqlx::postgres::{PgArguments, PgPool, PgRow};
use sqlx::{PgConnection, Postgres, QueryBuilder, Row};

use crate::migrate::{describe, parse_url, plain, run_on_pool};
use crate::not_opened;

/// The name of the store's thread.
const THREAD: &str = "placewright-postgres";

/// The data store's schema, one step a version. Versions come from one sequence for
/// every key, so a version is never given twice, even after a removal: a sequence
/// never hands out a number again, even when the transaction that took it is
/// undone.
///
/// Text is compared by its bytes, as every other store does.
const STEPS: &[&str] = &[
    "
CREATE TABLE entries (
    game bigint NOT NULL,
    store text NOT NULL,
    scope text NOT NULL,
    key text NOT NULL,
    value bytea NOT NULL,
    version bigint NOT NULL,
    PRIMARY KEY (game, store, scope, key)
);
CREATE SEQUENCE entry_versions;
",
    // The values of a database from before times were kept count as written now.
    r#"
CREATE TABLE records (
    game bigint NOT NULL,
    ordered boolean NOT NULL,
    store text COLLATE "C" NOT NULL,
    scope text COLLATE "C" NOT NULL,
    key text COLLATE "C" NOT NULL,
    value bytea,
    version bigint NOT NULL,
    rank bigint,
    user_ids bigint[] NOT NULL,
    metadata bytea,
    created_ms bigint NOT NULL,
    updated_ms bigint NOT NULL,
    PRIMARY KEY (game, ordered, store, scope, key)
);
CREATE INDEX records_by_rank ON records (game, store, scope, rank, key) WHERE ordered;
CREATE INDEX records_removed ON records (updated_ms) WHERE value IS NULL;
CREATE TABLE old_versions (
    game bigint NOT NULL,
    ordered boolean NOT NULL,
    store text COLLATE "C" NOT NULL,
    scope text COLLATE "C" NOT NULL,
    key text COLLATE "C" NOT NULL,
    value bytea,
    version bigint NOT NULL,
    user_ids bigint[] NOT NULL,
    metadata bytea,
    created_ms bigint NOT NULL,
    updated_ms bigint NOT NULL,
    replaced_ms bigint NOT NULL,
    PRIMARY KEY (game, ordered, store, scope, key, version)
);
CREATE INDEX old_versions_by_age ON old_versions (replaced_ms);
INSERT INTO records (game, ordered, store, scope, key, value, version, user_ids, created_ms,
                     updated_ms)
    SELECT game, false, store, scope, key, value, version, '{}',
           (extract(epoch FROM now()) * 1000)::bigint,
           (extract(epoch FROM now()) * 1000)::bigint
    FROM entries;
DROP TABLE entries;
"#,
];

/// How long after the last time what has expired is removed again, by the clock of the
/// writes: an hour.
const SWEEP_MS: u64 = 60 * 60 * 1000;

/// A data store in a Postgres database, shared by every game server given the same
/// URL. It is `Send`. Dropping it carries out the requests already made, then stops
/// its thread, and waits for that.
pub struct PostgresDataStore {
    worker: StoreWorker<DataRequest>,
    place: String,
}

impl PostgresDataStore {
    /// Connects to the database at a URL and makes or updates the schema. Waits for
    /// that, so that a database that cannot be reached is an error here. The URL may
    /// carry Postgres options, such as `options[search_path]=game` to keep the
    /// tables in a schema of their own.
    pub fn connect(url: &str) -> Result<Self, DataError> {
        let options = parse_url(url).map_err(DataError::Failed)?;
        let place = describe(&options);
        let stopped = "the store's thread stopped";
        let worker = StoreWorker::open(THREAD, stopped, move |opened, requests| {
            run_on_pool(THREAD, options, "data", STEPS, opened, |runtime, pool| {
                let mut swept_ms = None;
                requests
                    .answer_each(|request| runtime.block_on(answer(pool, request, &mut swept_ms)));
            });
        })
        .map_err(|error| {
            let stopped = format!("cannot open {place}: {stopped}");
            DataError::Failed(not_opened(THREAD, stopped, error))
        })?;
        Ok(PostgresDataStore { worker, place })
    }

    /// Where the store is, without user or password.
    pub fn place(&self) -> &str {
        &self.place
    }
}

impl DataStore for PostgresDataStore {
    fn request(&mut self, request: DataRequest) -> RequestId {
        self.worker.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        self.worker.poll()
    }
}

/// Carries out a request in the time it is given. One whose connection fails is
/// answered `Failed`; the pool makes a new connection for the next, so the store
/// carries on once the database is back.
async fn answer(pool: &PgPool, request: DataRequest, swept_ms: &mut Option<u64>) -> DataResult {
    let now_ms = match &request {
        DataRequest::Set(_, write) | DataRequest::WriteIf { write, .. } => Some(write.now_ms),
        _ => None,
    };
    let due =
        now_ms.filter(|now| swept_ms.is_none_or(|swept| *now >= swept.saturating_add(SWEEP_MS)));
    let work = async {
        let result = carry_out(pool, request).await;
        if let Some(now_ms) = due {
            *swept_ms = Some(now_ms);
            sweep(pool, now_ms).await;
        }
        result
    };
    match tokio::time::timeout(crate::NETWORK_TIMEOUT, work).await {
        Ok(reply) => reply,
        Err(_) => Err(DataError::Failed(format!(
            "the database did not answer within {} seconds",
            crate::NETWORK_TIMEOUT.as_secs()
        ))),
    }
}

/// Removes what has expired. Nothing depends on it but the database's size, so a
/// failure is left for the next time. Rows another server works on are left to it.
async fn sweep(pool: &PgPool, now_ms: u64) {
    let before = now_ms.saturating_sub(KEPT_MS) as i64;
    for sql in [
        "DELETE FROM old_versions WHERE ctid = ANY (ARRAY(
             SELECT ctid FROM old_versions WHERE replaced_ms <= $1
             LIMIT 10000 FOR UPDATE SKIP LOCKED))",
        "DELETE FROM records WHERE ctid = ANY (ARRAY(
             SELECT ctid FROM records WHERE value IS NULL AND updated_ms <= $1
             LIMIT 10000 FOR UPDATE SKIP LOCKED))",
    ] {
        let _ = sqlx::query(sql).bind(before).execute(pool).await;
    }
}

/// The condition that picks one key; its five values are bound by [`on_key`].
macro_rules! where_key {
    () => {
        " WHERE game = $1 AND ordered = $2 AND store = $3 AND scope = $4 AND key = $5"
    };
}

type Query<'q> = sqlx::query::Query<'q, Postgres, PgArguments>;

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

fn number(row: &PgRow, column: &str) -> Result<u64, sqlx::Error> {
    Ok(row.try_get::<i64, _>(column)? as u64)
}

fn kept(row: PgRow) -> Result<Kept, sqlx::Error> {
    Ok(Kept {
        value: row.try_get("value")?,
        version: Version(number(&row, "version")?),
        info: Info {
            user_ids: row.try_get("user_ids")?,
            metadata: row.try_get("metadata")?,
            created_ms: number(&row, "created_ms")?,
            updated_ms: number(&row, "updated_ms")?,
        },
    })
}

fn failed(error: sqlx::Error) -> DataError {
    DataError::Failed(format!("the database failed: {}", plain(&error)))
}

async fn connection(pool: &PgPool) -> Result<sqlx::pool::PoolConnection<Postgres>, DataError> {
    pool.acquire().await.map_err(failed)
}

async fn carry_out(pool: &PgPool, request: DataRequest) -> DataResult {
    match request {
        DataRequest::Get(key) => latest(&mut *connection(pool).await?, &key)
            .await
            .map(|latest| DataReply::Got(latest.and_then(Kept::entry))),
        DataRequest::Set(key, write) => {
            return in_transaction(pool, &key, async |connection| {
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
            return in_transaction(pool, &key, async |connection| {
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
            return in_transaction(pool, &key, async |connection| {
                Ok(Ok(DataReply::Removed(
                    remove(connection, &key, now_ms).await?,
                )))
            })
            .await;
        }
        DataRequest::RemoveVersion { key, version } => {
            return in_transaction(pool, &key, async |connection| {
                let row = on_key(
                    concat!(
                        "DELETE FROM records",
                        where_key!(),
                        " AND version = $6 RETURNING *"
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
                                " AND version = $6 RETURNING *"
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
        } => version_where(&mut *connection(pool).await?, &key, now_ms, |query| {
            query.push(" AND version = ").push_bind(version.0 as i64);
        })
        .await
        .map(|(kept, _)| DataReply::Got(kept.and_then(Kept::entry))),
        DataRequest::GetVersionAt { key, at_ms, now_ms } => {
            version_where(&mut *connection(pool).await?, &key, now_ms, |query| {
                query.push(" AND updated_ms <= ").push_bind(at_ms as i64);
            })
            .await
            .map(|(kept, replaced_ms)| {
                let was_latest = replaced_ms.is_none_or(|replaced| replaced > at_ms);
                DataReply::Got(kept.filter(|_| was_latest).and_then(Kept::entry))
            })
        }
        DataRequest::ListVersions(list) => versions(&mut *connection(pool).await?, list)
            .await
            .map(DataReply::Versions),
        DataRequest::ListKeys(list) => keys(&mut *connection(pool).await?, list)
            .await
            .map(DataReply::Keys),
        DataRequest::ListStores(list) => stores(&mut *connection(pool).await?, list)
            .await
            .map(DataReply::Stores),
        DataRequest::Sorted(list) => sorted(&mut *connection(pool).await?, list)
            .await
            .map(DataReply::Sorted),
    }
    .map_err(failed)
}

/// Runs a step in a transaction that holds the lock of a key, so that what the step
/// reads of the key cannot change before it writes. Nothing the step did is kept
/// unless it succeeds.
async fn in_transaction(
    pool: &PgPool,
    key: &DataKey,
    step: impl AsyncFnOnce(&mut PgConnection) -> Result<DataResult, sqlx::Error>,
) -> DataResult {
    let result = async {
        let mut transaction = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!(
                "{}\n{}\n{}\n{}\n{}",
                key.game.0, key.ordered, key.store, key.scope, key.key
            ))
            .execute(&mut *transaction)
            .await?;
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

async fn latest(connection: &mut PgConnection, key: &DataKey) -> Result<Option<Kept>, sqlx::Error> {
    let row = on_key(concat!("SELECT * FROM records", where_key!()), key)
        .fetch_optional(&mut *connection)
        .await?;
    row.map(kept).transpose()
}

/// Puts a version in front of `before`, what the key's row holds now: a value, or
/// nothing for a removal. Must run in a write transaction.
async fn put(
    connection: &mut PgConnection,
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
                            created_ms, updated_ms, $6
                     FROM records",
                    where_key!()
                ),
                key,
            )
            .bind(now_ms as i64)
            .execute(&mut *connection)
            .await?;
        }
    }
    let version: i64 = on_key(
        "INSERT INTO records (game, ordered, store, scope, key, value, version, rank, user_ids,
             metadata, created_ms, updated_ms)
         VALUES ($1, $2, $3, $4, $5, $6, nextval('entry_versions'), $7, $8, $9, $10, $11)
         ON CONFLICT (game, ordered, store, scope, key) DO UPDATE SET
             value = excluded.value, version = excluded.version, rank = excluded.rank,
             user_ids = excluded.user_ids, metadata = excluded.metadata,
             created_ms = excluded.created_ms, updated_ms = excluded.updated_ms
         RETURNING version",
        key,
    )
    .bind(value)
    .bind(write.rank)
    .bind(&info.user_ids)
    .bind(info.metadata.as_deref())
    .bind(info.created_ms as i64)
    .bind(info.updated_ms as i64)
    .fetch_one(&mut *connection)
    .await?
    .try_get("version")?;
    Ok((Version(version as u64), info))
}

async fn store(
    connection: &mut PgConnection,
    key: &DataKey,
    before: Option<Kept>,
    mut write: Write,
) -> Result<DataReply, sqlx::Error> {
    let value = std::mem::take(&mut write.value);
    let (version, info) = put(connection, key, before, Some(value), write).await?;
    Ok(DataReply::Stored(version, info))
}

async fn remove(
    connection: &mut PgConnection,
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

type Asking = QueryBuilder<Postgres>;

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
        "SELECT value, version, user_ids, metadata, created_ms, updated_ms, NULL::bigint AS replaced_ms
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
    query.push(") AS kept WHERE true");
    query
}

/// The latest version of a key that a condition picks, and when it was replaced.
async fn version_where(
    connection: &mut PgConnection,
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
    connection: &mut PgConnection,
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
    query.push(" AND NOT ordered AND (value IS NOT NULL OR updated_ms > ");
    query.push_bind(now_ms.saturating_sub(KEPT_MS) as i64);
    query.push(")");
    query
}

/// Adds the part of a list that starts with a text and follows another.
fn in_part(query: &mut Asking, column: &str, prefix: String, after: Option<String>) {
    if !prefix.is_empty() {
        query.push(format!(" AND starts_with({column}, "));
        query.push_bind(prefix).push(")");
    }
    if let Some(after) = after {
        query.push(format!(" AND {column} > ")).push_bind(after);
    }
}

async fn keys(connection: &mut PgConnection, list: ListKeys) -> Result<Vec<String>, sqlx::Error> {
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
    connection: &mut PgConnection,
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
    connection: &mut PgConnection,
    list: Sorted,
) -> Result<Vec<(String, i64)>, sqlx::Error> {
    let mut query = QueryBuilder::new("SELECT key, rank FROM records WHERE ordered");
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
