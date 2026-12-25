//! The identity role's user records in Postgres, so that coordinators and agents
//! on different machines share one set of users.
//!
//! Finding or making a credential's user is one transaction that first takes an
//! advisory lock named by the credential: two logins with the same new key, on any
//! machines, take turns, and the second finds the user the first made. Ids come from
//! a sequence, which never hands out a number twice.

use std::time::Duration;

use placewright_native::worker::UserWorker;
use placewright_roles::{hex, Credential, UserId, UserRecord, UserRecords};
use sqlx::postgres::PgPool;
use sqlx::{Connection, Row};

use crate::migrate::{describe, parse_url, plain, run_on_pool, wait_of};
use crate::{not_opened, NETWORK_TIMEOUT};

/// The name of the records' thread.
const THREAD: &str = "placewright-users";

const STEPS: &[&str] = &["
CREATE SEQUENCE user_ids;
CREATE TABLE users (
    id bigint PRIMARY KEY,
    name text NOT NULL,
    display_name text NOT NULL
);
CREATE TABLE credentials (
    kind text NOT NULL,
    id bytea NOT NULL,
    user_id bigint NOT NULL REFERENCES users (id),
    PRIMARY KEY (kind, id)
);
"];

/// User records in a Postgres database. Ids count up from 1 and are never given
/// twice. It is `Send`. A call waits for its answer, at most about
/// [`NETWORK_TIMEOUT`] twice over when the database is down;
/// it is asked only at login.
pub struct PostgresUserRecords {
    worker: UserWorker,
    place: String,
}

impl PostgresUserRecords {
    /// Connects to the database at a URL and makes or updates the schema, and waits
    /// for that.
    pub fn connect(url: &str) -> Result<Self, String> {
        Self::connect_within(url, NETWORK_TIMEOUT)
    }

    /// As [`connect`](Self::connect), waiting at most `wait` in place of
    /// [`NETWORK_TIMEOUT`], here and in each call.
    pub fn connect_within(url: &str, wait: Duration) -> Result<Self, String> {
        let options = parse_url(url)?;
        let place = describe(&options);
        let worker = UserWorker::open(THREAD, move |opened, requests| {
            run_on_pool(
                THREAD,
                options,
                wait,
                "users",
                STEPS,
                opened,
                |runtime, pool| {
                    requests.answer_each(|credential| runtime.block_on(answer(pool, credential)));
                },
            );
        })
        .map_err(|error| {
            let stopped = format!("cannot open {place}: the thread stopped");
            not_opened(THREAD, stopped, error)
        })?;
        Ok(PostgresUserRecords { worker, place })
    }

    /// Where the records are, without user or password.
    pub fn place(&self) -> &str {
        &self.place
    }
}

impl UserRecords for PostgresUserRecords {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        self.worker.user_for(credential)
    }
}

/// Finds or makes a credential's user in the time it is given.
async fn answer(pool: &PgPool, credential: &Credential) -> Result<UserRecord, String> {
    let wait = wait_of(pool);
    match tokio::time::timeout(wait * 2, user_for(pool, credential)).await {
        Ok(Ok(record)) => Ok(record),
        Ok(Err(error)) => Err(format!("the user records failed: {}", plain(&error, wait))),
        Err(_) => Err("the user records' database did not answer in time".to_owned()),
    }
}

/// The credential's name for its advisory lock: its kind and its bytes in hex.
fn lock_name(credential: &Credential) -> String {
    format!("{}:{}", credential.kind(), hex::encode(credential.id()))
}

async fn user_for(pool: &PgPool, credential: &Credential) -> Result<UserRecord, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock_name(credential))
        .execute(&mut *transaction)
        .await?;
    let found = sqlx::query(
        "SELECT users.id, users.name, users.display_name FROM credentials
         JOIN users ON users.id = credentials.user_id
         WHERE credentials.kind = $1 AND credentials.id = $2",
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
    let id: i64 = sqlx::query("SELECT nextval('user_ids')")
        .fetch_one(&mut *transaction)
        .await?
        .try_get(0)?;
    let user = UserId(id);
    let (name, display_name) = credential.new_user_names(user);
    sqlx::query("INSERT INTO users (id, name, display_name) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&name)
        .bind(&display_name)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("INSERT INTO credentials (kind, id, user_id) VALUES ($1, $2, $3)")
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
