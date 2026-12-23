//! The data store in a SQLite file, through `sqlx`; the identity role's user records
//! in another; and a native client's guest key in a file.
//!
//! This crate is native only: it uses files and threads, and the browser client
//! links none of it. It touches the disk only at the database files and the key file
//! it is given and the files SQLite keeps beside them.
//!
//! Nothing a [`DataStore`] does may wait, and a query does, so each store has a
//! thread of its own that owns a current-thread `tokio` runtime and the connection.
//! A request crosses to it on a channel and its reply comes back on another, for the
//! next `poll` to hand out. The store itself never touches `tokio`, so it may be
//! used from inside a runtime as well as outside one.
//!
//! The design is in `.claude/docs/design/data-store.md`.

use std::path::{Path, PathBuf};

use placewright_roles::native::files::make_folder;
use placewright_roles::native::worker::StoreWorker;
use placewright_roles::{
    DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry, RequestId, Version,
};
use sqlx::{Connection, Row, SqliteConnection};

#[cfg(windows)]
mod dpapi;
mod key;
mod sqlite;
mod users;

pub use key::{guest_key, GuestKeyFile, KEY_FILE_NAME};
pub use users::{SqliteUserRecords, USERS_FILE_NAME};

use sqlite::{not_opened, run_on_file, Schema};

/// The file name of the data store in a save folder.
pub const FILE_NAME: &str = "data.sqlite";

/// Every key of every game, and the one counter that gives out versions, so that a
/// version is never given twice to any key, even after a removal.
const SCHEMA: Schema = Schema {
    version: 1,
    sql: "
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
};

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

/// Where a place opened from a file saves when no folder is given:
/// `PlaceWright/<place file name>`, without its extension, in the user's own
/// application data.
pub fn place_save_folder(place: &str) -> Result<PathBuf, String> {
    let name = Path::new(place).file_stem().unwrap_or_default();
    save_folder(Path::new("PlaceWright").join(name))
        .ok_or_else(|| "there is no folder to save in: give one with `--save`".to_owned())
}

/// A data store kept in one SQLite file.
///
/// It is `Send`, so a game server that runs on a thread of its own can be given
/// one. Dropping it carries out the requests already made, then stops its thread and
/// closes the file, and waits for all of that.
pub struct SqliteDataStore {
    worker: StoreWorker<DataRequest>,
    path: PathBuf,
}

impl SqliteDataStore {
    /// Opens the store in a file, making the file and its schema if they are not
    /// there. The folder must exist. This waits for the file to be open, so that a
    /// file that cannot be used is an error here and not in every reply.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path = path.as_ref().to_owned();
        let in_thread = path.clone();
        let stopped = "the store's thread stopped";
        let worker = StoreWorker::open("placewright-store", stopped, move |opened, requests| {
            run_on_file(&in_thread, &SCHEMA, opened, |runtime, connection| {
                requests.answer_each(|request| runtime.block_on(carry_out(connection, request)));
            });
        })
        .map_err(|error| {
            DataError::Failed(not_opened(&path, "the store's thread", stopped, error))
        })?;
        Ok(SqliteDataStore { worker, path })
    }

    /// Opens the store in its file in a save folder, making the folder if it is not
    /// there.
    pub fn open_in(folder: impl AsRef<Path>) -> Result<Self, DataError> {
        let folder = folder.as_ref();
        make_folder(folder).map_err(DataError::Failed)?;
        Self::open(folder.join(FILE_NAME))
    }

    /// The file the store is kept in.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl DataStore for SqliteDataStore {
    fn request(&mut self, request: DataRequest) -> RequestId {
        self.worker.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        self.worker.poll()
    }
}

async fn carry_out(connection: &mut SqliteConnection, request: DataRequest) -> DataResult {
    match request {
        DataRequest::Get(key) => read(connection, &key)
            .await
            .map(DataReply::Got)
            .map_err(|error| failed("the database failed", error)),
        DataRequest::Set(key, value) => {
            write(connection, async |connection| {
                Ok(Ok(DataReply::Stored(store(connection, &key, value).await?)))
            })
            .await
        }
        DataRequest::Remove(key) => {
            write(connection, async |connection| {
                let old = read(connection, &key).await?;
                if old.is_some() {
                    delete(connection, &key).await?;
                }
                Ok(Ok(DataReply::Removed(old)))
            })
            .await
        }
        DataRequest::WriteIf {
            key,
            expected,
            value,
        } => {
            write(connection, async |connection| {
                let current = read(connection, &key).await?;
                if current.as_ref().map(|entry| entry.version) != expected {
                    return Ok(Err(DataError::Conflict(current)));
                }
                Ok(Ok(DataReply::Written(match value {
                    Some(value) => Some(store(connection, &key, value).await?),
                    None => {
                        delete(connection, &key).await?;
                        None
                    }
                })))
            })
            .await
        }
    }
}

/// Runs a step in a write transaction, which takes the file's write lock at once so
/// that what the step reads cannot change before it writes. Nothing the step did is
/// kept unless it succeeds.
async fn write(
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
    result
        .await
        .map_err(|error| failed("the database failed", error))?
}

fn failed(what: &str, error: impl std::fmt::Display) -> DataError {
    DataError::Failed(format!("{what}: {error}"))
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
