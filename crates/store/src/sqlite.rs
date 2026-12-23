//! What every SQLite file of this crate is opened by, and the thread that serves it.

use std::path::Path;
use std::time::Duration;

use placewright_roles::native::worker::{OpenError, Opened};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{Connection, Row, SqliteConnection};
use tokio::runtime::Runtime;

/// How long a write waits for another connection's write to the same file to end.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// A file's tables, and the version of them this code writes, kept in SQLite's
/// `user_version`.
pub(crate) struct Schema {
    pub version: i64,
    pub sql: &'static str,
}

/// How a file is opened: made if missing, in WAL mode with full sync, waiting up to
/// [`BUSY_TIMEOUT`] for another connection's write.
fn connect_options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(BUSY_TIMEOUT)
}

/// The work of a file's thread: opens the file and says how that went, then has
/// `serve` carry out what is asked of it, and closes the file.
pub(crate) fn run_on_file(
    path: &Path,
    schema: &Schema,
    opened: &Opened,
    serve: impl FnOnce(&Runtime, &mut SqliteConnection),
) {
    let runtime = match tokio::runtime::Builder::new_current_thread().build() {
        Ok(runtime) => runtime,
        Err(error) => return opened.tell(Err(format!("cannot start the runtime: {error}"))),
    };
    let connection = runtime.block_on(async {
        let mut connection = SqliteConnection::connect_with(&connect_options(path)).await?;
        create_schema(&mut connection, schema).await?;
        Ok::<_, sqlx::Error>(connection)
    });
    let mut connection = match connection {
        Ok(connection) => connection,
        Err(error) => return opened.tell(Err(error.to_string())),
    };
    opened.tell(Ok(()));
    serve(&runtime, &mut connection);
    let _ = runtime.block_on(connection.close());
}

/// Why a file did not open, in words; `stopped` is what is said of a thread that ended
/// without a word.
pub(crate) fn not_opened(path: &Path, thread: &str, stopped: &str, error: OpenError) -> String {
    let why = match error {
        OpenError::Thread(error) => return format!("cannot start {thread}: {error}"),
        OpenError::Failed(why) => why,
        OpenError::Stopped => stopped.to_owned(),
    };
    format!("cannot open `{}`: {why}", path.display())
}

/// Makes the schema in a new file, and refuses a file written by a newer schema.
async fn create_schema(
    connection: &mut SqliteConnection,
    schema: &Schema,
) -> Result<(), sqlx::Error> {
    let known = schema.version;
    let found: i64 = sqlx::query("PRAGMA user_version")
        .fetch_one(&mut *connection)
        .await?
        .try_get(0)?;
    if found > known {
        return Err(sqlx::Error::Protocol(format!(
            "the file's schema is version {found}, newer than this program's {known}"
        )));
    }
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::raw_sql(schema.sql).execute(&mut *transaction).await?;
    transaction.commit().await
}
