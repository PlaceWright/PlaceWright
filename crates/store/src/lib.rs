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
//! The design is in `.claude/docs/core-design.md`, "The roles".

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::Duration;

use placewright_roles::{
    DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry, RequestId, Version,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{Connection, Row, SqliteConnection};

#[cfg(windows)]
mod dpapi;
mod key;
mod users;

pub use key::{guest_key, GuestKeyFile, KEY_FILE_NAME};
pub use users::{SqliteUserRecords, USERS_FILE_NAME};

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

/// How every file of this crate is opened: made if missing, in WAL mode with full
/// sync, waiting up to [`BUSY_TIMEOUT`] for another connection's write.
fn connect_options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(BUSY_TIMEOUT)
}

/// A data store kept in one SQLite file.
///
/// It is `Send`, so a game server that runs on a thread of its own can be given
/// one. Dropping it carries out the requests already made, then stops its thread and
/// closes the file, and waits for all of that.
pub struct SqliteDataStore {
    /// The way to the store's thread; `None` only while the store is dropped.
    requests: Option<Sender<(RequestId, DataRequest)>>,
    replies: Receiver<(RequestId, DataResult)>,
    thread: Option<JoinHandle<()>>,
    /// The requests not answered yet, oldest first.
    waiting: VecDeque<RequestId>,
    /// The last request id given out.
    last_request: u64,
    path: PathBuf,
}

impl SqliteDataStore {
    /// Opens the store in a file, making the file and its schema if they are not
    /// there. The folder must exist. This waits for the file to be open, so that a
    /// file that cannot be used is an error here and not in every reply.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path = path.as_ref().to_owned();
        let options = connect_options(&path);
        let (requests, for_thread) = mpsc::channel();
        let (from_thread, replies) = mpsc::channel();
        let (opened, was_opened) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("placewright-store".to_owned())
            .spawn(move || serve(&options, &opened, &for_thread, &from_thread))
            .map_err(|error| failed("cannot start the store's thread", error))?;
        let cannot_open =
            |why: String| DataError::Failed(format!("cannot open `{}`: {why}", path.display()));
        match was_opened.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Err(cannot_open(why)),
            Err(_) => return Err(cannot_open("the store's thread stopped".to_owned())),
        }
        Ok(SqliteDataStore {
            requests: Some(requests),
            replies,
            thread: Some(thread),
            waiting: VecDeque::new(),
            last_request: 0,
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
}

impl DataStore for SqliteDataStore {
    fn request(&mut self, request: DataRequest) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.waiting.push_back(id);
        if let Some(requests) = &self.requests {
            // If the thread is gone the next poll finds that out and answers.
            let _ = requests.send((id, request));
        }
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        let mut arrived = Vec::new();
        loop {
            match self.replies.try_recv() {
                Ok((id, reply)) => {
                    // The thread answers in the order asked, so this is the front.
                    self.waiting.retain(|waiting| *waiting != id);
                    arrived.push((id, reply));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // The thread is gone: nothing still waited for will be done.
                    arrived.extend(self.waiting.drain(..).map(|id| {
                        let why = "the store's thread stopped".to_owned();
                        (id, Err(DataError::Failed(why)))
                    }));
                    break;
                }
            }
        }
        arrived
    }
}

impl Drop for SqliteDataStore {
    fn drop(&mut self) {
        // With the sender gone the thread carries out what is queued, then ends.
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The store's thread: opens the file and says how that went, then carries out each
/// request in turn until the store is dropped, and closes the file.
fn serve(
    options: &SqliteConnectOptions,
    opened: &Sender<Result<(), String>>,
    requests: &Receiver<(RequestId, DataRequest)>,
    replies: &Sender<(RequestId, DataResult)>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = opened.send(Err(format!("cannot start the runtime: {error}")));
            return;
        }
    };
    let connection = runtime.block_on(async {
        let mut connection = SqliteConnection::connect_with(options).await?;
        create_schema(&mut connection).await?;
        Ok::<_, sqlx::Error>(connection)
    });
    let mut connection = match connection {
        Ok(connection) => connection,
        Err(error) => {
            let _ = opened.send(Err(error.to_string()));
            return;
        }
    };
    let _ = opened.send(Ok(()));
    while let Ok((id, request)) = requests.recv() {
        let reply = runtime.block_on(carry_out(&mut connection, request));
        // Nobody hears the reply while the store is dropped; the work is still done.
        let _ = replies.send((id, reply));
    }
    let _ = runtime.block_on(connection.close());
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
