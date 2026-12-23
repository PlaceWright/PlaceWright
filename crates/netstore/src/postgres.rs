//! The data store in Postgres.
//!
//! Every write is one statement, run at Postgres's default isolation, read
//! committed. A checked write names the version it expects in the statement's own
//! condition: when two servers write the same key at once, the second waits on the
//! row the first has locked, and once the first commits Postgres checks the
//! condition again against the row as it is now, finds another version, and writes
//! nothing. A checked write to an absent key is an insert that does nothing if the
//! key is there, which the primary key settles the same way. So of two checked
//! writes from the same version, on any machines, one wins.

use placewright_roles::native::worker::StoreWorker;
use placewright_roles::{
    DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry, RequestId, Version,
};
use sqlx::postgres::{PgPool, PgRow};
use sqlx::Row;

use crate::migrate::{describe, parse_url, plain, run_on_pool};
use crate::not_opened;

/// The name of the store's thread.
const THREAD: &str = "placewright-postgres";

/// The data store's schema, one step a version. Versions come from one sequence for
/// every key, so a version is never given twice, even after a removal: a sequence
/// never hands out a number again, even when the transaction that took it is
/// undone.
const STEPS: &[&str] = &["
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
"];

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
                requests.answer_each(|request| runtime.block_on(answer(pool, request)));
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
async fn answer(pool: &PgPool, request: DataRequest) -> DataResult {
    match tokio::time::timeout(crate::NETWORK_TIMEOUT, carry_out(pool, request)).await {
        Ok(reply) => reply,
        Err(_) => Err(DataError::Failed(format!(
            "the database did not answer within {} seconds",
            crate::NETWORK_TIMEOUT.as_secs()
        ))),
    }
}

/// The condition that picks one key, on a query's first four parameters.
macro_rules! where_key {
    () => {
        "game = $1 AND store = $2 AND scope = $3 AND key = $4"
    };
}

/// A query on one key, its first four parameters bound.
fn on_key<'q>(
    sql: &'static str,
    key: &'q DataKey,
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    sqlx::query(sql)
        .bind(key.game.0 as i64)
        .bind(&key.store)
        .bind(&key.scope)
        .bind(&key.key)
}

fn entry(row: &PgRow) -> Result<Entry, sqlx::Error> {
    let version: i64 = row.try_get("version")?;
    Ok(Entry {
        value: row.try_get("value")?,
        version: Version(version as u64),
    })
}

fn version(row: &PgRow) -> Result<Version, sqlx::Error> {
    let version: i64 = row.try_get("version")?;
    Ok(Version(version as u64))
}

async fn read(pool: &PgPool, key: &DataKey) -> Result<Option<Entry>, sqlx::Error> {
    let sql = concat!("SELECT value, version FROM entries WHERE ", where_key!());
    let row = on_key(sql, key).fetch_optional(pool).await?;
    row.as_ref().map(entry).transpose()
}

async fn carry_out(pool: &PgPool, request: DataRequest) -> DataResult {
    let failed =
        |error: sqlx::Error| DataError::Failed(format!("the database failed: {}", plain(&error)));
    match request {
        DataRequest::Get(key) => read(pool, &key).await.map(DataReply::Got).map_err(failed),
        DataRequest::Set(key, value) => {
            let row = on_key(
                "INSERT INTO entries (game, store, scope, key, value, version)
                 VALUES ($1, $2, $3, $4, $5, nextval('entry_versions'))
                 ON CONFLICT (game, store, scope, key)
                 DO UPDATE SET value = excluded.value, version = excluded.version
                 RETURNING version",
                &key,
            )
            .bind(value)
            .fetch_one(pool)
            .await
            .map_err(failed)?;
            Ok(DataReply::Stored(version(&row).map_err(failed)?))
        }
        DataRequest::Remove(key) => {
            let sql = concat!(
                "DELETE FROM entries WHERE ",
                where_key!(),
                " RETURNING value, version"
            );
            let row = on_key(sql, &key)
                .fetch_optional(pool)
                .await
                .map_err(failed)?;
            Ok(DataReply::Removed(
                row.as_ref().map(entry).transpose().map_err(failed)?,
            ))
        }
        DataRequest::WriteIf {
            key,
            expected,
            value,
        } => {
            let written = write_if(pool, &key, expected, value)
                .await
                .map_err(failed)?;
            match written {
                Some(version) => Ok(DataReply::Written(version)),
                // What is there now, read after the write found it changed.
                None => Err(DataError::Conflict(read(pool, &key).await.map_err(failed)?)),
            }
        }
    }
}

/// The checked write as one statement. `Some` with the outcome if it was carried
/// out, `None` if the key was not at the expected version.
async fn write_if(
    pool: &PgPool,
    key: &DataKey,
    expected: Option<Version>,
    value: Option<Vec<u8>>,
) -> Result<Option<Option<Version>>, sqlx::Error> {
    let expected = expected.map(|version| version.0 as i64);
    Ok(match (expected, value) {
        (Some(expected), Some(value)) => {
            let sql = concat!(
                "UPDATE entries SET value = $5, version = nextval('entry_versions') WHERE ",
                where_key!(),
                " AND version = $6 RETURNING version"
            );
            let row = on_key(sql, key)
                .bind(value)
                .bind(expected)
                .fetch_optional(pool)
                .await?;
            row.as_ref().map(version).transpose()?.map(Some)
        }
        (None, Some(value)) => {
            let row = on_key(
                "INSERT INTO entries (game, store, scope, key, value, version)
                 VALUES ($1, $2, $3, $4, $5, nextval('entry_versions'))
                 ON CONFLICT (game, store, scope, key) DO NOTHING
                 RETURNING version",
                key,
            )
            .bind(value)
            .fetch_optional(pool)
            .await?;
            row.as_ref().map(version).transpose()?.map(Some)
        }
        (Some(expected), None) => {
            let sql = concat!(
                "DELETE FROM entries WHERE ",
                where_key!(),
                " AND version = $5 RETURNING version"
            );
            let row = on_key(sql, key).bind(expected).fetch_optional(pool).await?;
            row.map(|_| None)
        }
        // Removing a key expected absent: done if it is absent.
        (None, None) => match read(pool, key).await? {
            None => Some(None),
            Some(_) => None,
        },
    })
}
