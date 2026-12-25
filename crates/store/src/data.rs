//! The data store's tables in SQLite. How each request is carried out on them is in
//! `placewright-datasql`, which the Postgres store shares.

use placewright_datasql::{carry_out, expired_ms, written_key, Bound, Query, Sweep, Tables};
use placewright_roles::{DataError, DataKey, DataRequest, DataResult, Info};
use sqlx::sqlite::{SqliteArguments, SqliteRow};
use sqlx::{AssertSqlSafe, Connection, Row, Sqlite, SqliteConnection};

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

/// Carries out requests on one open file.
#[derive(Default)]
pub(crate) struct Records {
    sweeps: Sweep,
}

impl Records {
    pub(crate) async fn carry_out(
        &mut self,
        connection: &mut SqliteConnection,
        request: DataRequest,
    ) -> DataResult {
        if let Some(now_ms) = self.sweeps.due(&request) {
            self.sweeps.swept(now_ms);
            sweep(connection, now_ms).await;
        }
        let result = if written_key(&request).is_some() {
            in_transaction(connection, request).await
        } else {
            carry_out(&mut InFile(connection), request).await
        };
        result.map_err(|error| DataError::Failed(format!("the database failed: {error}")))?
    }
}

/// Removes what has expired. Nothing depends on it but the file's size, so a failure is
/// left for the next time.
async fn sweep(connection: &mut SqliteConnection, now_ms: u64) {
    for sql in [
        "DELETE FROM old_versions WHERE replaced_ms <= ?",
        "DELETE FROM records WHERE value IS NULL AND updated_ms <= ?",
    ] {
        let _ = sqlx::query(sql)
            .bind(expired_ms(now_ms))
            .execute(&mut *connection)
            .await;
    }
}

/// Carries out a write in a transaction that takes the file's write lock at once, so
/// that what it reads cannot change before it writes. Nothing it did is kept unless it
/// succeeds.
async fn in_transaction(
    connection: &mut SqliteConnection,
    request: DataRequest,
) -> Result<DataResult, sqlx::Error> {
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    let result = carry_out(&mut InFile(&mut transaction), request).await?;
    if result.is_ok() {
        transaction.commit().await?;
    } else {
        transaction.rollback().await?;
    }
    Ok(result)
}

/// The tables of an open file.
struct InFile<'c>(&'c mut SqliteConnection);

fn ready(query: Query) -> sqlx::query::Query<'static, Sqlite, SqliteArguments> {
    let (sql, bound) = query.into_parts();
    let query = sqlx::query(AssertSqlSafe(sql));
    bound.into_iter().fold(query, |query, value| match value {
        Bound::Number(number) => query.bind(number),
        Bound::Flag(flag) => query.bind(flag),
        Bound::Text(text) => query.bind(text),
    })
}

impl Tables for InFile<'_> {
    type Row = SqliteRow;
    type Error = sqlx::Error;

    // Written as the partial index has it, or SQLite does not use the index.
    const ORDERED: &'static str = "ordered = 1";
    const STANDARD: &'static str = "ordered = 0";

    async fn rows(&mut self, query: Query) -> Result<Vec<SqliteRow>, sqlx::Error> {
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
        let version: i64 =
            sqlx::query("UPDATE versions SET last = last + 1 WHERE id = 0 RETURNING last")
                .fetch_one(&mut *self.0)
                .await?
                .try_get(0)?;
        let user_ids: Vec<String> = info.user_ids.iter().map(i64::to_string).collect();
        sqlx::query(
            "INSERT OR REPLACE INTO records (game, ordered, store, scope, key, value, version,
                 rank, user_ids, metadata, created_ms, updated_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(key.game.0 as i64)
        .bind(key.ordered)
        .bind(&key.store)
        .bind(&key.scope)
        .bind(&key.key)
        .bind(value)
        .bind(version)
        .bind(rank)
        .bind(user_ids.join(","))
        .bind(info.metadata.clone())
        .bind(info.created_ms as i64)
        .bind(info.updated_ms as i64)
        .execute(&mut *self.0)
        .await?;
        Ok(version)
    }

    // SQLite compares text by its bytes.
    fn starts_with(query: &mut Query, column: &str, prefix: &str) {
        query.push("substr(").push(column).push(", 1, length(");
        query.bind(prefix).push(")) = ").bind(prefix);
    }

    fn number(row: &SqliteRow, column: &str) -> Result<i64, sqlx::Error> {
        row.try_get(column)
    }

    fn maybe_number(row: &SqliteRow, column: &str) -> Result<Option<i64>, sqlx::Error> {
        row.try_get(column)
    }

    fn text(row: &SqliteRow, column: &str) -> Result<String, sqlx::Error> {
        row.try_get(column)
    }

    fn bytes<'r>(row: &'r SqliteRow, column: &str) -> Result<Option<&'r [u8]>, sqlx::Error> {
        row.try_get(column)
    }

    /// They are kept as a list with commas between.
    fn user_ids(row: &SqliteRow) -> Result<Vec<i64>, sqlx::Error> {
        let user_ids: &str = row.try_get("user_ids")?;
        let user_ids = user_ids.split(',').filter(|id| !id.is_empty());
        Ok(user_ids.filter_map(|id| id.parse().ok()).collect())
    }
}
