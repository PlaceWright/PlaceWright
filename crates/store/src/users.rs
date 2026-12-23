//! The identity role's user records in a SQLite file of their own.
//!
//! [`UserRecords`] is asked only at login, never in a game's frame, so a call waits
//! for its answer. The waiting is here, behind the trait: the store has a thread of
//! its own that owns a current-thread `tokio` runtime and the connection, as the data
//! store does, so a caller inside a runtime of its own can use it too (from a thread
//! where blocking is allowed).

use std::path::{Path, PathBuf};

use placewright_roles::native::files::make_folder;
use placewright_roles::native::worker::UserWorker;
use placewright_roles::{Credential, UserId, UserRecord, UserRecords};
use sqlx::{Connection, Row, SqliteConnection};

use crate::sqlite::{not_opened, run_on_file, Schema};

/// The file name of the user records in a folder.
pub const USERS_FILE_NAME: &str = "users.sqlite";

/// Every user, and every credential attached to one. `AUTOINCREMENT` makes SQLite
/// never give an id twice, even after the user with the highest is removed.
const SCHEMA: Schema = Schema {
    version: 1,
    sql: "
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
",
};

/// User records kept in one SQLite file. Ids count up from 1 and are never given
/// twice. It is `Send`. Dropping it waits for its thread to close the file.
pub struct SqliteUserRecords {
    worker: UserWorker,
    path: PathBuf,
}

impl SqliteUserRecords {
    /// Opens the records in a file, making the file and its schema if they are not
    /// there. The folder must exist. Waits for the file to be open.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_owned();
        let in_thread = path.clone();
        let worker = UserWorker::open("placewright-users", move |opened, requests| {
            run_on_file(&in_thread, &SCHEMA, opened, |runtime, connection| {
                requests.answer_each(|credential| {
                    runtime
                        .block_on(user_for(connection, credential))
                        .map_err(|error| format!("the user records failed: {error}"))
                });
            });
        })
        .map_err(|error| {
            let thread = "the user records' thread";
            not_opened(&path, thread, "the thread stopped", error)
        })?;
        Ok(SqliteUserRecords { worker, path })
    }

    /// Opens the records in their file in a folder, making the folder if it is not
    /// there.
    pub fn open_in(folder: impl AsRef<Path>) -> Result<Self, String> {
        let folder = folder.as_ref();
        make_folder(folder)?;
        Self::open(folder.join(USERS_FILE_NAME))
    }

    /// The file the records are kept in.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl UserRecords for SqliteUserRecords {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        self.worker.user_for(credential)
    }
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
