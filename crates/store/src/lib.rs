//! The data store in a SQLite file, through `sqlx`.
//!
//! This crate is server-side only: it uses files and threads, and nothing the client
//! links may depend on it. It touches the disk only at the database file it is given
//! and the files SQLite keeps beside it.
//!
//! [`DataStore`] is synchronous and `sqlx` is async, so the store owns a
//! current-thread `tokio` runtime and blocks on it for each call. SQLite itself runs
//! on the worker thread `sqlx` gives each connection. A caller that already runs on
//! `tokio` must not call the store from inside its runtime: `block_on` panics there.
//!
//! The design is in `.claude/docs/core-design.md`, "The roles".

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use placewright_roles::{DataError, DataKey, DataStore, Entry, Version};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{Connection, Row, SqliteConnection};
use tokio::runtime::Runtime;

/// The file name of the data store in a save folder.
pub const FILE_NAME: &str = "data.sqlite";

/// The schema this code writes, kept in SQLite's `user_version`.
const SCHEMA_VERSION: i64 = 1;

/// Every key of every game, and the one counter that gives out versions, so that a
/// version is never given twice to any key, even after a removal.
const SCHEMA: &str = "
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
";

/// How long a write waits for another connection's write to the same file to end.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The folder a game named `name` saves in, in the user's own application data:
/// `%APPDATA%` on Windows, `~/Library/Application Support` on macOS, and
/// `$XDG_DATA_HOME` or `~/.local/share` elsewhere. `None` if the platform does not
/// say where that is.
pub fn save_folder(name: impl AsRef<Path>) -> Option<PathBuf> {
    let from = |var: &str| std::env::var_os(var).filter(|value| !value.is_empty());
    let base = if cfg!(windows) {
        PathBuf::from(from("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(from("HOME")?).join("Library/Application Support")
    } else {
        match from("XDG_DATA_HOME") {
            Some(data) => PathBuf::from(data),
            None => PathBuf::from(from("HOME")?).join(".local/share"),
        }
    };
    Some(base.join(name))
}

/// A data store kept in one SQLite file.
pub struct SqliteDataStore {
    runtime: Runtime,
    /// One connection, so the calls of one store are one after another.
    connection: RefCell<SqliteConnection>,
    path: PathBuf,
}

impl SqliteDataStore {
    /// Opens the store in a file, making the file and its schema if they are not
    /// there. The folder must exist.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path = path.as_ref().to_owned();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|error| failed("cannot start the runtime", error))?;
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .busy_timeout(BUSY_TIMEOUT);
        let connection = runtime.block_on(async {
            let mut connection = SqliteConnection::connect_with(&options).await?;
            create_schema(&mut connection).await?;
            Ok::<_, sqlx::Error>(connection)
        });
        let connection = connection.map_err(|error| {
            DataError::Failed(format!("cannot open `{}`: {error}", path.display()))
        })?;
        Ok(SqliteDataStore {
            runtime,
            connection: RefCell::new(connection),
            path,
        })
    }

    /// Opens the store in its file in a save folder, making the folder if it is not
    /// there.
    pub fn open_in(folder: impl AsRef<Path>) -> Result<Self, DataError> {
        let folder = folder.as_ref();
        std::fs::create_dir_all(folder).map_err(|error| {
            DataError::Failed(format!("cannot make `{}`: {error}", folder.display()))
        })?;
        Self::open(folder.join(FILE_NAME))
    }

    /// The file the store is kept in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Runs one step against the connection, waiting for it to finish.
    fn run<T>(
        &self,
        step: impl AsyncFnOnce(&mut SqliteConnection) -> Result<T, sqlx::Error>,
    ) -> Result<T, DataError> {
        let mut connection = self.connection.borrow_mut();
        self.runtime
            .block_on(step(&mut connection))
            .map_err(|error| failed("the database failed", error))
    }

    /// Runs a step in a write transaction, which takes the file's write lock at once
    /// so that what the step reads cannot change before it writes. Nothing the step
    /// did is kept unless it succeeds.
    fn write<T>(
        &self,
        step: impl AsyncFnOnce(&mut SqliteConnection) -> Result<Result<T, DataError>, sqlx::Error>,
    ) -> Result<T, DataError> {
        let result = self.run(async |connection| {
            let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
            let result = step(&mut transaction).await?;
            if result.is_ok() {
                transaction.commit().await?;
            } else {
                transaction.rollback().await?;
            }
            Ok(result)
        });
        result?
    }
}

impl DataStore for SqliteDataStore {
    fn get(&self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        self.run(async |connection| read(connection, key).await)
    }

    fn set(&mut self, key: &DataKey, value: Vec<u8>) -> Result<Version, DataError> {
        self.write(async |connection| Ok(Ok(store(connection, key, value).await?)))
    }

    fn remove(&mut self, key: &DataKey) -> Result<Option<Entry>, DataError> {
        self.write(async |connection| {
            let old = read(connection, key).await?;
            if old.is_some() {
                delete(connection, key).await?;
            }
            Ok(Ok(old))
        })
    }

    fn write_if(
        &mut self,
        key: &DataKey,
        expected: Option<Version>,
        value: Option<Vec<u8>>,
    ) -> Result<Option<Version>, DataError> {
        self.write(async |connection| {
            let current = read(connection, key).await?;
            if current.as_ref().map(|entry| entry.version) != expected {
                return Ok(Err(DataError::Conflict(current)));
            }
            Ok(Ok(match value {
                Some(value) => Some(store(connection, key, value).await?),
                None => {
                    delete(connection, key).await?;
                    None
                }
            }))
        })
    }
}

fn failed(what: &str, error: impl std::fmt::Display) -> DataError {
    DataError::Failed(format!("{what}: {error}"))
}

/// Makes the schema in a new file, and refuses a file written by a newer schema.
async fn create_schema(connection: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    let found: i64 = sqlx::query("PRAGMA user_version")
        .fetch_one(&mut *connection)
        .await?
        .try_get(0)?;
    if found > SCHEMA_VERSION {
        return Err(sqlx::Error::Protocol(format!(
            "the file's schema is version {found}, newer than this program's {SCHEMA_VERSION}"
        )));
    }
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::raw_sql(SCHEMA).execute(&mut *transaction).await?;
    transaction.commit().await
}

/// SQLite's integers are signed, so a game id is kept as the signed number with the
/// same bits: every id still has a row key of its own.
fn game(key: &DataKey) -> i64 {
    key.game.0 as i64
}

async fn read(
    connection: &mut SqliteConnection,
    key: &DataKey,
) -> Result<Option<Entry>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT value, version FROM entries WHERE game = ? AND store = ? AND scope = ? AND key = ?",
    )
    .bind(game(key))
    .bind(&key.store)
    .bind(&key.scope)
    .bind(&key.key)
    .fetch_optional(&mut *connection)
    .await?;
    row.map(|row| {
        let version: i64 = row.try_get("version")?;
        Ok(Entry {
            value: row.try_get("value")?,
            version: Version(version as u64),
        })
    })
    .transpose()
}

/// Writes a value with the next version. Must run in a write transaction.
async fn store(
    connection: &mut SqliteConnection,
    key: &DataKey,
    value: Vec<u8>,
) -> Result<Version, sqlx::Error> {
    let version: i64 =
        sqlx::query("UPDATE versions SET last = last + 1 WHERE id = 0 RETURNING last")
            .fetch_one(&mut *connection)
            .await?
            .try_get(0)?;
    sqlx::query(
        "INSERT INTO entries (game, store, scope, key, value, version) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (game, store, scope, key)
         DO UPDATE SET value = excluded.value, version = excluded.version",
    )
    .bind(game(key))
    .bind(&key.store)
    .bind(&key.scope)
    .bind(&key.key)
    .bind(value)
    .bind(version)
    .execute(&mut *connection)
    .await?;
    Ok(Version(version as u64))
}

async fn delete(connection: &mut SqliteConnection, key: &DataKey) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM entries WHERE game = ? AND store = ? AND scope = ? AND key = ?")
        .bind(game(key))
        .bind(&key.store)
        .bind(&key.scope)
        .bind(&key.key)
        .execute(&mut *connection)
        .await?;
    Ok(())
}
