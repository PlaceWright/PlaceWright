//! Versioned schemas in Postgres. Each part (the data store, the user records) has
//! a list of steps; the database keeps how many of each part's steps it has run, in
//! `placewright_schema`, and a store that opens it runs the rest in one transaction.
//! An advisory lock makes servers that start at once take turns, so a step runs once.

use std::time::Duration;

use placewright_native::worker::Opened;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{Connection, PgConnection, Row};
use tokio::runtime::Runtime;

/// The advisory lock every migration takes, whatever its part: "placewright" in
/// ASCII, read as a number.
const MIGRATION_LOCK: i64 = 0x706c_6163_6577_7269;

/// Runs a part's steps that the database has not run yet. Refuses a database whose
/// part is at a step this program does not know.
pub async fn migrate(
    connection: &mut PgConnection,
    part: &str,
    steps: &'static [&'static str],
) -> Result<(), sqlx::Error> {
    let mut transaction = connection.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(MIGRATION_LOCK)
        .execute(&mut *transaction)
        .await?;
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS placewright_schema (
            part text PRIMARY KEY,
            version integer NOT NULL
        )",
    )
    .execute(&mut *transaction)
    .await?;
    let found: i32 = sqlx::query("SELECT version FROM placewright_schema WHERE part = $1")
        .bind(part)
        .fetch_optional(&mut *transaction)
        .await?
        .map(|row| row.try_get(0))
        .transpose()?
        .unwrap_or(0);
    let known = steps.len() as i32;
    if found > known {
        return Err(sqlx::Error::Protocol(format!(
            "the database's {part} schema is version {found}, newer than this program's {known}"
        )));
    }
    for step in &steps[found as usize..] {
        sqlx::raw_sql(*step).execute(&mut *transaction).await?;
    }
    sqlx::query(
        "INSERT INTO placewright_schema (part, version) VALUES ($1, $2)
         ON CONFLICT (part) DO UPDATE SET version = excluded.version",
    )
    .bind(part)
    .bind(known)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await
}

/// Where a URL points, without its user or password, for errors.
pub fn describe(options: &PgConnectOptions) -> String {
    let database = options.get_database().unwrap_or("its default database");
    format!(
        "the Postgres database `{database}` at {}:{}",
        options.get_host(),
        options.get_port()
    )
}

/// Reads a URL. An error names nothing of the URL, which may hold a password.
pub fn parse_url(url: &str) -> Result<PgConnectOptions, String> {
    url.parse::<PgConnectOptions>()
        .map_err(|_| "the Postgres URL does not read as one: it is `postgres://user:password@host:port/database`".to_owned())
}

/// A small pool on a database, which waits at most `wait` for a connection, made at once
/// so that a database that cannot be reached is an error here, and the part's schema
/// brought up to date.
async fn open_pool(
    options: PgConnectOptions,
    wait: Duration,
    part: &str,
    steps: &'static [&'static str],
) -> Result<PgPool, String> {
    let place = describe(&options);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .min_connections(0)
        .acquire_timeout(wait)
        .test_before_acquire(true)
        .connect_with(options)
        .await
        .map_err(|error| format!("cannot reach {place}: {}", plain(&error, wait)))?;
    let mut connection = pool
        .acquire()
        .await
        .map_err(|error| format!("cannot reach {place}: {}", plain(&error, wait)))?;
    migrate(&mut connection, part, steps)
        .await
        .map_err(|error| format!("cannot set up {place}: {}", plain(&error, wait)))?;
    Ok(pool)
}

/// The work of a Postgres store's thread, named `name`: opens the pool and says how
/// that went, then has `serve` carry out what is asked of it, and closes the pool.
pub fn run_on_pool(
    name: &str,
    options: PgConnectOptions,
    wait: Duration,
    part: &str,
    steps: &'static [&'static str],
    opened: &Opened,
    serve: impl FnOnce(&Runtime, &PgPool),
) {
    crate::with_runtime(name, |runtime| {
        let pool = match runtime.block_on(open_pool(options, wait, part, steps)) {
            Ok(pool) => pool,
            Err(why) => return opened.tell(Err(why)),
        };
        opened.tell(Ok(()));
        serve(&runtime, &pool);
        runtime.block_on(pool.close());
    });
}

/// How long a pool waits for a connection, which is also how long a request waits for
/// the database's answer.
pub fn wait_of(pool: &PgPool) -> Duration {
    pool.options().get_acquire_timeout()
}

/// An error in words, of a pool that waits `wait`. `sqlx`'s own words name no password.
pub fn plain(error: &sqlx::Error, wait: Duration) -> String {
    match error {
        sqlx::Error::PoolTimedOut => format!(
            "no connection within {} seconds: the database is down or unreachable",
            wait.as_secs_f64()
        ),
        other => other.to_string(),
    }
}
