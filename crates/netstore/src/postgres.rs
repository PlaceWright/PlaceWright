//! The data store in Postgres.
//!
//! How each request is carried out on the tables is in `placewright-datasql`, which the
//! SQLite store shares.
//!
//! Every write is a transaction that starts by taking an advisory lock on its key. So
//! of two servers that write one key at once, the second waits until the first has
//! committed, and then reads what the first left: of two checked writes from the same
//! version, on any machines, one wins. A key that is absent has no row to lock, which
//! is why the lock is not the row's.

use std::time::Duration;

use placewright_datasql::{carry_out, expired_ms, written_key, Bound, Query, Sweep, Tables};
use placewright_native::worker::StoreWorker;
use placewright_roles::{DataError, DataKey, DataRequest, DataResult, DataStore, Info, RequestId};
use sqlx::postgres::{PgArguments, PgPool, PgRow};
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Row};

use crate::migrate::{describe, parse_url, plain, run_on_pool, wait_of};
use crate::{not_opened, NETWORK_TIMEOUT};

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
        Self::connect_within(url, NETWORK_TIMEOUT)
    }

    /// As [`connect`](Self::connect), waiting at most `wait` in place of
    /// [`NETWORK_TIMEOUT`], here and in each request.
    pub fn connect_within(url: &str, wait: Duration) -> Result<Self, DataError> {
        let options = parse_url(url).map_err(DataError::Failed)?;
        let place = describe(&options);
        let stopped = "the store's thread stopped";
        let worker = StoreWorker::open(THREAD, stopped, move |opened, requests| {
            run_on_pool(
                THREAD,
                options,
                wait,
                "data",
                STEPS,
                opened,
                |runtime, pool| {
                    let mut sweeps = Sweep::default();
                    requests.answer_each(|request| {
                        runtime.block_on(answer(pool, request, &mut sweeps))
                    });
                },
            );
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
async fn answer(pool: &PgPool, request: DataRequest, sweeps: &mut Sweep) -> DataResult {
    let wait = wait_of(pool);
    let due = sweeps.due(&request);
    let work = async {
        let result = match written_key(&request).map(lock_name) {
            Some(lock) => in_transaction(pool, &lock, request).await,
            None => read(pool, request).await,
        };
        if let Some(now_ms) = due {
            sweeps.swept(now_ms);
            sweep(pool, now_ms).await;
        }
        result
    };
    match tokio::time::timeout(wait, work).await {
        Ok(result) => result.map_err(|error| {
            DataError::Failed(format!("the database failed: {}", plain(&error, wait)))
        })?,
        Err(_) => Err(DataError::Failed(format!(
            "the database did not answer within {} seconds",
            wait.as_secs_f64()
        ))),
    }
}

/// Removes what has expired. Nothing depends on it but the database's size, so a
/// failure is left for the next time. Rows another server works on are left to it.
async fn sweep(pool: &PgPool, now_ms: u64) {
    for sql in [
        "DELETE FROM old_versions WHERE ctid = ANY (ARRAY(
             SELECT ctid FROM old_versions WHERE replaced_ms <= $1
             LIMIT 10000 FOR UPDATE SKIP LOCKED))",
        "DELETE FROM records WHERE ctid = ANY (ARRAY(
             SELECT ctid FROM records WHERE value IS NULL AND updated_ms <= $1
             LIMIT 10000 FOR UPDATE SKIP LOCKED))",
    ] {
        let expired = expired_ms(now_ms);
        let _ = sqlx::query(sql).bind(expired).execute(pool).await;
    }
}

async fn read(pool: &PgPool, request: DataRequest) -> Result<DataResult, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    carry_out(&mut InDatabase(&mut connection), request).await
}

/// A key's name for its advisory lock.
fn lock_name(key: &DataKey) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}",
        key.game.0, key.ordered, key.store, key.scope, key.key
    )
}

/// Carries out a write in a transaction that holds its key's lock, so that what it
/// reads of the key cannot change before it writes. Nothing it did is kept unless it
/// succeeds.
async fn in_transaction(
    pool: &PgPool,
    lock: &str,
    request: DataRequest,
) -> Result<DataResult, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock)
        .execute(&mut *transaction)
        .await?;
    let result = carry_out(&mut InDatabase(&mut transaction), request).await?;
    if result.is_ok() {
        transaction.commit().await?;
    } else {
        transaction.rollback().await?;
    }
    Ok(result)
}

/// The tables of a database, on one of the pool's connections.
struct InDatabase<'c>(&'c mut PgConnection);

fn ready(query: Query) -> sqlx::query::Query<'static, Postgres, PgArguments> {
    let (sql, bound) = query.into_parts();
    let query = sqlx::query(AssertSqlSafe(sql));
    bound.into_iter().fold(query, |query, value| match value {
        Bound::Number(number) => query.bind(number),
        Bound::Flag(flag) => query.bind(flag),
        Bound::Text(text) => query.bind(text),
    })
}

impl Tables for InDatabase<'_> {
    type Row = PgRow;
    type Error = sqlx::Error;

    const ORDERED: &'static str = "ordered";
    const STANDARD: &'static str = "NOT ordered";

    async fn rows(&mut self, query: Query) -> Result<Vec<PgRow>, sqlx::Error> {
        ready(query).fetch_all(&mut *self.0).await
    }

    async fn run(&mut self, query: Query) -> Result<(), sqlx::Error> {
        ready(query).execute(&mut *self.0).await.map(drop)
    }

    async fn write(
        &mut self,
        key: &DataKey,
        value: Option<Vec<u8>>,
        rank: Option<i64>,
        info: &Info,
    ) -> Result<i64, sqlx::Error> {
        sqlx::query(
            "INSERT INTO records (game, ordered, store, scope, key, value, version, rank,
                 user_ids, metadata, created_ms, updated_ms)
             VALUES ($1, $2, $3, $4, $5, $6, nextval('entry_versions'), $7, $8, $9, $10, $11)
             ON CONFLICT (game, ordered, store, scope, key) DO UPDATE SET
                 value = excluded.value, version = excluded.version, rank = excluded.rank,
                 user_ids = excluded.user_ids, metadata = excluded.metadata,
                 created_ms = excluded.created_ms, updated_ms = excluded.updated_ms
             RETURNING version",
        )
        .bind(key.game.0 as i64)
        .bind(key.ordered)
        .bind(&key.store)
        .bind(&key.scope)
        .bind(&key.key)
        .bind(value)
        .bind(rank)
        .bind(&info.user_ids)
        .bind(info.metadata.as_deref())
        .bind(info.created_ms as i64)
        .bind(info.updated_ms as i64)
        .fetch_one(&mut *self.0)
        .await?
        .try_get("version")
    }

    fn starts_with(query: &mut Query, column: &str, prefix: &str) {
        query.push("starts_with(").push(column).push(", ");
        query.bind(prefix).push(")");
    }

    fn number(row: &PgRow, column: &str) -> Result<i64, sqlx::Error> {
        row.try_get(column)
    }

    fn maybe_number(row: &PgRow, column: &str) -> Result<Option<i64>, sqlx::Error> {
        row.try_get(column)
    }

    fn text(row: &PgRow, column: &str) -> Result<String, sqlx::Error> {
        row.try_get(column)
    }

    fn bytes<'r>(row: &'r PgRow, column: &str) -> Result<Option<&'r [u8]>, sqlx::Error> {
        row.try_get(column)
    }

    fn user_ids(row: &PgRow) -> Result<Vec<i64>, sqlx::Error> {
        row.try_get("user_ids")
    }
}
