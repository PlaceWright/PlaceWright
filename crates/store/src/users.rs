//! The identity role's user records in a SQLite file of their own.
//!
//! [`UserRecords`] is asked only at login, never in a game's frame, so a call waits
//! for its answer. The waiting is here, behind the trait: the store has a thread of
//! its own that owns a current-thread `tokio` runtime and the connection, as the data
//! store does, so a caller inside a runtime of its own can use it too (from a thread
//! where blocking is allowed).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use placewright_roles::{Credential, UserId, UserRecord, UserRecords};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, Row, SqliteConnection};

use crate::connect_options;

/// The file name of the user records in a folder.
pub const USERS_FILE_NAME: &str = "users.sqlite";

/// The schema this code writes, kept in SQLite's `user_version`.
const SCHEMA_VERSION: i64 = 1;

/// Every user, and every credential attached to one. `AUTOINCREMENT` makes SQLite
/// never give an id twice, even after the user with the highest is removed.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    display_name TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS credentials (
    kind TEXT NOT NULL,
    id BLOB NOT NULL,
    user INTEGER NOT NULL REFERENCES users (id),
    PRIMARY KEY (kind, id)
) WITHOUT ROWID;
PRAGMA user_version = 1;
";

type Job = (Credential, Sender<Result<UserRecord, String>>);

/// User records kept in one SQLite file. Ids count up from 1 and are never given
/// twice. It is `Send`. Dropping it waits for its thread to close the file.
pub struct SqliteUserRecords {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    path: PathBuf,
}

impl SqliteUserRecords {
    /// Opens the records in a file, making the file and its schema if they are not
    /// there. The folder must exist. Waits for the file to be open.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_owned();
        let options = connect_options(&path);
        let (jobs, for_thread) = mpsc::channel();
        let (opened, was_opened) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("placewright-users".to_owned())
            .spawn(move || serve(&options, &opened, &for_thread))
            .map_err(|error| format!("cannot start the user records' thread: {error}"))?;
        let cannot_open = |why: String| format!("cannot open `{}`: {why}", path.display());
        match was_opened.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Err(cannot_open(why)),
            Err(_) => return Err(cannot_open("the thread stopped".to_owned())),
        }
        Ok(SqliteUserRecords {
            jobs: Some(jobs),
            thread: Some(thread),
            path,
        })
    }

    /// Opens the records in their file in a folder, making the folder if it is not
    /// there.
    pub fn open_in(folder: impl AsRef<Path>) -> Result<Self, String> {
        let folder = folder.as_ref();
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("cannot make `{}`: {error}", folder.display()))?;
        Self::open(folder.join(USERS_FILE_NAME))
    }

    /// The file the records are kept in.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl UserRecords for SqliteUserRecords {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        let gone = || "the user records' thread stopped".to_owned();
        let jobs = self.jobs.as_ref().ok_or_else(gone)?;
        let (reply, answer) = mpsc::channel();
        jobs.send((credential.clone(), reply)).map_err(|_| gone())?;
        answer.recv().map_err(|_| gone())?
    }
}

impl Drop for SqliteUserRecords {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(
    options: &SqliteConnectOptions,
    opened: &Sender<Result<(), String>>,
    jobs: &Receiver<Job>,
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
    while let Ok((credential, reply)) = jobs.recv() {
        let answer = runtime
            .block_on(user_for(&mut connection, &credential))
            .map_err(|error| format!("the user records failed: {error}"));
        let _ = reply.send(answer);
    }
    let _ = runtime.block_on(connection.close());
}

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

/// Finds the credential's user, or makes one, in one write transaction, so that two
/// connections cannot both make a user for the same new credential.
async fn user_for(
    connection: &mut SqliteConnection,
    credential: &Credential,
) -> Result<UserRecord, sqlx::Error> {
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    let found = sqlx::query(
        "SELECT users.id, users.name, users.display_name FROM credentials
         JOIN users ON users.id = credentials.user
         WHERE credentials.kind = ? AND credentials.id = ?",
    )
    .bind(credential.kind())
    .bind(credential.id())
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(row) = found {
        let record = UserRecord {
            user: UserId(row.try_get("id")?),
            name: row.try_get("name")?,
            display_name: row.try_get("display_name")?,
        };
        transaction.commit().await?;
        return Ok(record);
    }
    // The id is known only once the row is in, and the names are made from it.
    let id: i64 =
        sqlx::query("INSERT INTO users (name, display_name) VALUES ('', '') RETURNING id")
            .fetch_one(&mut *transaction)
            .await?
            .try_get(0)?;
    let user = UserId(id);
    let (name, display_name) = credential.new_user_names(user);
    sqlx::query("UPDATE users SET name = ?, display_name = ? WHERE id = ?")
        .bind(&name)
        .bind(&display_name)
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("INSERT INTO credentials (kind, id, user) VALUES (?, ?, ?)")
        .bind(credential.kind())
        .bind(credential.id())
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(UserRecord {
        user,
        name,
        display_name,
    })
}
